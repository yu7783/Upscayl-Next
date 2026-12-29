//! The names of results, as version 2 gives them, and the other small rules.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use crate::effort;
use crate::types::{ImageFormat, ImageUpscaylPayload, RoiRect};

/// Images that a folder batch takes. Version 2 left out "jfif" and "bmp".
const FOLDER_IMAGES: [&str; 6] = ["png", "jpg", "jpeg", "jfif", "webp", "bmp"];
/// Images that are pages of a comic.
const PAGES: [&str; 5] = ["png", "jpg", "jpeg", "jfif", "webp"];
/// The smallest side of a region preview.
const MIN_ROI: f64 = 16.0;

/// Name and extension; a leading dot starts no extension.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(dot) if dot > 0 => (&name[..dot], &name[dot + 1..]),
        _ => (name, ""),
    }
}

fn has_extension(name: &str, list: &[&str]) -> bool {
    list.contains(&split(name).1.to_ascii_lowercase().as_str())
}

pub(crate) fn is_folder_image(name: &str) -> bool {
    has_extension(name, &FOLDER_IMAGES)
}

pub(crate) fn is_comic(path: &Path) -> bool {
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cbz"))
}

/// Port of `mapBatchOutputs`: the result name of every image of a folder, in the
/// order of upscayl-bin, no two alike even without regard to case.
pub(crate) fn map_outputs(names: &[String], format: ImageFormat) -> Vec<(String, String)> {
    let format = format.extension();
    let mut sorted: Vec<&String> = names.iter().filter(|n| is_folder_image(n)).collect();
    // As JavaScript sorts.
    sorted.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
    let mut previous = None;
    let mut used = HashSet::new();
    sorted
        .into_iter()
        .map(|input| {
            let stem = split(input).0;
            let mut output = if previous == Some(stem) {
                format!("{input}.{format}")
            } else {
                previous = Some(stem);
                format!("{stem}.{format}")
            };
            if used.contains(&output.to_lowercase()) {
                output = format!("{input}.{format}");
            }
            let mut number = 2;
            while used.contains(&output.to_lowercase()) {
                output = format!("{stem}_{number}.{format}");
                number += 1;
            }
            used.insert(output.to_lowercase());
            (input.clone(), output)
        })
        .collect()
}

/// Results of earlier runs and temporary folders, which are never input.
pub(crate) fn is_generated_folder(name: &str) -> bool {
    if name == ".upscayl-tmp" {
        return true;
    }
    let name = name.to_ascii_lowercase();
    let Some(rest) = name.strip_prefix("upscayl_") else {
        return false;
    };
    let Some((format, rest)) = rest.split_once('_') else {
        return false;
    };
    let size = rest.strip_suffix("px").or_else(|| rest.strip_suffix('x'));
    ["png", "jpg", "jpeg", "webp"].contains(&format)
        && size.is_some_and(|size| {
            let model = size.trim_end_matches(|c: char| c.is_ascii_digit());
            model.len() < size.len() && model.len() > 1 && model.ends_with('_')
        })
}

/// "4", or "1920px" with a custom width.
fn size_label(settings: &ImageUpscaylPayload) -> String {
    match settings.custom_width {
        Some(width) if settings.use_custom_width => format!("{width}px"),
        _ => format!("{}x", settings.scale),
    }
}

pub(crate) fn batch_folder(settings: &ImageUpscaylPayload, format: ImageFormat) -> String {
    format!(
        "upscayl_{}_{}_{}",
        format.extension(),
        effort::name_of(settings.effort, &settings.model),
        size_label(settings)
    )
}

/// `name_upscayl_4x_model.png`; "4x2_" or "1920px_x2_" for a double upscale.
pub(crate) fn result_name(
    image: &Path,
    model: &str,
    settings: &ImageUpscaylPayload,
    double: bool,
) -> String {
    let stem = image.file_stem().unwrap_or_default().to_string_lossy();
    // The setting without a width counts as off, as in `render::size`; version 2
    // wrote "nullpx" into the name.
    let width = settings.custom_width.filter(|_| settings.use_custom_width);
    let size = match width {
        Some(width) if double => format!("{width}px_x2_"),
        Some(width) => format!("{width}px_"),
        None if double => format!("{}x2_", settings.scale),
        None => format!("{}x_", settings.scale),
    };
    let format = ImageFormat::parse(&settings.save_image_as).extension();
    let model = effort::name_of(settings.effort, model);
    format!("{stem}_upscayl_{size}{model}.{format}")
}

/// Trimmed, without empty and repeated ones, in the order chosen.
pub(crate) fn model_selection(models: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    models
        .iter()
        .map(|m| m.trim().to_string())
        .filter(|m| !m.is_empty() && seen.insert(m.clone()))
        .collect()
}

/// Progress of a whole comparison, 0 to 1. `pass` counts from 1, `fraction` is
/// that of the pass.
pub(crate) fn overall(index: usize, models: usize, pass: u32, passes: u32, fraction: f64) -> f64 {
    let done =
        (f64::from(pass.clamp(1, passes) - 1) + fraction.clamp(0.0, 1.0)) / f64::from(passes);
    ((index as f64 + done) / models.max(1) as f64).clamp(0.0, 1.0)
}

/// The region as whole pixels inside the picture, or none when it is smaller
/// than 16 x 16.
pub(crate) fn clamp_roi(roi: RoiRect, width: u32, height: u32) -> Option<(u32, u32, u32, u32)> {
    let (w, h) = (f64::from(width), f64::from(height));
    if w < MIN_ROI || h < MIN_ROI {
        return None;
    }
    // Math.round: halves go up.
    let round = |v: f64| (v + 0.5).floor();
    let x1 = round(roi.x).clamp(0.0, w - 1.0);
    let y1 = round(roi.y).clamp(0.0, h - 1.0);
    let x2 = round(roi.x + roi.width).clamp(x1, w);
    let y2 = round(roi.y + roi.height).clamp(y1, h);
    (x2 - x1 >= MIN_ROI && y2 - y1 >= MIN_ROI).then_some((
        x1 as u32,
        y1 as u32,
        (x2 - x1) as u32,
        (y2 - y1) as u32,
    ))
}

/// The share of the second picture in percent; 50 when it is not a number.
pub(crate) fn blend_percent(value: Option<f64>) -> u32 {
    value
        .filter(|v| v.is_finite())
        .map_or(50, |v| (v.clamp(0.0, 100.0) + 0.5).floor() as u32)
}

/// Only what file names cannot hold is replaced, so Japanese names stay apart.
fn sanitize(text: &str, length: usize) -> String {
    let mut result = String::new();
    let mut replaced = false;
    for c in text.trim().chars() {
        let bad = "<>:\"/\\|?*".contains(c) || c.is_control();
        if !bad {
            result.push(c);
        } else if !replaced {
            result.push('-');
        }
        replaced = bad;
    }
    let cut: String = result.chars().take(length).collect();
    let cut = cut.trim_end_matches(['.', ' ']);
    if cut.is_empty() {
        "img".into()
    } else {
        cut.into()
    }
}

/// `base_blend_A_60_B_40.png`
pub(crate) fn blend_name(
    base: &str,
    label_a: &str,
    label_b: &str,
    percent: u32,
    format: ImageFormat,
) -> String {
    let tag = |label: &str| {
        let words: Vec<&str> = label.split_whitespace().collect();
        sanitize(&words.join("-"), 32)
    };
    format!(
        "{}_blend_{}_{}_{}_{percent}.{}",
        sanitize(base, 100),
        tag(label_a),
        100 - percent,
        tag(label_b),
        format.extension()
    )
}

/// Pages a comic can have. macOS adds "._page.jpg" files without a picture.
pub(crate) fn is_comic_page(entry: &str) -> bool {
    let name = entry.rsplit('/').next().unwrap_or_default();
    !name.starts_with("._")
        && name
            .rsplit_once('.')
            .is_some_and(|(_, e)| PAGES.contains(&e.to_ascii_lowercase().as_str()))
}

/// A relative path, whatever the archive contained.
pub(crate) fn sanitize_entry(name: &str) -> String {
    let name = name.replace('\\', "/");
    let bytes = name.as_bytes();
    let drive = bytes.len() > 1 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':';
    name[if drive { 2 } else { 0 }..]
        .split('/')
        .filter(|part| !matches!(*part, "" | "." | ".."))
        .collect::<Vec<_>>()
        .join("/")
}

/// New names for the upscaled pages, unique within the archive.
pub(crate) fn page_names(entries: &[String], format: ImageFormat) -> HashMap<String, String> {
    let format = format.extension();
    let mut used: HashSet<String> = entries
        .iter()
        .filter(|name| !is_comic_page(name))
        .map(|name| name.to_lowercase())
        .collect();
    let mut result = HashMap::new();
    for page in entries.iter().filter(|name| is_comic_page(name)) {
        let stem = page.rsplit_once('.').map_or(page.as_str(), |(s, _)| s);
        let mut name = format!("{stem}.{format}");
        if used.contains(&name.to_lowercase()) {
            name = format!("{page}.{format}");
        }
        let mut number = 2;
        while used.contains(&name.to_lowercase()) {
            name = format!("{stem}_{number}.{format}");
            number += 1;
        }
        used.insert(name.to_lowercase());
        result.insert(page.clone(), name);
    }
    result
}

/// ZIP names carry no reliable encoding. Japanese Windows tools write Shift_JIS
/// without saying so.
pub(crate) fn decode_entry_name(raw: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(raw) {
        return text.to_string();
    }
    encoding_rs::SHIFT_JIS
        .decode_without_bom_handling_and_without_replacement(raw)
        .map_or_else(
            || raw.iter().map(|&b| char::from(b)).collect(),
            |text| text.into_owned(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outputs(names: &[&str]) -> Vec<String> {
        let names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
        map_outputs(&names, ImageFormat::Png)
            .into_iter()
            .map(|(_, output)| output)
            .collect()
    }

    /// hardening and fixes-image of version 2.
    #[test]
    fn batch_names_follow_the_binary_and_never_collide() {
        assert_eq!(
            outputs(&["b.jpg", "a.png", "a.jpg", "notes.txt", ".png"]),
            ["a.png", "a.png.png", "b.png"]
        );
        assert_eq!(
            outputs(&["a.jpg", "a.k.jpg", "a.png"]),
            ["a.png", "a.k.png", "a.png.png"]
        );
        assert_eq!(outputs(&["A.jpg", "a.png"]), ["A.png", "a.png.png"]);
        assert_eq!(outputs(&["x.jfif", "y.BMP"]), ["x.png", "y.png"]);
        let many = outputs(&["a.png.jpg", "a.jpg", "a.png"]);
        let unique: HashSet<_> = many.iter().map(|n| n.to_lowercase()).collect();
        assert_eq!(unique.len(), 3, "{many:?}");
    }

    #[test]
    fn folders_and_result_names() {
        assert!(is_generated_folder(".upscayl-tmp"));
        assert!(is_generated_folder("upscayl_png_remacri-4x_4x"));
        assert!(is_generated_folder("Upscayl_JPG_m_1920px"));
        assert!(!is_generated_folder("upscayl_photos"));
        assert!(!is_generated_folder("upscayl_png_4x"));

        let mut settings = ImageUpscaylPayload {
            model: "m".into(),
            ..Default::default()
        };
        let image = Path::new("dir/portrait.v2.jpg");
        let name = |s: &ImageUpscaylPayload, double| result_name(image, &s.model, s, double);
        assert_eq!(name(&settings, false), "portrait.v2_upscayl_4x_m.png");
        assert_eq!(name(&settings, true), "portrait.v2_upscayl_4x2_m.png");
        assert_eq!(
            batch_folder(&settings, ImageFormat::Png),
            "upscayl_png_m_4x"
        );
        // Without a width the setting is off, as in the size of the result.
        (settings.use_custom_width, settings.custom_width) = (true, None);
        assert_eq!(name(&settings, false), "portrait.v2_upscayl_4x_m.png");
        (settings.use_custom_width, settings.custom_width) = (true, Some(2048));
        assert_eq!(name(&settings, false), "portrait.v2_upscayl_2048px_m.png");
        assert_eq!(name(&settings, true), "portrait.v2_upscayl_2048px_x2_m.png");
        assert_eq!(
            batch_folder(&settings, ImageFormat::Jpg),
            "upscayl_jpg_m_2048px"
        );
    }

    /// multi-model.test.cjs, phase2 and fixes-image of version 2.
    #[test]
    fn selection_progress_region_and_blend_names() {
        let models = [" a ", "", "b", "a", "  "].map(String::from);
        assert_eq!(model_selection(&models), ["a", "b"]);
        assert_eq!(overall(0, 4, 1, 1, 0.0), 0.0);
        assert_eq!(overall(1, 4, 1, 1, 0.5), 0.375);
        assert_eq!(overall(3, 4, 1, 1, 1.0), 1.0);
        assert_eq!(overall(0, 2, 2, 2, 0.5), 0.375);
        assert_eq!(overall(1, 2, 1, 2, 1.0), 0.75);

        let roi = |x, y, width, height| RoiRect {
            x,
            y,
            width,
            height,
        };
        assert_eq!(
            clamp_roi(roi(-10.0, 20.4, 100.0, 1000.0), 64, 64),
            Some((0, 20, 64, 44))
        );
        assert_eq!(clamp_roi(roi(0.0, 0.0, 15.0, 40.0), 64, 64), None);
        assert_eq!(clamp_roi(roi(60.0, 0.0, 40.0, 40.0), 64, 64), None);
        assert_eq!(clamp_roi(roi(0.0, 0.0, 40.0, 40.0), 15, 64), None);

        assert_eq!(blend_percent(None), 50);
        assert_eq!(blend_percent(Some(-3.0)), 0);
        assert_eq!(blend_percent(Some(140.0)), 100);
        assert_eq!(blend_percent(Some(33.5)), 34);
        let name = |a, b| blend_name("写真", a, b, 40, ImageFormat::Png);
        assert_eq!(
            name("高画質 モデル", "B"),
            "写真_blend_高画質-モデル_60_B_40.png"
        );
        assert_ne!(name("あ", "B"), name("い", "B"));
        assert_eq!(name("a<>:b", "..."), "写真_blend_a-b_60_img_40.png");
    }

    /// v210-features of version 2.
    #[test]
    fn archive_names() {
        assert_eq!(decode_entry_name(&[0x91, 0xe6, 0x31, 0x98, 0x62]), "第1話");
        assert_eq!(decode_entry_name("第1話".as_bytes()), "第1話");
        assert_eq!(sanitize_entry("C:\\..\\..\\a/./b.jpg"), "a/b.jpg");
        assert!(is_comic_page("ch1/001.JPG") && !is_comic_page("ch1/._001.jpg"));
        let entries = ["001.jpg", "001.png", "ComicInfo.xml"].map(String::from);
        let names = page_names(&entries, ImageFormat::Png);
        assert_eq!(names["001.jpg"], "001.png");
        assert_eq!(names["001.png"], "001.png.png");
    }
}
