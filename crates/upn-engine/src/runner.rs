//! Runs a graph: `Model` owns weights and pipelines, `Plan` the memory and the
//! recorded commands for one input size.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::rc::Rc;

use half::slice::{HalfBitsSliceExt, HalfFloatSliceExt};

use crate::gpu::{Bindings, Buffer, Gpu, Pipeline, Recorder, Recording};
use crate::graph::{Activation, Blob, BlobId, Graph, Node, Op};
use crate::ncnn::Filter;
use crate::shaders;
use crate::{Error, Result};

/// Submissions that wait on the GPU at the same time.
const IN_FLIGHT: usize = 2;
/// Large enough for every block size of the convolution shaders.
const BLOCK_ALIGN: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tuning {
    /// Index of the convolution shader, see `conv_shaders`.
    pub conv: usize,
    /// Invocations per group of the convolution shader.
    pub group: [u32; 2],
    /// Multiply-adds per submission. Keeps each one far below the two seconds
    /// after which Windows resets the driver.
    pub macs_per_submit: f64,
}

impl Default for Tuning {
    fn default() -> Self {
        Tuning {
            conv: 0,
            group: [8, 8],
            macs_per_submit: 2e10,
        }
    }
}

/// Names of the convolution shaders and whether they need 16-bit floats.
pub fn conv_shaders() -> Vec<(&'static str, bool)> {
    shaders::CONV
        .iter()
        .map(|shader| (shader.name, shader.fp32.is_none()))
        .collect()
}

pub struct Model {
    gpu: Gpu,
    pub graph: Graph,
    pub tuning: Tuning,
    fp16: bool,
    /// For every node that has weights or slopes.
    weights: HashMap<BlobId, Buffer>,
    pipelines: HashMap<PipelineKey, Pipeline>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PipelineKey {
    Conv {
        activation: u32,
        add: bool,
    },
    Pointwise {
        activation: u32,
        b: bool,
    },
    Resample {
        mode: u32,
        factor: u32,
    },
    /// Image to input blob and output blob to image.
    Load,
    Store,
}

fn activation_code(activation: &Activation) -> (u32, f32) {
    match activation {
        Activation::None => (0, 0.0),
        Activation::Leaky(slope) => (1, *slope),
        Activation::PerChannel(_) => (2, 0.0),
    }
}

fn pipeline_key(op: &Op) -> PipelineKey {
    match op {
        Op::Conv {
            activation, add, ..
        } => PipelineKey::Conv {
            activation: activation_code(activation).0,
            add: add.is_some(),
        },
        Op::Pointwise { activation, b, .. } => PipelineKey::Pointwise {
            activation: activation_code(activation).0,
            b: b.is_some(),
        },
        Op::Resize(_, filter, _) => PipelineKey::Resample {
            mode: match filter {
                Filter::Nearest => 1,
                Filter::Bilinear => 2,
                Filter::Bicubic => 3,
            },
            factor: 1,
        },
        Op::PixelShuffle(_, factor) => PipelineKey::Resample {
            mode: 4,
            factor: *factor,
        },
        Op::PixelUnshuffle(_, factor) => PipelineKey::Resample {
            mode: 5,
            factor: *factor,
        },
    }
}

fn planes(channels: usize) -> usize {
    channels.div_ceil(4)
}

/// Number of floats that `pack_conv` returns.
fn conv_floats(conv: &crate::ncnn::Convolution) -> usize {
    let (outs, ins) = (planes(conv.outputs), planes(conv.inputs));
    (2 * outs + outs * ins * 36) * 4
}

/// Bias, slopes and matrices in the order that conv3x3.comp reads them.
fn pack_conv(conv: &crate::ncnn::Convolution, activation: &Activation) -> Vec<f32> {
    let (outs, ins) = (planes(conv.outputs), planes(conv.inputs));
    let mut data = vec![0f32; conv_floats(conv)];
    data[..conv.outputs].copy_from_slice(&conv.bias);
    if let Activation::PerChannel(slopes) = activation {
        data[outs * 4..][..slopes.len()].copy_from_slice(slopes);
    }
    let matrices = &mut data[outs * 8..];
    for o in 0..conv.outputs {
        for i in 0..conv.inputs {
            let source = &conv.weights[(o * conv.inputs + i) * 9..][..9];
            let block = ((o / 4) * ins + i / 4) * 9 * 16;
            for (k, &weight) in source.iter().enumerate() {
                matrices[block + k * 16 + (i % 4) * 4 + o % 4] = weight;
            }
        }
    }
    data
}

/// What a node keeps in its buffer, if it has weights or slopes.
fn node_floats(op: &Op) -> Option<Vec<f32>> {
    match op {
        Op::Conv {
            conv, activation, ..
        } => Some(pack_conv(conv, activation)),
        Op::Pointwise {
            activation: Activation::PerChannel(slopes),
            ..
        } => {
            let mut data = slopes.clone();
            data.resize(planes(slopes.len()) * 4, 0.0);
            Some(data)
        }
        _ => None,
    }
}

/// Whether two nodes differ only in what their buffers hold: everything else is
/// recorded into the plans.
fn same_but_weights(a: &Node, b: &Node) -> bool {
    let activation = |x: &Activation, y: &Activation| match (x, y) {
        (Activation::PerChannel(x), Activation::PerChannel(y)) => x.len() == y.len(),
        (x, y) => x == y,
    };
    a.output == b.output
        && a.op.reads() == b.op.reads()
        && pipeline_key(&a.op) == pipeline_key(&b.op)
        && match (&a.op, &b.op) {
            (
                Op::Conv {
                    conv: x,
                    activation: p,
                    scale: s,
                    ..
                },
                Op::Conv {
                    conv: y,
                    activation: q,
                    scale: t,
                    ..
                },
            ) => (x.inputs, x.outputs) == (y.inputs, y.outputs) && s == t && activation(p, q),
            (
                Op::Pointwise {
                    scale_a,
                    scale_b,
                    bias,
                    activation: p,
                    ..
                },
                Op::Pointwise {
                    scale_a: c,
                    scale_b: d,
                    bias: e,
                    activation: q,
                    ..
                },
            ) => (scale_a, scale_b, bias) == (c, d, e) && activation(p, q),
            _ => true,
        }
}

impl Model {
    pub fn new(gpu: &Gpu, graph: Graph, tuning: Tuning) -> Result<Rc<Model>> {
        let fp16 = gpu.info.fp16;
        // All buffers are made together, so their sizes come first.
        let value = if fp16 { 2 } else { 4 };
        let (stored, sizes): (Vec<&Node>, Vec<u64>) = graph
            .nodes
            .iter()
            .filter_map(|node| {
                let floats = match &node.op {
                    Op::Conv { conv, .. } => conv_floats(conv),
                    Op::Pointwise {
                        activation: Activation::PerChannel(slopes),
                        ..
                    } => planes(slopes.len()) * 4,
                    _ => return None,
                };
                Some((node, (floats * value).next_multiple_of(16) as u64))
            })
            .unzip();
        let mut weights = HashMap::new();
        for (node, mut buffer) in stored.into_iter().zip(gpu.upload_buffers(&sizes)?) {
            let data = node_floats(&node.op).expect("stored nodes have weights");
            // Converted straight into the buffer, without a copy in between.
            let (bytes, padding) = buffer.as_mut_slice().split_at_mut(data.len() * value);
            if fp16 {
                bytemuck::cast_slice_mut::<u8, u16>(bytes)
                    .reinterpret_cast_mut::<half::f16>()
                    .convert_from_f32_slice(&data);
            } else {
                bytes.copy_from_slice(bytemuck::cast_slice(&data));
            }
            padding.fill(0);
            weights.insert(node.output, buffer);
        }

        let mut model = Model {
            gpu: gpu.clone(),
            graph,
            tuning,
            fp16,
            weights,
            pipelines: HashMap::new(),
        };
        model.add_pipelines()?;
        gpu.save_pipeline_cache();
        Ok(Rc::new(model))
    }

    /// Replace the weights by those of a graph of the same shape, such as a
    /// mixture of models. Pipelines and plans stay as they are, so this costs
    /// only the copy. Only between runs: the GPU must not be busy with this
    /// model.
    pub(crate) fn set_weights(&self, graph: &Graph) -> Result<()> {
        // Nothing is written that a stopped device may still read.
        self.gpu.check()?;
        let same = self.graph.nodes.len() == graph.nodes.len()
            && self
                .graph
                .nodes
                .iter()
                .zip(&graph.nodes)
                .all(|(a, b)| same_but_weights(a, b));
        if !same {
            return Err(Error::Unsupported("weights of another network".into()));
        }
        for node in &graph.nodes {
            let (Some(data), Some(buffer)) =
                (node_floats(&node.op), self.weights.get(&node.output))
            else {
                continue;
            };
            // SAFETY: every run waits for its steps, also after an error, and
            // only `Upscaler::set_weights` comes here, which no run overlaps.
            unsafe {
                if self.fp16 {
                    let half: Vec<half::f16> =
                        data.iter().map(|&v| half::f16::from_f32(v)).collect();
                    buffer.overwrite(bytemuck::cast_slice(half.reinterpret_cast()));
                } else {
                    buffer.overwrite(bytemuck::cast_slice(&data));
                }
            }
        }
        Ok(())
    }

    fn shader(&self, pair: shaders::Pair) -> &'static [u8] {
        pair[usize::from(!self.fp16)]
    }

    /// Everything that any plan of this model runs.
    fn add_pipelines(&mut self) -> Result<()> {
        let mut keys: Vec<_> = self
            .graph
            .nodes
            .iter()
            .map(|node| pipeline_key(&node.op))
            .collect();
        // Copies that a plan may need.
        keys.push(PipelineKey::Pointwise {
            activation: 0,
            b: false,
        });
        keys.extend([PipelineKey::Load, PipelineKey::Store]);
        let mut seen = std::collections::HashSet::new();
        keys.retain(|&key| seen.insert(key));
        let wanted = keys
            .iter()
            .map(|&key| self.shader_of(key))
            .collect::<Result<Vec<_>>>()?;
        let pipelines = self.gpu.pipelines(&wanted)?;
        self.pipelines = keys.into_iter().zip(pipelines).collect();
        Ok(())
    }

    /// Code and specialization constants.
    fn shader_of(&self, key: PipelineKey) -> Result<(&'static [u8], Vec<u32>)> {
        Ok(match key {
            PipelineKey::Conv { activation, add } => {
                let shader = shaders::CONV
                    .get(self.tuning.conv)
                    .ok_or_else(|| Error::Unsupported("this shader".into()))?;
                let code = if self.fp16 {
                    Some(shader.fp16)
                } else {
                    shader.fp32
                };
                let code = code.ok_or_else(|| Error::Unsupported("16-bit floats".into()))?;
                let [x, y] = self.tuning.group;
                (code, vec![x, y, activation, u32::from(add)])
            }
            PipelineKey::Pointwise { activation, b } => (
                self.shader(shaders::POINTWISE),
                vec![8, 8, activation, u32::from(b)],
            ),
            PipelineKey::Resample { mode, factor } => {
                (self.shader(shaders::RESAMPLE), vec![8, 8, mode, factor])
            }
            PipelineKey::Load => (self.shader(shaders::LOAD_RGBA), vec![8, 8]),
            PipelineKey::Store => (self.shader(shaders::STORE_RGBA), vec![8, 8]),
        })
    }

    /// GPU memory in bytes that a plan of this size takes: (all, largest buffer).
    pub fn memory(&self, width: u32, height: u32) -> Result<(u64, u64)> {
        let layout = Layout::new(&self.graph, width, height)?;
        let texel = self.texel();
        let sizes = layout.slots.iter().map(|slot| slot.bytes(texel));
        Ok((sizes.clone().sum(), sizes.max().unwrap_or(0)))
    }

    fn texel(&self) -> u64 {
        if self.fp16 {
            8
        } else {
            16
        }
    }
}

/// Size of a blob in memory, see common.glsl.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Shape {
    width: u32,
    height: u32,
}

impl Shape {
    fn stride(self) -> u32 {
        self.width.next_multiple_of(BLOCK_ALIGN) + 2
    }

    fn plane(self) -> u32 {
        self.stride() * (self.height.next_multiple_of(BLOCK_ALIGN) + 2)
    }
}

/// One buffer. Blobs of the same shape take turns in its planes, which keeps the
/// border of zeros intact.
#[derive(Debug)]
struct Slot {
    shape: Shape,
    planes: usize,
}

impl Slot {
    fn bytes(&self, texel: u64) -> u64 {
        self.planes as u64 * u64::from(self.shape.plane()) * texel
    }
}

/// A blob of a group: its planes within the group and the steps it lives.
struct Member {
    offset: usize,
    planes: usize,
    from: usize,
    to: usize,
}

/// The first plane of a slot from which every member of a group is free while it
/// lives. `taken` holds what the slot already has, counted from its start.
fn lowest_free(taken: &[Member], group: &[Member]) -> usize {
    let mut base = 0;
    loop {
        // Every base below the end of a blob in the way would still hit it.
        let next = group
            .iter()
            .flat_map(|new| {
                let first = base + new.offset;
                taken
                    .iter()
                    .filter(move |old| {
                        old.from <= new.to
                            && new.from <= old.to
                            && old.offset < first + new.planes
                            && first < old.offset + old.planes
                    })
                    .map(move |old| old.offset + old.planes - new.offset)
            })
            .max();
        match next {
            Some(next) => base = next,
            None => return base,
        }
    }
}

#[derive(Debug)]
struct Layout {
    nodes: Vec<Node>,
    channels: Vec<usize>,
    shapes: Vec<Shape>,
    slots: Vec<Slot>,
    /// Slot and first plane of every blob.
    places: Vec<(usize, usize)>,
}

impl Layout {
    fn new(graph: &Graph, width: u32, height: u32) -> Result<Layout> {
        let mut nodes = graph.nodes.clone();
        let mut blobs = graph.blobs.clone();
        let groups = group_blobs(&mut nodes, &mut blobs)?;

        let shapes: Vec<Shape> = blobs
            .iter()
            .map(|blob| Shape {
                width: (width as f32 * blob.scale).round() as u32,
                height: (height as f32 * blob.scale).round() as u32,
            })
            .collect();

        // Steps: 0 is the input, node n is step n + 1.
        let mut born = vec![0; blobs.len()];
        let mut dies = vec![0; blobs.len()];
        for (index, node) in nodes.iter().enumerate() {
            born[node.output] = index + 1;
            dies[node.output] = index + 1;
            for id in node.op.reads() {
                dies[id] = index + 1;
            }
        }
        dies[graph.output] = usize::MAX;

        // Every blob of a group has its own lifetime: the others of a dense block
        // are free long before the one that a residual sum reads at the end.
        let mut order: Vec<_> = groups
            .iter()
            .map(|group| {
                let mut offset = 0;
                let members: Vec<Member> = group
                    .iter()
                    .map(|&id| {
                        let member = Member {
                            offset,
                            planes: planes(blobs[id].channels),
                            from: born[id],
                            to: dies[id],
                        };
                        offset += member.planes;
                        member
                    })
                    .collect();
                (group, members, offset)
            })
            // Merged passes leave blobs behind that nothing writes or reads.
            .filter(|(_, members, _)| members.iter().any(|member| member.to > 0))
            .collect();
        // Large and long-lived groups first, which leaves fewer gaps than the
        // order of the steps.
        order.sort_by_key(|(_, members, needed)| {
            let from = members.iter().map(|m| m.from).min().unwrap_or(0);
            let to = members.iter().map(|m| m.to).max().unwrap_or(0);
            (Reverse((*needed, to - from)), from)
        });

        let mut slots: Vec<Slot> = Vec::new();
        let mut taken: Vec<Vec<Member>> = Vec::new();
        let mut places = vec![(0, 0); blobs.len()];
        for (group, members, needed) in order {
            let shape = shapes[group[0]];
            // The slot that has to grow the least. A new one is as good as
            // growing by the whole group and keeps the buffers small.
            let free = slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.shape == shape)
                .map(|(index, slot)| {
                    let base = lowest_free(&taken[index], &members);
                    let growth = (base + needed).saturating_sub(slot.planes);
                    (growth, base, index)
                })
                .min()
                .filter(|&(growth, ..)| growth < needed);
            let (_, base, index) = free.unwrap_or_else(|| {
                slots.push(Slot { shape, planes: 0 });
                taken.push(Vec::new());
                (needed, 0, slots.len() - 1)
            });
            slots[index].planes = slots[index].planes.max(base + needed);
            for (&id, mut member) in group.iter().zip(members) {
                member.offset += base;
                places[id] = (index, member.offset);
                taken[index].push(member);
            }
        }
        Ok(Layout {
            nodes,
            channels: blobs.iter().map(|blob| blob.channels).collect(),
            shapes,
            slots,
            places,
        })
    }
}

/// Blobs that a convolution reads together have to lie next to each other. The
/// groups are found from the longest list on, so that the lists of a dense
/// block, which each extend the previous one, share one group without copies.
fn group_blobs(nodes: &mut Vec<Node>, blobs: &mut Vec<Blob>) -> Result<Vec<Vec<BlobId>>> {
    let mut groups: Vec<Vec<BlobId>> = Vec::new();
    let mut member: HashMap<BlobId, (usize, usize)> = HashMap::new();
    let mut lists: Vec<(usize, Vec<BlobId>)> = nodes
        .iter()
        .enumerate()
        .filter_map(|(index, node)| match &node.op {
            Op::Conv { inputs, .. } if inputs.len() > 1 => Some((index, inputs.clone())),
            _ => None,
        })
        .collect();
    lists.sort_by_key(|(_, inputs)| Reverse(inputs.len()));

    let mut copies: Vec<(usize, Vec<Node>)> = Vec::new();
    for (index, inputs) in lists {
        if inputs[..inputs.len() - 1]
            .iter()
            .any(|&id| !blobs[id].channels.is_multiple_of(4))
        {
            return Err(Error::Unsupported("Concat of odd channel counts".into()));
        }
        let mut unique = inputs.clone();
        unique.sort_unstable();
        unique.dedup();
        let new = |groups: &mut Vec<Vec<BlobId>>,
                   member: &mut HashMap<BlobId, (usize, usize)>,
                   list: &[BlobId]| {
            for (position, &id) in list.iter().enumerate() {
                member.insert(id, (groups.len(), position));
            }
            groups.push(list.to_vec());
        };
        if unique.len() == inputs.len() && inputs.iter().all(|id| !member.contains_key(id)) {
            new(&mut groups, &mut member, &inputs);
            continue;
        }
        let first = member.get(&inputs[0]).copied();
        let adjacent = first.is_some_and(|(group, position)| {
            inputs
                .iter()
                .enumerate()
                .all(|(k, id)| member.get(id) == Some(&(group, position + k)))
        });
        if adjacent {
            continue;
        }
        let mut list = Vec::new();
        let mut added = Vec::new();
        for &id in &inputs {
            blobs.push(blobs[id].clone());
            let copy = blobs.len() - 1;
            list.push(copy);
            added.push(Node {
                op: Op::Pointwise {
                    a: id,
                    b: None,
                    scale_a: 1.0,
                    scale_b: 0.0,
                    bias: 0.0,
                    activation: Activation::None,
                },
                output: copy,
            });
        }
        new(&mut groups, &mut member, &list);
        if let Op::Conv { inputs, .. } = &mut nodes[index].op {
            *inputs = list;
        }
        copies.push((index, added));
    }
    // From the back, so that the indices stay valid.
    copies.sort_by_key(|&(index, _)| Reverse(index));
    for (index, added) in copies {
        nodes.splice(index..index, added);
    }
    for id in 0..blobs.len() {
        if !member.contains_key(&id) {
            groups.push(vec![id]);
        }
    }
    Ok(groups)
}

/// Parameters of a shader in the order of its push constants.
#[derive(Default)]
struct Push(Vec<u8>);

impl Push {
    fn new(values: &[u32]) -> Push {
        Push(bytemuck::cast_slice(values).to_vec())
    }

    fn floats(mut self, values: &[f32]) -> Push {
        self.0.extend_from_slice(bytemuck::cast_slice(values));
        self
    }
}

struct Dispatch {
    node: usize,
    push: Vec<u8>,
    groups: [u32; 3],
}

/// A part of the image: position in the image and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Where the input or the output of the model lies.
struct Place {
    slot: usize,
    offset: u32,
    shape: Shape,
}

pub struct Plan {
    // Dropped first: they wait for the GPU, which still uses the rest.
    steps: Vec<Recording>,
    _bindings: Bindings,
    slots: Vec<Buffer>,
    input: Place,
    output: Place,
    model: Rc<Model>,
    pub width: u32,
    pub height: u32,
}

impl Plan {
    pub fn new(model: &Rc<Model>, width: u32, height: u32) -> Result<Plan> {
        let graph = &model.graph;
        if width == 0
            || height == 0
            || !width.is_multiple_of(graph.align)
            || !height.is_multiple_of(graph.align)
        {
            return Err(Error::Unsupported(format!("input size {width}x{height}")));
        }
        let layout = Layout::new(graph, width, height)?;
        let gpu = &model.gpu;
        let slots: Vec<Buffer> = layout
            .slots
            .iter()
            .map(|slot| gpu.local_buffer(slot.bytes(model.texel())))
            .collect::<Result<_>>()?;
        let mut clear = gpu.record("clearing the memory", |recorder| {
            slots.iter().for_each(|slot| recorder.clear(slot))
        })?;
        clear.submit()?;
        clear.wait()?;

        let sets: Vec<Vec<&Buffer>> = layout
            .nodes
            .iter()
            .map(|node| {
                let reads = node.op.reads();
                let slot = |id: BlobId| &slots[layout.places[id].0];
                let input = slot(reads[0]);
                let extra = match &node.op {
                    Op::Conv { add, .. } => *add,
                    Op::Pointwise { b, .. } => *b,
                    _ => None,
                };
                vec![
                    input,
                    slot(node.output),
                    model.weights.get(&node.output).unwrap_or(input),
                    extra.map_or(input, slot),
                ]
            })
            .collect();
        let bindings = gpu.bindings(&sets)?;

        // Spread the work over submissions of similar size.
        let budget = model.tuning.macs_per_submit;
        let mut batches: Vec<Vec<Dispatch>> = vec![Vec::new()];
        let mut used = 0.0;
        for index in 0..layout.nodes.len() {
            for (dispatch, cost) in dispatches(model, &layout, index, budget)? {
                if used > 0.0 && used + cost > budget {
                    batches.push(Vec::new());
                    used = 0.0;
                }
                used += cost;
                batches.last_mut().expect("never empty").push(dispatch);
            }
        }
        let mut steps = Vec::new();
        for (pass, batch) in batches.iter().enumerate() {
            steps.push(
                gpu.record(pass_name(pass, batches.len(), batch), |recorder| {
                    let mut last = None;
                    for dispatch in batch {
                        if last.is_some_and(|node| node != dispatch.node) {
                            recorder.barrier();
                        }
                        last = Some(dispatch.node);
                        let key = pipeline_key(&layout.nodes[dispatch.node].op);
                        recorder.dispatch(
                            &model.pipelines[&key],
                            &bindings,
                            dispatch.node,
                            &dispatch.push,
                            dispatch.groups,
                        );
                    }
                })?,
            );
        }
        let place = |id: BlobId| Place {
            slot: layout.places[id].0,
            offset: layout.places[id].1 as u32 * layout.shapes[id].plane(),
            shape: layout.shapes[id],
        };
        Ok(Plan {
            steps,
            _bindings: bindings,
            input: place(graph.input),
            output: place(graph.output),
            slots,
            model: model.clone(),
            width,
            height,
        })
    }

    /// Copy the part of an RGBA image that starts at (x, y) to the input.
    /// Outside of the image it is mirrored.
    pub fn load(&self, image: &Buffer, size: [u32; 2], x: i32, y: i32) -> Result<()> {
        self.load_timed(image, size, x, y).map(drop)
    }

    /// `load` that returns the GPU time, as far as it is known.
    pub(crate) fn load_timed(
        &self,
        image: &Buffer,
        size: [u32; 2],
        x: i32,
        y: i32,
    ) -> Result<Option<f64>> {
        let Place {
            slot,
            offset,
            shape,
        } = self.input;
        let push = Push::new(&[
            x as u32,
            y as u32,
            size[0],
            size[1],
            offset,
            shape.stride(),
            shape.width,
            shape.height,
        ]);
        let load = &self.model.pipelines[&PipelineKey::Load];
        let set = vec![image, &self.slots[slot]];
        self.once("loading a tile", load, set, push, shape)
    }

    /// Copy a part of the output, which starts at (x, y), to an RGBA image.
    pub fn store(&self, from: [u32; 2], image: &Buffer, image_width: u32, to: Area) -> Result<()> {
        self.store_timed(from, image, image_width, to).map(drop)
    }

    pub(crate) fn store_timed(
        &self,
        from: [u32; 2],
        image: &Buffer,
        image_width: u32,
        to: Area,
    ) -> Result<Option<f64>> {
        let Place {
            slot,
            offset,
            shape,
        } = self.output;
        let push = Push::new(&[
            offset,
            shape.stride(),
            from[0],
            from[1],
            to.x as u32,
            to.y as u32,
            to.width,
            to.height,
            image_width,
        ]);
        let area = Shape {
            width: to.width,
            height: to.height,
        };
        let store = &self.model.pipelines[&PipelineKey::Store];
        let set = vec![&self.slots[slot], image];
        self.once("storing a tile", store, set, push, area)
    }

    fn once(
        &self,
        name: &str,
        pipeline: &Pipeline,
        set: Vec<&Buffer>,
        push: Push,
        area: Shape,
    ) -> Result<Option<f64>> {
        let gpu = &self.model.gpu;
        let bindings = gpu.bindings(&[set])?;
        let groups = [area.width.div_ceil(8), area.height.div_ceil(8), 1];
        let mut recording = gpu.record(name, |recorder: &Recorder| {
            recorder.dispatch(pipeline, &bindings, 0, &push.0, groups)
        })?;
        recording.submit()?;
        recording.wait()?;
        Ok(recording.seconds())
    }

    /// Run the model. `progress` gets the finished share and returns whether to
    /// continue.
    pub fn run(&mut self, progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
        let result = self.run_steps(progress);
        if result.is_err() {
            // Nothing may stay running: the caller writes the buffers next.
            self.steps.iter_mut().for_each(Recording::settle);
            // If that is unknown, it matters more than the first error.
            self.model.gpu.check()?;
        }
        result
    }

    fn run_steps(&mut self, progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
        let count = self.steps.len();
        for index in 0..count {
            self.steps[index].submit()?;
            if let Some(oldest) = (index + 1).checked_sub(IN_FLIGHT) {
                self.steps[oldest].wait()?;
                if !progress((oldest + 1) as f32 / count as f32) {
                    self.steps[index].wait()?;
                    return Err(Error::Stopped);
                }
            }
        }
        for step in &mut self.steps {
            step.wait()?;
        }
        Ok(())
    }

    /// GPU time of the last run in seconds: (all steps, longest step).
    pub fn seconds(&self) -> Option<(f64, f64)> {
        let times: Option<Vec<f64>> = self.steps.iter().map(Recording::seconds).collect();
        let times = times?;
        Some((
            times.iter().sum(),
            times.iter().copied().fold(0.0, f64::max),
        ))
    }
}

/// What errors call a submission of `Plan::run`. Nodes count from 1.
fn pass_name(pass: usize, passes: usize, batch: &[Dispatch]) -> String {
    let node = |dispatch: Option<&Dispatch>| dispatch.map_or(0, |d| d.node + 1);
    let (first, last) = (node(batch.first()), node(batch.last()));
    let nodes = if first == last {
        format!("node {first}")
    } else {
        format!("nodes {first} to {last}")
    };
    format!("pass {} of {passes} ({nodes})", pass + 1)
}

/// The dispatches of a node with their cost in multiply-adds. Expensive ones
/// are split into bands of rows.
fn dispatches(
    model: &Model,
    layout: &Layout,
    index: usize,
    budget: f64,
) -> Result<Vec<(Dispatch, f64)>> {
    let node = &layout.nodes[index];
    let reads = node.op.reads();
    let shape = layout.shapes[node.output];
    let from = layout.shapes[reads[0]];
    let offset = |id: BlobId| layout.places[id].1 as u64 * u64::from(layout.shapes[id].plane());
    let checked = |id: BlobId| {
        u32::try_from(offset(id)).map_err(|_| Error::Unsupported("tiles of this size".into()))
    };
    let input = checked(reads[0])?;
    let output = checked(node.output)?;

    // Pixels per group, planes, cost of one pixel over all planes.
    let (step, depth, cost) = match &node.op {
        Op::Conv { conv, .. } => {
            let [bw, bh] = shaders::CONV[model.tuning.conv].block;
            let [gx, gy] = model.tuning.group;
            (
                [bw * gx, bh * gy],
                planes(conv.outputs) as u32,
                conv.weights.len() as f64,
            )
        }
        _ => {
            let channels = layout.channels[node.output];
            ([8, 8], planes(channels) as u32, channels as f64 * 16.0)
        }
    };
    let rows = shape.height.div_ceil(step[1]);
    let row_cost = cost * f64::from(shape.width) * f64::from(step[1]);
    let band = ((budget / row_cost) as u32).clamp(1, rows);

    let mut result = Vec::new();
    let mut row = 0;
    while row < rows {
        let height = band.min(rows - row);
        // Counted in invocations.
        let invocations = match &node.op {
            Op::Conv { .. } => model.tuning.group[1],
            _ => 8,
        };
        let base = row * invocations;
        let push = match &node.op {
            Op::Conv {
                conv,
                activation,
                scale,
                add,
                ..
            } => Push::new(&[
                input,
                output,
                add.map_or(Ok(0), checked)?,
                shape.stride(),
                shape.plane(),
                shape.width,
                shape.height,
                planes(conv.inputs) as u32,
                planes(conv.outputs) as u32,
                base,
            ])
            .floats(&[*scale, activation_code(activation).1]),
            Op::Pointwise {
                b,
                scale_a,
                scale_b,
                bias,
                activation,
                ..
            } => Push::new(&[
                input,
                output,
                b.map_or(Ok(0), checked)?,
                shape.stride(),
                shape.plane(),
                shape.width,
                shape.height,
                base,
            ])
            .floats(&[*scale_a, *scale_b, *bias, activation_code(activation).1]),
            Op::Resize(..) | Op::PixelShuffle(..) | Op::PixelUnshuffle(..) => Push::new(&[
                input,
                output,
                from.stride(),
                from.plane(),
                from.width,
                from.height,
                shape.stride(),
                shape.plane(),
                shape.width,
                shape.height,
                layout.channels[node.output] as u32,
                base,
            ])
            .floats(&[
                from.width as f32 / shape.width as f32,
                from.height as f32 / shape.height as f32,
            ]),
        };
        result.push((
            Dispatch {
                node: index,
                push: push.0,
                groups: [shape.width.div_ceil(step[0]), height, depth],
            },
            row_cost * f64::from(height),
        ));
        row += height;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use ash::vk;

    use super::*;
    use crate::gpu::tests::{all_waited, inject, inject_submit, open};
    use crate::{ncnn, synthetic};

    #[test]
    fn a_failed_run_leaves_no_step_running() {
        let gpu = open();
        let graph = Graph::new(&synthetic::compact(8, 2, 2)).unwrap();
        // A submission for every dispatch.
        let tuning = Tuning {
            macs_per_submit: 1.0,
            ..Tuning::default()
        };
        let model = Model::new(&gpu, graph, tuning).unwrap();
        let mut plan = Plan::new(&model, 32, 32).unwrap();
        // The second step is still running when the third cannot be submitted.
        // Waiting for it consumes the wait fault.
        let result = plan.run(&mut |_| {
            inject(&gpu, &[vk::Result::ERROR_OUT_OF_HOST_MEMORY]);
            inject_submit(&gpu, vk::Result::ERROR_OUT_OF_HOST_MEMORY);
            true
        });
        assert!(matches!(result, Err(Error::OutOfMemory)), "{result:?}");
        assert!(all_waited(&gpu));
        gpu.check().unwrap();

        // The same, but nobody can tell whether the second step has finished.
        let result = plan.run(&mut |_| {
            inject(&gpu, &[vk::Result::ERROR_OUT_OF_HOST_MEMORY; 2]);
            inject_submit(&gpu, vk::Result::ERROR_OUT_OF_HOST_MEMORY);
            true
        });
        assert!(matches!(result, Err(Error::Timeout(_))), "{result:?}");
    }

    /// Bytes of all slots with 16-bit floats.
    fn memory(blocks: usize) -> u64 {
        let graph = Graph::new(&synthetic::rrdb_x2(blocks)).unwrap();
        let layout = Layout::new(&graph, 1312, 752).unwrap();
        layout.slots.iter().map(|slot| slot.bytes(8)).sum()
    }

    #[test]
    fn memory_does_not_grow_with_depth() {
        assert_eq!(memory(6), memory(23));
        // A third of the heaps of the target laptop, see `default_tile`.
        assert!(memory(23) < 2704 << 20, "{} MB", memory(23) >> 20);
    }

    /// Follows every blob through the steps and marks the planes it holds.
    fn check(name: &str, graph: &Graph, width: u32, height: u32) {
        let layout = Layout::new(graph, width, height).unwrap();
        let count = layout.places.len();
        let mut born = vec![None; count];
        let mut dies = vec![0; count];
        born[graph.input] = Some(0);
        for (index, node) in layout.nodes.iter().enumerate() {
            born[node.output] = Some(index + 1);
            dies[node.output] = index + 1;
            for id in node.op.reads() {
                assert!(born[id].is_some(), "{name}: blob {id} is read too early");
                dies[id] = index + 1;
            }
            if let Op::Conv { inputs, .. } = &node.op {
                let (slot, mut plane) = layout.places[inputs[0]];
                for &id in inputs {
                    assert_eq!(layout.places[id], (slot, plane), "{name}: apart");
                    plane += planes(layout.channels[id]);
                }
            }
        }
        dies[graph.output] = layout.nodes.len();

        let mut owner: Vec<Vec<Option<usize>>> =
            layout.slots.iter().map(|s| vec![None; s.planes]).collect();
        for step in 0..=layout.nodes.len() {
            // Blobs that end at this step still count: a dispatch must not
            // write where it reads.
            for id in (0..count).filter(|&id| born[id] == Some(step)) {
                let (slot, first) = layout.places[id];
                assert_eq!(layout.slots[slot].shape, layout.shapes[id], "{name}");
                for plane in &mut owner[slot][first..first + planes(layout.channels[id])] {
                    assert_eq!(*plane, None, "{name}: blob {id} at step {step}");
                    *plane = Some(id);
                }
            }
            for plane in owner.iter_mut().flatten() {
                if plane.is_some_and(|id| dies[id] == step) {
                    *plane = None;
                }
            }
        }
    }

    #[test]
    fn live_blobs_never_share_planes() {
        let mut models: Vec<(String, Vec<ncnn::Layer>)> = Vec::new();
        for blocks in [1, 2, 6, 23] {
            models.push((format!("rrdb_x2({blocks})"), synthetic::rrdb_x2(blocks)));
        }
        for scale in [2, 3, 4] {
            models.push((
                format!("compact x{scale}"),
                synthetic::compact(32, 8, scale),
            ));
        }
        let synthetic = models.len();
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for folder in ["resources/models", "models"] {
            let folder = root.join(folder);
            for entry in std::fs::read_dir(&folder).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_some_and(|e| e == "param") {
                    let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                    let layers = ncnn::load(&folder, &name).unwrap();
                    models.push((name, layers));
                }
            }
        }
        assert!(models.len() > synthetic, "no bundled models");
        for (name, layers) in &models {
            let graph = Graph::new(layers).unwrap();
            for (width, height) in [(64, 64), (1312, 752), (46, 30)] {
                check(name, &graph, width, height);
            }
        }
    }
}
