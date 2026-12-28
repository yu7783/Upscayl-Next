use super::*;

fn noise(seed: &mut u32) -> u32 {
    *seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    *seed >> 16
}

fn picture(width: u32, height: u32, mut colour: impl FnMut(u32, u32) -> [u8; 3]) -> Vec<u8> {
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let [r, g, b] = colour(x, y);
            rgba.extend([r, g, b, 255]);
        }
    }
    rgba
}

/// Flat discs with dark outlines on a flat ground.
fn drawing(width: u32, height: u32) -> Vec<u8> {
    let discs = [
        (80, 80, 55, [230, 80, 60]),
        (220, 120, 70, [60, 160, 220]),
        (150, 200, 45, [250, 220, 70]),
        (300, 60, 40, [110, 200, 120]),
        (330, 210, 60, [180, 110, 200]),
    ];
    picture(width, height, |x, y| {
        for (cx, cy, r, colour) in discs {
            let (dx, dy) = (x as i32 - cx, y as i32 - cy);
            let d = dx * dx + dy * dy;
            if d <= r * r {
                return if d > (r - 4) * (r - 4) {
                    [20, 15, 25]
                } else {
                    colour
                };
            }
        }
        [200, 225, 245]
    })
}

/// Soft light with grain, as a camera records it.
fn grainy(width: u32, height: u32) -> Vec<u8> {
    let mut seed = 7;
    picture(width, height, |x, y| {
        let light = (x / 3 + y / 2) % 200;
        let grain = noise(&mut seed) % 17;
        let v = (light + grain) as u8;
        [v, v.saturating_add(20), v / 2 + 40]
    })
}

/// Rows of small dark marks on white.
fn page(width: u32, height: u32) -> Vec<u8> {
    let mut seed = 3;
    let marks: Vec<u32> = (0..width * height / 6).map(|_| noise(&mut seed)).collect();
    picture(width, height, |x, y| {
        let line = y % 24 < 12;
        let mark = marks[((y / 3) * (width / 2) + x / 2) as usize % marks.len()];
        if line && mark.is_multiple_of(3) {
            [20, 20, 20]
        } else {
            [255, 255, 255]
        }
    })
}

fn sums_to_one(s: Shares) -> bool {
    (s.real + s.anime + s.text - 1.0).abs() < 1e-4
}

#[test]
fn clean_drawings_footage_and_pages_are_told_apart() {
    let art = look(&drawing(400, 270), 400, 270);
    let photo = look(&grainy(400, 270), 400, 270);
    let text = look(&page(400, 270), 400, 270);
    assert!(sums_to_one(art) && sums_to_one(photo) && sums_to_one(text));
    assert!(art.anime > 0.75, "{art:?}");
    assert!(photo.real > 0.75, "{photo:?}");
    assert!(text.text > 0.75, "{text:?}");
}

#[test]
fn the_answer_is_the_same_every_time_and_neutral_when_there_is_nothing() {
    let picture = grainy(130, 90);
    assert_eq!(look(&picture, 130, 90), look(&picture, 130, 90));
    assert_eq!(look(&picture, 1, 1), Shares::UNKNOWN);
    assert_eq!(look(&[0; 16], 2, 2), Shares::UNKNOWN);
    // A large one is averaged down and still a drawing.
    let large = drawing(400, 270);
    let doubled = picture_times(&large, 400, 270, 9);
    let shares = look(&doubled, 3600, 2430);
    assert!(shares.anime > 0.6, "{shares:?}");
}

fn picture_times(rgba: &[u8], width: u32, height: u32, times: u32) -> Vec<u8> {
    picture(width * times, height * times, |x, y| {
        let at = ((y / times * width + x / times) * 4) as usize;
        [rgba[at], rgba[at + 1], rgba[at + 2]]
    })
}

/// The pictures of the documentation, when the checkout has them.
#[test]
fn documentation_pictures() {
    let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/media");
    for (name, real) in [("photo-cat.jpg", true), ("photo-coffee.jpg", true)] {
        let Ok(picture) = image::open(docs.join(name)) else {
            return;
        };
        let picture = picture.into_rgba8();
        let shares = look(picture.as_raw(), picture.width(), picture.height());
        println!("{name}: {shares:?}");
        assert!((shares.real > 0.5) == real, "{name}: {shares:?}");
    }
}
