//! Runs a graph: `Model` owns weights and pipelines, `Plan` the memory and the
//! recorded commands for one input size.

use std::collections::HashMap;
use std::rc::Rc;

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
    Conv { activation: u32, add: bool },
    Pointwise { activation: u32, b: bool },
    Resample { mode: u32, factor: u32 },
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

/// Bias, slopes and matrices in the order that conv3x3.comp reads them.
fn pack_conv(conv: &crate::ncnn::Convolution, activation: &Activation) -> Vec<f32> {
    let (outs, ins) = (planes(conv.outputs), planes(conv.inputs));
    let mut data = vec![0f32; (2 * outs + outs * ins * 36) * 4];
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

impl Model {
    pub fn new(gpu: &Gpu, graph: Graph, tuning: Tuning) -> Result<Rc<Model>> {
        let fp16 = gpu.info.fp16;
        let mut weights = HashMap::new();
        for node in &graph.nodes {
            let data = match &node.op {
                Op::Conv {
                    conv, activation, ..
                } => pack_conv(conv, activation),
                Op::Pointwise {
                    activation: Activation::PerChannel(slopes),
                    ..
                } => {
                    let mut data = slopes.clone();
                    data.resize(planes(slopes.len()) * 4, 0.0);
                    data
                }
                _ => continue,
            };
            let mut bytes: Vec<u8> = if fp16 {
                data.iter()
                    .flat_map(|&v| half::f16::from_f32(v).to_le_bytes())
                    .collect()
            } else {
                data.iter().flat_map(|v| v.to_le_bytes()).collect()
            };
            bytes.resize(bytes.len().next_multiple_of(16), 0);
            let mut buffer = gpu.upload_buffer(bytes.len() as u64)?;
            buffer.as_mut_slice()[..bytes.len()].copy_from_slice(&bytes);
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
        let keys: Vec<_> = model
            .graph
            .nodes
            .iter()
            .map(|n| pipeline_key(&n.op))
            .collect();
        for key in keys {
            model.add_pipeline(key)?;
        }
        // Copies that a plan may need.
        model.add_pipeline(PipelineKey::Pointwise {
            activation: 0,
            b: false,
        })?;
        Ok(Rc::new(model))
    }

    fn shader(&self, pair: shaders::Pair) -> &'static [u8] {
        pair[usize::from(!self.fp16)]
    }

    fn add_pipeline(&mut self, key: PipelineKey) -> Result<()> {
        if self.pipelines.contains_key(&key) {
            return Ok(());
        }
        let pipeline = match key {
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
                self.gpu
                    .pipeline(code, &[x, y, activation, u32::from(add)])?
            }
            PipelineKey::Pointwise { activation, b } => self.gpu.pipeline(
                self.shader(shaders::POINTWISE),
                &[8, 8, activation, u32::from(b)],
            )?,
            PipelineKey::Resample { mode, factor } => self
                .gpu
                .pipeline(self.shader(shaders::RESAMPLE), &[8, 8, mode, factor])?,
        };
        self.pipelines.insert(key, pipeline);
        Ok(())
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

/// One buffer. Blobs of the same shape take turns in it, which keeps the border
/// of zeros intact.
#[derive(Debug)]
struct Slot {
    shape: Shape,
    planes: usize,
    busy_until: usize,
}

impl Slot {
    fn bytes(&self, texel: u64) -> u64 {
        self.planes as u64 * u64::from(self.shape.plane()) * texel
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

        let mut order: Vec<_> = groups
            .iter()
            .map(|group| {
                let from = group.iter().map(|&id| born[id]).min().unwrap_or(0);
                let to = group.iter().map(|&id| dies[id]).max().unwrap_or(0);
                (from, to, group)
            })
            .collect();
        order.sort_by_key(|&(from, ..)| from);

        let mut slots: Vec<Slot> = Vec::new();
        let mut places = vec![(0, 0); blobs.len()];
        for (from, to, group) in order {
            let shape = shapes[group[0]];
            let needed: usize = group.iter().map(|&id| planes(blobs[id].channels)).sum();
            let free = slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.shape == shape && slot.busy_until < from)
                // The smallest that fits, else the largest, which has to grow.
                .min_by_key(|(_, slot)| {
                    let fits = slot.planes >= needed;
                    (
                        !fits,
                        if fits {
                            slot.planes
                        } else {
                            usize::MAX - slot.planes
                        },
                    )
                })
                .map(|(index, _)| index);
            let index = free.unwrap_or_else(|| {
                slots.push(Slot {
                    shape,
                    planes: 0,
                    busy_until: 0,
                });
                slots.len() - 1
            });
            slots[index].planes = slots[index].planes.max(needed);
            slots[index].busy_until = to;
            let mut plane = 0;
            for &id in group {
                places[id] = (index, plane);
                plane += planes(blobs[id].channels);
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
    lists.sort_by_key(|(_, inputs)| std::cmp::Reverse(inputs.len()));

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
    copies.sort_by_key(|&(index, _)| std::cmp::Reverse(index));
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
    load: Pipeline,
    store: Pipeline,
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
        let mut clear =
            gpu.record(|recorder| slots.iter().for_each(|slot| recorder.clear(slot)))?;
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
        for batch in &batches {
            steps.push(gpu.record(|recorder| {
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
            })?);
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
            load: gpu.pipeline(model.shader(shaders::LOAD_RGBA), &[8, 8])?,
            store: gpu.pipeline(model.shader(shaders::STORE_RGBA), &[8, 8])?,
            model: model.clone(),
            width,
            height,
        })
    }

    /// Copy the part of an RGBA image that starts at (x, y) to the input.
    /// Outside of the image it is mirrored.
    pub fn load(&self, image: &Buffer, size: [u32; 2], x: i32, y: i32) -> Result<()> {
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
        self.once(&self.load, vec![image, &self.slots[slot]], push, shape)
    }

    /// Copy a part of the output, which starts at (x, y), to an RGBA image.
    pub fn store(&self, from: [u32; 2], image: &Buffer, image_width: u32, to: Area) -> Result<()> {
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
        self.once(&self.store, vec![&self.slots[slot], image], push, area)
    }

    fn once(&self, pipeline: &Pipeline, set: Vec<&Buffer>, push: Push, area: Shape) -> Result<()> {
        let gpu = &self.model.gpu;
        let bindings = gpu.bindings(&[set])?;
        let groups = [area.width.div_ceil(8), area.height.div_ceil(8), 1];
        let mut recording = gpu.record(|recorder: &Recorder| {
            recorder.dispatch(pipeline, &bindings, 0, &push.0, groups)
        })?;
        recording.submit()?;
        recording.wait()
    }

    /// Run the model. `progress` gets the finished share and returns whether to
    /// continue.
    pub fn run(&mut self, progress: &mut dyn FnMut(f32) -> bool) -> Result<()> {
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
