//! cargo run --release --example upscale -- <model folder> <model> <in> <out.png>
use upn_engine::{gpu, graph::Graph, ncnn, runner::Model, upscale::Upscaler};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, name, source, target] = &args[..] else {
        return Err("arguments: <model folder> <model> <in> <out.png>".into());
    };
    let gpus = gpu::list()?;
    let mut gpu = gpu::Gpu::open(gpu::default_gpu(&gpus).ok_or("no GPU")?)?;
    if std::env::var_os("UPN_FP32").is_some() {
        gpu.info.fp16 = false;
    }
    let graph = Graph::new(&ncnn::load(folder.as_ref(), name)?)?;
    let scale = graph.scale;
    let image = image::open(source)?.to_rgba8();
    let (width, height) = image.dimensions();
    let model = Model::new(&gpu, graph, Default::default())?;
    let mut upscaler = Upscaler::new(&gpu, model);
    if let Ok(padding) = std::env::var("UPN_PADDING") {
        upscaler.padding = padding.parse()?;
    }
    let result = upscaler.run(&image, width, height, 0, &mut |_| true)?;
    image::save_buffer(
        target,
        &result,
        width * scale,
        height * scale,
        image::ColorType::Rgba8,
    )?;
    Ok(())
}
