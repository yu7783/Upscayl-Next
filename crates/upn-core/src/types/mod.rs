//! Payloads and results of `common/types/types.d.ts`.
//!
//! Field names are camelCase on the wire. Everything the page sends is read
//! leniently (see `de`), so a payload never fails for a null or missing field.
//! Enum-like fields that the page chooses from a list (`saveImageAs`, codecs)
//! stay strings; `image_format` and friends read them.

pub mod de;
mod image;
mod video;

pub use image::*;
pub use video::*;

/// The format of a picture that is written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ImageFormat {
    #[default]
    Png,
    Jpg,
    Webp,
}

impl ImageFormat {
    /// "jpg", "jpeg", "webp" or "png"; anything else is PNG.
    pub fn parse(text: &str) -> ImageFormat {
        match text.to_ascii_lowercase().as_str() {
            "jpg" | "jpeg" => ImageFormat::Jpg,
            "webp" => ImageFormat::Webp,
            _ => ImageFormat::Png,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpg => "jpg",
            ImageFormat::Webp => "webp",
        }
    }

    /// JPG has no alpha channel.
    pub fn keeps_transparency(self) -> bool {
        self != ImageFormat::Jpg
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn null_missing_and_numbers_as_strings_are_read() {
        let payload: ImageUpscaylPayload = serde_json::from_value(json!({
            "imagePath": "a.png", "scale": 4, "compression": "30", "gpuId": null,
            "customWidth": null, "tileSize": null, "model": "m", "saveImageAs": "jpg",
        }))
        .unwrap();
        assert_eq!(payload.scale, 4);
        assert_eq!(payload.compression, 30);
        assert_eq!(payload.gpu_id, "");
        assert_eq!(payload.custom_width, None);
        assert_eq!(payload.tile_size, 0);
        assert_eq!(payload.face_restore_strength, 70);
        assert!(!payload.overwrite && payload.threads.is_none());
        let nulls: ImageUpscaylPayload =
            serde_json::from_value(json!({"scale": null, "faceRestoreStrength": null})).unwrap();
        assert_eq!((nulls.scale, nulls.face_restore_strength), (4, 70));
        assert_eq!(ImageFormat::parse(&payload.save_image_as), ImageFormat::Jpg);
        let empty: ImageUpscaylPayload = serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty.output_path, "");

        let video: VideoUpscaylPayload = serde_json::from_value(json!({
            "videoPath": "a.mp4", "customWidth": "0", "trimStartSeconds": null,
            "trimEndSeconds": "2.5",
        }))
        .unwrap();
        assert!(video.keep_audio && video.resumable);
        assert_eq!(video.custom_width, None);
        assert_eq!(video.trim_start_seconds, None);
        assert_eq!(video.trim_end_seconds, Some(2.5));
    }

    #[test]
    fn results_are_written_in_camel_case() {
        let result = MultiModelResult {
            model_id: "m".into(),
            output_path: String::new(),
            duration_ms: 5,
            status: ItemStatus::Error,
            error: Some("x".into()),
            cached: false,
        };
        assert_eq!(
            serde_json::to_value(result).unwrap(),
            json!({"modelId":"m","outputPath":"","durationMs":5,"status":"error","error":"x"})
        );
    }
}
