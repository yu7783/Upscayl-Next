//! Image, comparison, batch, model and queue payloads.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::de;
use crate::effort::Effort;

/// The strength of face restoration when the page sends none.
pub const FACE_STRENGTH: u32 = 70;

/// The settings that all image jobs share, then the fields of the single image
/// and double upscale commands. Double upscale ignores `overwrite`.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ImageUpscaylPayload {
    #[serde(deserialize_with = "de::string")]
    pub image_path: String,
    #[serde(deserialize_with = "de::string")]
    pub output_path: String,
    #[serde(deserialize_with = "de::scale")]
    pub scale: u32,
    #[serde(deserialize_with = "de::string")]
    pub model: String,
    /// "", "0" or "0,1".
    #[serde(deserialize_with = "de::string")]
    pub gpu_id: String,
    #[serde(deserialize_with = "de::string")]
    pub save_image_as: String,
    #[serde(deserialize_with = "de::bool")]
    pub overwrite: bool,
    #[serde(deserialize_with = "de::u32")]
    pub compression: u32,
    #[serde(deserialize_with = "de::positive")]
    pub custom_width: Option<u32>,
    #[serde(deserialize_with = "de::bool")]
    pub use_custom_width: bool,
    /// 0 is automatic.
    #[serde(deserialize_with = "de::u32")]
    pub tile_size: u32,
    #[serde(deserialize_with = "de::bool")]
    pub tta_mode: bool,
    #[serde(deserialize_with = "de::bool")]
    pub copy_metadata: bool,
    #[serde(deserialize_with = "de::opt_string")]
    pub threads: Option<String>,
    #[serde(deserialize_with = "de::bool")]
    pub face_restore: bool,
    #[serde(deserialize_with = "de::strength")]
    pub face_restore_strength: u32,
    /// How much work "Auto" may do; nothing for other models.
    #[serde(deserialize_with = "de::effort")]
    pub effort: Effort,
}

impl Default for ImageUpscaylPayload {
    fn default() -> Self {
        ImageUpscaylPayload {
            image_path: String::new(),
            output_path: String::new(),
            scale: 4,
            model: String::new(),
            gpu_id: String::new(),
            save_image_as: "png".into(),
            overwrite: false,
            compression: 0,
            custom_width: None,
            use_custom_width: false,
            tile_size: 0,
            tta_mode: false,
            copy_metadata: false,
            threads: None,
            face_restore: false,
            face_restore_strength: FACE_STRENGTH,
            effort: Effort::default(),
        }
    }
}

pub type DoubleUpscaylPayload = ImageUpscaylPayload;

/// `image` holds the shared settings; its `imagePath` is empty.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BatchUpscaylPayload {
    /// A folder, or one `.cbz` comic.
    #[serde(deserialize_with = "de::string")]
    pub batch_folder_path: String,
    #[serde(deserialize_with = "de::bool")]
    pub include_subfolders: bool,
    /// Only these images directly in the folder; everything if none.
    pub files: Option<Vec<String>>,
    #[serde(deserialize_with = "de::bool")]
    pub double_upscale: bool,
    #[serde(flatten)]
    pub image: ImageUpscaylPayload,
}

/// `image.model` is empty; `models` is used.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MultiModelUpscaylPayload {
    #[serde(deserialize_with = "de::strings")]
    pub models: Vec<String>,
    #[serde(deserialize_with = "de::bool")]
    pub double_upscale: bool,
    #[serde(flatten)]
    pub image: ImageUpscaylPayload,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct RoiRect {
    #[serde(deserialize_with = "de::f64")]
    pub x: f64,
    #[serde(deserialize_with = "de::f64")]
    pub y: f64,
    #[serde(deserialize_with = "de::f64")]
    pub width: f64,
    #[serde(deserialize_with = "de::f64")]
    pub height: f64,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoiUpscaylPayload {
    pub roi: RoiRect,
    #[serde(deserialize_with = "de::strings")]
    pub models: Vec<String>,
    #[serde(deserialize_with = "de::bool")]
    pub double_upscale: bool,
    #[serde(flatten)]
    pub image: ImageUpscaylPayload,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ItemStatus {
    #[default]
    Done,
    Error,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MultiModelResult {
    pub model_id: String,
    /// Empty on error.
    pub output_path: String,
    pub duration_ms: u64,
    pub status: ItemStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub cached: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MultiModelProgressInfo {
    pub model_index: usize,
    pub total_models: usize,
    pub model_id: String,
    pub pass: u32,
    pub total_passes: u32,
    pub model_percent: u32,
    pub overall_percent: u32,
    pub completed_models: usize,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MultiModelDonePayload {
    pub results: Vec<MultiModelResult>,
    pub stopped: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoiUpscaylDonePayload {
    pub crop_input_path: String,
    pub roi: RoiRect,
    pub results: Vec<MultiModelResult>,
    pub stopped: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MultiModelTrashPayload {
    #[serde(deserialize_with = "de::strings")]
    pub file_paths: Vec<String>,
    #[serde(deserialize_with = "de::strings")]
    pub protected_paths: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct TrashFailure {
    pub path: String,
    pub error: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct MultiModelTrashResult {
    pub trashed: Vec<String>,
    pub failed: Vec<TrashFailure>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BlendImagesPayload {
    #[serde(deserialize_with = "de::string")]
    pub image_a_path: String,
    #[serde(deserialize_with = "de::string")]
    pub image_b_path: String,
    #[serde(deserialize_with = "de::string")]
    pub output_dir: String,
    #[serde(deserialize_with = "de::string")]
    pub base_name: String,
    #[serde(deserialize_with = "de::string")]
    pub label_a: String,
    #[serde(deserialize_with = "de::string")]
    pub label_b: String,
    /// None (not a number) means 50.
    #[serde(deserialize_with = "de::opt_f64")]
    pub alpha_percent: Option<f64>,
    #[serde(deserialize_with = "de::string")]
    pub save_image_as: String,
    #[serde(deserialize_with = "de::u32")]
    pub compression: u32,
    #[serde(deserialize_with = "de::bool")]
    pub copy_metadata: bool,
    #[serde(deserialize_with = "de::opt_string")]
    pub source_metadata_path: Option<String>,
}

impl Default for BlendImagesPayload {
    fn default() -> Self {
        BlendImagesPayload {
            image_a_path: String::new(),
            image_b_path: String::new(),
            output_dir: String::new(),
            base_name: String::new(),
            label_a: String::new(),
            label_b: String::new(),
            alpha_percent: None,
            save_image_as: "png".into(),
            compression: 0,
            copy_metadata: false,
            source_metadata_path: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BlendImagesResult {
    pub output_path: String,
    pub width: u32,
    pub height: u32,
    pub alpha_percent: u32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FaceRestoreStatus {
    pub available: bool,
    pub engines: Vec<String>,
    pub python_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderProgressInfo {
    pub pass: u32,
    pub total_passes: u32,
    pub completed: usize,
    pub total: usize,
    pub fraction: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PassInfo {
    pub pass: u32,
    pub total_passes: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelManagerProgressInfo {
    pub model_id: String,
    pub file_index: usize,
    pub total_files: usize,
    pub current_file: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub percent: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct CatalogModelFile {
    pub filename: String,
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogModelStatus {
    pub id: String,
    pub name: String,
    pub description: String,
    /// "ncnn", "pytorch" or "onnx".
    pub engine: String,
    pub scale: u32,
    pub tags: Vec<String>,
    #[serde(rename = "sizeMB")]
    pub size_mb: f64,
    pub license: String,
    pub homepage: String,
    pub files: Vec<CatalogModelFile>,
    pub installed: bool,
    pub installed_files: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelManagerListResponse {
    pub models_dir: String,
    pub entries: Vec<CatalogModelStatus>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum QueueJobType {
    #[default]
    Image,
    Double,
    Batch,
    MultiModel,
    Video,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum QueueJobStatus {
    #[default]
    Pending,
    Running,
    Done,
    Error,
    Cancelled,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueJob {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: QueueJobType,
    pub label: String,
    pub detail: String,
    pub status: QueueJobStatus,
    /// 0 to 100.
    pub progress: u32,
    pub created_at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    /// As the page sent it.
    pub payload: Value,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueueSnapshot {
    pub jobs: Vec<QueueJob>,
    pub is_running: bool,
    pub is_paused: bool,
}

/// What `QUEUE_ADD` sends.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QueueAddPayload {
    #[serde(rename = "type")]
    pub kind: QueueJobType,
    #[serde(deserialize_with = "de::string")]
    pub label: String,
    #[serde(deserialize_with = "de::string")]
    pub detail: String,
    pub payload: Value,
    #[serde(deserialize_with = "de::bool")]
    pub auto_start: bool,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QueueReorderPayload {
    pub job_id: String,
    /// "up" or "down".
    pub direction: String,
}

/// An entry of `GET_OPENED_PATHS` and `OPEN_PATHS`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedPath {
    pub path: String,
    pub is_folder: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct ExplorerMenuStatus {
    pub supported: bool,
    pub enabled: bool,
}

/// What `PASTE_IMAGE` sends.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PasteImagePayload {
    #[serde(deserialize_with = "de::string")]
    pub name: String,
    #[serde(deserialize_with = "de::string")]
    pub path: String,
    #[serde(deserialize_with = "de::string")]
    pub extension: String,
    /// Base64.
    #[serde(deserialize_with = "de::string")]
    pub encoded_buffer: String,
}
