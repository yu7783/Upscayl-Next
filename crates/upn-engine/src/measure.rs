//! Measures a GPU: its raw speed and the best way to run convolutions on it.

use std::time::Instant;

use crate::gpu::Gpu;
use crate::graph::Graph;
use crate::ncnn::Layer;
use crate::runner::{conv_shaders, Model, Plan, Tuning};
use crate::shaders;
use crate::Result;

/// Seconds that one submission should take. Short enough for the driver and
/// for a desktop that shares the GPU.
const SUBMISSION_SECONDS: f64 = 0.1;

/// Arithmetic operations per second without any memory access.
pub fn peak(gpu: &Gpu, fp16: bool) -> Result<f64> {
    const GROUPS: u32 = 256;
    let output = gpu.local_buffer(1024)?;
    let bindings = gpu.bindings(&[vec![&output]])?;
    let mut iterations = 64u32;
    loop {
        let code = shaders::PEAK[usize::from(!fp16)];
        let pipeline = gpu.pipeline(code, &[iterations])?;
        let push = 0.5f32.to_le_bytes();
        let name = if fp16 {
            "peak speed with fp16"
        } else {
            "peak speed with fp32"
        };
        let mut run = gpu.record(name, |recorder| {
            recorder.dispatch(&pipeline, &bindings, 0, &push, [GROUPS, 1, 1])
        })?;
        let seconds = best_of(3, || {
            run.submit()?;
            run.wait()?;
            Ok(run.seconds())
        })?;
        if seconds > 0.02 || iterations >= 1 << 20 {
            // 64 invocations, 8 vectors, 4 components, 2 operations.
            let operations = 64.0 * 8.0 * 4.0 * 2.0 * f64::from(GROUPS) * f64::from(iterations);
            return Ok(operations / seconds);
        }
        iterations *= if seconds < 0.002 { 8 } else { 2 };
    }
}

/// Fastest of several runs. Uses the clock when the GPU has no timer.
fn best_of(count: usize, mut run: impl FnMut() -> Result<Option<f64>>) -> Result<f64> {
    let mut best = f64::MAX;
    for _ in 0..count {
        let start = Instant::now();
        let gpu_time = run()?;
        best = best.min(gpu_time.unwrap_or_else(|| start.elapsed().as_secs_f64()));
    }
    Ok(best.max(1e-9))
}

/// Seconds that a model needs for an input of this size.
pub fn time(
    gpu: &Gpu,
    layers: &[Layer],
    tuning: Tuning,
    size: [u32; 2],
    runs: usize,
) -> Result<f64> {
    let model = Model::new(gpu, Graph::new(layers)?, tuning)?;
    let mut plan = Plan::new(&model, size[0], size[1])?;
    // The first run may include work of the driver.
    plan.run(&mut |_| true)?;
    best_of(runs, || {
        plan.run(&mut |_| true)?;
        Ok(plan.seconds().map(|(all, _)| all))
    })
}

#[derive(Debug, Clone)]
pub struct Candidate {
    pub shader: &'static str,
    pub tuning: Tuning,
    pub seconds: f64,
}

/// Invocations per group that are worth trying.
pub const GROUPS: &[[u32; 2]] = &[[8, 8], [8, 4], [4, 4]];

/// Try all shaders with these group sizes on a model, the fastest first.
/// `started` gets the shader and group size of each candidate before it is
/// timed, so that the caller knows what ran when the GPU fails.
pub fn tune(
    gpu: &Gpu,
    layers: &[Layer],
    size: [u32; 2],
    groups: &[[u32; 2]],
    started: &mut dyn FnMut(&'static str, [u32; 2]),
) -> Result<Vec<Candidate>> {
    let macs = Graph::new(layers)?.macs_per_pixel() * f64::from(size[0]) * f64::from(size[1]);
    let mut candidates = Vec::new();
    for (conv, (shader, needs_fp16)) in conv_shaders().into_iter().enumerate() {
        if needs_fp16 && !gpu.info.fp16 {
            continue;
        }
        for &group in groups {
            if group[0] * group[1] > gpu.max_group_size() {
                continue;
            }
            // Small submissions, as the speed is still unknown.
            let mut tuning = Tuning {
                conv,
                group,
                macs_per_submit: 2e9,
            };
            started(shader, group);
            let seconds = time(gpu, layers, tuning, size, 2)?;
            tuning.macs_per_submit = macs / seconds * SUBMISSION_SECONDS;
            candidates.push(Candidate {
                shader,
                tuning,
                seconds,
            });
        }
    }
    candidates.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));
    Ok(candidates)
}
