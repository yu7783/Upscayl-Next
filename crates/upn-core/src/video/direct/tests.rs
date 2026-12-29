use super::*;

const SIZE: (u32, u32) = (320, 192);

/// A picture with detail whose colour depends on `kind`, shifted by `shift`.
fn picture(kind: u8, shift: usize) -> Vec<u8> {
    let (w, h) = (SIZE.0 as usize, SIZE.1 as usize);
    let mut frame = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let step = u8::from(((x + shift) / 40 + y / 40).is_multiple_of(2)) * 60;
            let base = [[30, 60, 90], [160, 90, 40], [60, 170, 120]][usize::from(kind)];
            frame.extend(base.map(|c| c + step));
            frame.push(255);
        }
    }
    frame
}

fn flat(level: u8) -> Vec<u8> {
    let mut frame = vec![level; (SIZE.0 * SIZE.1 * 4) as usize];
    frame.chunks_exact_mut(4).for_each(|p| p[3] = 255);
    frame
}

/// The frames at which the detector starts a scene.
fn starts(frames: &[Vec<u8>]) -> Vec<usize> {
    let size = (SIZE.0 as usize, SIZE.1 as usize);
    let thumbs: Vec<Thumb> = frames.iter().map(|f| Thumb::new(f, size)).collect();
    let mut cuts = Cuts::default();
    (0..thumbs.len())
        .filter(|&i| {
            let ahead = thumbs[i + 1..].iter().take(LOOKAHEAD);
            cuts.starts(&thumbs[i], ahead)
        })
        .collect()
}

#[test]
fn hard_cuts_count_and_flashes_fades_and_motion_do_not() {
    let moving = |kind, n: usize| (0..n).map(move |i| picture(kind, i * 3));
    let mut frames: Vec<_> = moving(0, 20).collect();
    frames.extend(moving(1, 20));
    assert_eq!(starts(&frames), [0, 20]);

    // A flash of two frames.
    let mut frames: Vec<_> = moving(0, 20).collect();
    frames[8] = flat(250);
    frames[9] = flat(230);
    assert_eq!(starts(&frames), [0]);

    // A slow fade from one picture into another.
    let (a, b) = (picture(0, 0), picture(1, 0));
    let frames: Vec<Vec<u8>> = (0..=40)
        .map(|i| {
            let mix = |(&a, &b)| ((u32::from(a) * (40 - i) + u32::from(b) * i) / 40) as u8;
            a.iter().zip(&b).map(mix).collect()
        })
        .collect();
    assert_eq!(starts(&frames), [0]);

    // Out to black and in again: the scene starts where something shows.
    let dim = |frame: &[u8], level: u32| -> Vec<u8> {
        let scale = |(i, &v): (usize, &u8)| match i % 4 {
            3 => v,
            _ => (u32::from(v) * level / 20) as u8,
        };
        frame.iter().enumerate().map(scale).collect()
    };
    let mut frames: Vec<_> = (0..=20).rev().map(|l| dim(&a, l)).collect();
    frames.extend((0..=20).map(|l| dim(&b, l)));
    let found = starts(&frames);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!((22..30).contains(&found[1]), "{found:?}");
}

fn director(differential: Differential, per: u64, done: &[u64]) -> Director {
    let setup = Setup {
        size: SIZE,
        per,
        done: done.iter().copied().collect(),
        differential,
        reach: 10,
        members: None,
        anime: 0,
        restore: false,
    };
    Director::new(setup, Arc::default())
}

/// The orders for these frames.
fn orders(mut director: Director, frames: &[Vec<u8>]) -> Vec<Order> {
    let mut left = frames.iter();
    let mut read = |buffer: &mut [u8]| -> Result<bool, ()> {
        Ok(left.next().map(|f| buffer.copy_from_slice(f)).is_some())
    };
    let mut frame = vec![0; frames[0].len()];
    let mut orders = Vec::new();
    while let Some((index, order)) = director.next(&mut frame, &mut read).unwrap() {
        assert!(frame == frames[index as usize], "frame {index}");
        orders.push(order);
    }
    assert_eq!(orders.len(), frames.len());
    orders
}

fn put(frame: &mut [u8], x: usize, y: usize, value: u8) {
    frame[(y * SIZE.0 as usize + x) * 4] = value;
}

fn covers(parts: &[Rect], x: u32, y: u32) -> bool {
    parts
        .iter()
        .any(|p| (p.x..p.x + p.width).contains(&x) && (p.y..p.y + p.height).contains(&y))
}

#[test]
fn changed_pixels_and_what_they_reach_are_computed_again() {
    let first = picture(0, 0);
    let mut second = first.clone();
    // A corner of the picture and one pixel next to a block border.
    put(&mut second, 319, 191, 200);
    put(&mut second, 96, 64, 200);
    let frames = [first, second.clone(), second.clone(), second.clone()];
    let found = orders(director(Differential::Exact, 3, &[]), &frames);
    assert_eq!(found[0].changed, None);
    let parts = found[1].changed.as_ref().unwrap();
    for (x, y) in [(319, 191), (309, 181), (86, 54), (106, 74), (96, 64)] {
        assert!(covers(parts, x, y), "{x} {y}: {parts:?}");
    }
    assert!(!covers(parts, 200, 100), "{parts:?}");
    assert!(parts
        .iter()
        .all(|p| p.x + p.width <= 320 && p.y + p.height <= 192));
    assert_eq!(found[2].changed, Some(Vec::new()));
    // The next segment starts with a whole frame.
    assert_eq!(found[3].changed, None);
}

#[test]
fn a_frame_that_changed_everywhere_is_computed_whole() {
    let frames = [picture(0, 0), picture(0, 7), picture(0, 14)];
    let found = orders(director(Differential::Exact, u64::MAX, &[]), &frames);
    assert!(found.iter().all(|o| o.changed.is_none()), "{found:?}");
}

#[test]
fn noise_is_ignored_but_cannot_add_up_and_every_block_comes_again() {
    // One block drifts by 1 per frame.
    let frames: Vec<_> = (0..130u32)
        .map(|i| {
            let mut frame = picture(0, 0);
            for y in 0..16 {
                for x in 0..16 {
                    let at = (y * SIZE.0 as usize + x) * 4;
                    frame[at..at + 3].fill(100 + (i % 120) as u8);
                }
            }
            frame
        })
        .collect();
    let found = orders(director(Differential::Noise, u64::MAX, &[]), &frames);
    let computed = |n: usize, x, y| {
        found[n]
            .changed
            .as_ref()
            .is_none_or(|parts| covers(parts, x, y))
    };
    // The drift is followed every third frame, not never.
    let followed = (1..10).filter(|&n| computed(n, 0, 0)).count();
    assert!((2..=5).contains(&followed), "{followed}");
    // Still blocks only when their turn comes, at least once in 60 frames.
    for (x, y) in [(200, 100), (319, 191), (40, 180)] {
        let turns: Vec<usize> = (1..frames.len()).filter(|&n| computed(n, x, y)).collect();
        assert!(turns.len() <= 6, "{x} {y}: {turns:?}");
        assert!(turns.first().is_some_and(|&n| n <= 60), "{turns:?}");
        assert!(turns.windows(2).all(|w| w[1] - w[0] <= 60), "{turns:?}");
    }
    // Exact mode follows every step.
    let exact = orders(director(Differential::Exact, u64::MAX, &[]), &frames[..5]);
    assert!(exact[1..]
        .iter()
        .all(|o| o.changed.as_ref().is_some_and(|p| covers(p, 0, 0))));
}

#[test]
fn finished_segments_are_looked_at_but_not_compared() {
    let mut frames = vec![picture(0, 0); 9];
    put(&mut frames[7], 0, 0, 9);
    let found = orders(director(Differential::Exact, 3, &[2]), &frames);
    assert_eq!(found[3].changed, None);
    assert_eq!(found[6].changed, None);
    assert!(!found[7].changed.as_ref().unwrap().is_empty());
}
