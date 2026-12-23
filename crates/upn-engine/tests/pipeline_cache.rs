//! The pipeline cache file with a real driver. The cases that need another
//! device or damaged data are tested next to the format, in cache_file.rs.

use upn_engine::gpu::{self, Gpu};
use upn_engine::graph::Graph;
use upn_engine::runner::{Model, Tuning};
use upn_engine::synthetic;
use upn_engine::upscale::Upscaler;

fn upscale(gpu: &Gpu) -> Vec<u8> {
    let graph = Graph::new(&synthetic::compact(8, 2, 2)).unwrap();
    let model = Model::new(gpu, graph, Tuning::default()).unwrap();
    let image: Vec<u8> = (0..40 * 24 * 4u32).map(|i| (i * 7 % 251) as u8).collect();
    Upscaler::new(gpu, model)
        .run(&image, 40, 24, 0, &mut |_| true)
        .unwrap()
}

#[test]
fn a_cache_file_changes_nothing_but_the_time() {
    let gpus = gpu::list().expect("a Vulkan driver, for example mesa-vulkan-drivers");
    let index = gpu::default_gpu(&gpus).expect("a GPU");
    let folder = std::env::temp_dir().join(format!("upn-pipelines-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let file = folder.join("pipelines.bin");
    let expected = upscale(&Gpu::open(index).unwrap());

    // Missing, then written.
    assert_eq!(upscale(&Gpu::open_cached(index, &file).unwrap()), expected);
    let written = std::fs::read(&file).expect("the cache file");
    // Read again.
    assert_eq!(upscale(&Gpu::open_cached(index, &file).unwrap()), expected);
    // Damaged and foreign files are replaced.
    for bad in [&written[..written.len() / 2], b"not a cache"] {
        std::fs::write(&file, bad).unwrap();
        assert_eq!(upscale(&Gpu::open_cached(index, &file).unwrap()), expected);
        assert_ne!(std::fs::read(&file).unwrap(), bad);
    }
    // A path that cannot be written does not fail anything.
    assert_eq!(
        upscale(&Gpu::open_cached(index, &folder).unwrap()),
        expected
    );

    std::fs::remove_dir_all(folder).unwrap();
}
