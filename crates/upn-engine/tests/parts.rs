//! `run_parts` writes the same pixels as a run of the whole image, and no others.

use upn_engine::gpu::{self, Gpu};
use upn_engine::graph::Graph;
use upn_engine::ncnn::Layer;
use upn_engine::runner::{Model, Tuning};
use upn_engine::upscale::{Rect, Upscaler};
use upn_engine::{synthetic, Error};

/// What `into` holds before a run.
const UNTOUCHED: u8 = 93;

fn upscaler(layers: &[Layer]) -> Upscaler {
    let gpus = gpu::list().expect("a Vulkan driver, for example mesa-vulkan-drivers");
    let gpu = Gpu::open(gpu::default_gpu(&gpus).expect("a GPU")).unwrap();
    let model = Model::new(&gpu, Graph::new(layers).unwrap(), Tuning::default()).unwrap();
    assert!(model.graph.receptive_radius() <= 32);
    Upscaler::new(&gpu, model)
}

fn picture(width: u32, height: u32) -> Vec<u8> {
    (0..width * height * 4)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect()
}

fn rect(x: u32, y: u32, width: u32, height: u32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

/// Corners, edges and some random rectangles, many at odd positions.
fn rectangles(width: u32, height: u32) -> Vec<Vec<Rect>> {
    let mut random = 7u32;
    let mut below = |n: u32| {
        random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (random >> 8) % n
    };
    let mut lists = vec![
        vec![rect(0, 0, width, height)],
        vec![rect(0, 0, 1, 1), rect(width - 1, height - 1, 1, 1)],
        vec![rect(width - 3, 0, 3, height), rect(0, height - 1, width, 1)],
        vec![rect(1, 1, 0, 1)],
    ];
    for _ in 0..12 {
        let list = (0..1 + below(3))
            .map(|_| {
                let (x, y) = (below(width), below(height));
                rect(x, y, 1 + below(width - x), 1 + below(height - y))
            })
            .collect();
        lists.push(list);
    }
    lists
}

fn check(layers: &[Layer], width: u32, height: u32) {
    let mut upscaler = upscaler(layers);
    let scale = upscaler.model().graph.scale;
    let image = picture(width, height);
    // One tile.
    let tile = width.max(height);
    let whole = upscaler
        .run(&image, width, height, tile, &mut |_| true)
        .unwrap();
    let mut into = vec![0; whole.len()];
    for parts in rectangles(width, height) {
        into.fill(UNTOUCHED);
        upscaler
            .run_parts(&image, width, height, &parts, &mut |_| true, &mut into)
            .unwrap();
        for (index, pixel) in into.chunks_exact(4).enumerate() {
            let (x, y) = (
                index as u32 % (width * scale) / scale,
                index as u32 / (width * scale) / scale,
            );
            let inside = parts
                .iter()
                .any(|p| (p.x..p.x + p.width).contains(&x) && (p.y..p.y + p.height).contains(&y));
            let expected = if inside {
                &whole[index * 4..][..4]
            } else {
                &[UNTOUCHED; 4]
            };
            assert_eq!(pixel, expected, "{width}x{height} at {x},{y} of {parts:?}");
        }
    }
}

#[test]
fn parts_are_the_same_as_the_whole_image() {
    let model = synthetic::compact(8, 3, 2);
    // Wider than a part tile can be, so that parts are split.
    check(&model, 301, 77);
    // Smaller than the padding.
    check(&model, 3, 2);
}

#[test]
fn parts_keep_the_grid_of_pixel_unshuffle() {
    let model = synthetic::rrdb_x2(0);
    check(&model, 151, 97);
    check(&model, 9, 7);
}

#[test]
fn parts_stop_and_refuse_what_is_outside() {
    let mut upscaler = upscaler(&synthetic::compact(8, 2, 2));
    let image = picture(300, 40);
    let mut into = vec![0; 600 * 80 * 4];
    let whole = [rect(0, 0, 300, 40)];
    let mut shares = Vec::new();
    let result = upscaler.run_parts(
        &image,
        300,
        40,
        &whole,
        &mut |share| {
            shares.push(share);
            false
        },
        &mut into,
    );
    assert!(matches!(result, Err(Error::Stopped)), "{result:?}");
    assert_eq!(shares.len(), 1);

    shares.clear();
    let mut progress = |share| {
        shares.push(share);
        true
    };
    upscaler
        .run_parts(&image, 300, 40, &whole, &mut progress, &mut into)
        .unwrap();
    assert!(shares.windows(2).all(|pair| pair[0] <= pair[1]));
    assert_eq!(shares.last(), Some(&1.0));

    for part in [
        rect(299, 0, 2, 1),
        rect(0, 40, 1, 1),
        rect(1, 0, u32::MAX, 1),
    ] {
        let result = upscaler.run_parts(&image, 300, 40, &[part], &mut |_| true, &mut into);
        assert!(matches!(result, Err(Error::Unsupported(_))), "{result:?}");
    }
    let result = upscaler.run_parts(&image, 300, 40, &whole, &mut |_| true, &mut into[4..]);
    assert!(matches!(result, Err(Error::Unsupported(_))), "{result:?}");
}
