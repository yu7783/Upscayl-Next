//! Video payloads, progress and saved sessions.

use serde::{Deserialize, Serialize};

use super::{de, ItemStatus, FACE_STRENGTH};
use crate::effort::Effort;

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoUpscaylPayload {
    #[serde(deserialize_with = "de::string")]
    pub video_path: String,
    #[serde(deserialize_with = "de::string")]
    pub output_path: String,
    #[serde(deserialize_with = "de::scale")]
    pub scale: u32,
    #[serde(deserialize_with = "de::string")]
    pub model: String,
    #[serde(deserialize_with = "de::string")]
    pub gpu_id: String,
    #[serde(deserialize_with = "de::string")]
    pub save_image_as: String,
    #[serde(deserialize_with = "de::u32")]
    pub compression: u32,
    #[serde(deserialize_with = "de::positive")]
    pub custom_width: Option<u32>,
    #[serde(deserialize_with = "de::bool")]
    pub use_custom_width: bool,
    #[serde(deserialize_with = "de::u32")]
    pub tile_size: u32,
    #[serde(deserialize_with = "de::bool")]
    pub tta_mode: bool,
    #[serde(deserialize_with = "de::opt_string")]
    pub threads: Option<String>,
    /// "h264", "h265" or "vp9".
    #[serde(deserialize_with = "de::string")]
    pub video_codec: String,
    /// "mp4", "mkv" or "webm".
    #[serde(deserialize_with = "de::string")]
    pub video_container: String,
    /// "high", "balanced" or "compact".
    #[serde(deserialize_with = "de::string")]
    pub video_quality: String,
    #[serde(deserialize_with = "de::bool_on")]
    pub keep_audio: bool,
    #[serde(deserialize_with = "de::bool_on")]
    pub keep_gif: bool,
    /// "jpg" or "png".
    #[serde(deserialize_with = "de::string")]
    pub intermediate_format: String,
    #[serde(deserialize_with = "de::bool_on")]
    pub use_hardware_encoding: bool,
    #[serde(deserialize_with = "de::bool_on")]
    pub deduplicate_frames: bool,
    #[serde(deserialize_with = "de::opt_f64")]
    pub trim_start_seconds: Option<f64>,
    #[serde(deserialize_with = "de::opt_f64")]
    pub trim_end_seconds: Option<f64>,
    #[serde(deserialize_with = "de::bool_on")]
    pub resumable: bool,
    #[serde(deserialize_with = "de::opt_string")]
    pub resume_session_id: Option<String>,
    /// 1, 2 or 4.
    #[serde(deserialize_with = "de::u32")]
    pub frame_interpolation: u32,
    /// "auto", "rife" or "ffmpeg".
    #[serde(deserialize_with = "de::string")]
    pub interpolation_engine: String,
    #[serde(deserialize_with = "de::bool")]
    pub face_restore: bool,
    #[serde(deserialize_with = "de::strength")]
    pub face_restore_strength: u32,
    /// Compute only what changed since the frame before: "off", "exact" (same
    /// result as computing all) or "noise" (small differences count as none).
    #[serde(deserialize_with = "de::string")]
    pub differential: String,
    /// How much work "Auto" may do; nothing for other models.
    #[serde(deserialize_with = "de::effort")]
    pub effort: Effort,
}

impl Default for VideoUpscaylPayload {
    fn default() -> Self {
        VideoUpscaylPayload {
            video_path: String::new(),
            output_path: String::new(),
            scale: 4,
            model: String::new(),
            gpu_id: String::new(),
            save_image_as: "png".into(),
            compression: 0,
            custom_width: None,
            use_custom_width: false,
            tile_size: 0,
            tta_mode: false,
            threads: None,
            video_codec: "h264".into(),
            video_container: "mp4".into(),
            video_quality: "balanced".into(),
            keep_audio: true,
            keep_gif: true,
            intermediate_format: "jpg".into(),
            use_hardware_encoding: true,
            deduplicate_frames: true,
            trim_start_seconds: None,
            trim_end_seconds: None,
            resumable: true,
            resume_session_id: None,
            frame_interpolation: 1,
            interpolation_engine: "auto".into(),
            face_restore: false,
            face_restore_strength: FACE_STRENGTH,
            differential: "exact".into(),
            effort: Effort::default(),
        }
    }
}

/// `video` holds the shared settings; its `videoPath` is empty.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BatchVideoUpscaylPayload {
    #[serde(deserialize_with = "de::strings")]
    pub video_paths: Vec<String>,
    #[serde(flatten)]
    pub video: VideoUpscaylPayload,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct SourceStreams {
    /// Codec of every audio track, none when FFmpeg does not know it.
    pub audio: Vec<Option<String>>,
    pub subtitles: Vec<Option<String>>,
    pub attachments: u32,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct VideoSourceColor {
    pub matrix: String,
    pub range: String,
    pub transfer: Option<String>,
    pub primaries: Option<String>,
    pub chroma: String,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoMediaInfo {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub fps_rational: String,
    pub duration: f64,
    pub estimated_frames: u64,
    pub has_audio: bool,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub source_streams: Option<SourceStreams>,
    pub file_size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<VideoSourceColor>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FfmpegStatus {
    pub available: bool,
    pub can_install: bool,
    pub has_ffmpeg: bool,
    pub has_ffprobe: bool,
    pub ffmpeg_path: Option<String>,
    pub ffprobe_path: Option<String>,
    pub version: Option<String>,
    pub hw_encoders: Vec<String>,
    pub has_rife: bool,
    pub rife_path: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct FfmpegInstallProgress {
    /// "downloading" or "installing".
    pub stage: String,
    pub percent: u32,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoProgressInfo {
    /// "preparing", "extracting", "upscaling", "interpolating" or "encoding".
    pub stage: String,
    pub stage_index: u32,
    pub total_stages: u32,
    pub percent: f64,
    pub completed_frames: u64,
    pub total_frames: u64,
    pub chunk: u32,
    pub total_chunks: u32,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
pub struct TimeRange {
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoDoneInfo {
    pub output_path: String,
    pub input_path: String,
    pub file_size: u64,
    pub duration_ms: u64,
    pub total_frames: u64,
    pub model: String,
    pub scale_label: String,
    pub codec: String,
    pub container: String,
    pub used_encoder: String,
    pub skipped_duplicate_frames: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interpolation_factor: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub interpolation_engine_used: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trimmed_range: Option<TimeRange>,
    /// Which parts of the model family made the frames, for the automatic
    /// mixture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models_used: Option<ModelsUsed>,
    /// Share of the pixels taken over from the frame before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reused_share: Option<f64>,
}

/// Shares of the frames, 0 to 1, adding up to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
pub struct ModelsUsed {
    pub real: f64,
    pub anime: f64,
    pub core: f64,
}

/// The manifest of a resumable job, as saved on disk. Sessions of version 2
/// are read with this too, to offer to start them again.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoSessionManifest {
    pub session_id: String,
    pub input_video: String,
    pub output_base_path: String,
    pub output_file: String,
    pub model: String,
    #[serde(deserialize_with = "de::string")]
    pub scale: String,
    pub use_custom_width: bool,
    #[serde(deserialize_with = "de::string")]
    pub custom_width: String,
    #[serde(deserialize_with = "de::string")]
    pub gpu_id: String,
    #[serde(deserialize_with = "de::u32")]
    pub tile_size: u32,
    pub tta_mode: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threads: Option<String>,
    pub video_codec: String,
    pub video_container: String,
    pub video_quality: String,
    pub keep_audio: bool,
    pub has_audio: bool,
    pub intermediate_format: String,
    pub use_hardware_encoding: bool,
    pub deduplicate_frames: bool,
    #[serde(deserialize_with = "de::u32")]
    pub frame_interpolation: u32,
    pub interpolation_engine: String,
    pub trim_start_seconds: Option<f64>,
    pub trim_end_seconds: Option<f64>,
    pub fps: f64,
    pub fps_rational: String,
    pub duration: f64,
    pub total_frames: u64,
    pub chunk_size: u64,
    pub total_chunks: u64,
    pub completed_chunks: Vec<u64>,
    pub skipped_duplicate_frames: u64,
    pub created_at: f64,
    pub updated_at: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_size: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_mtime_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used_encoder: Option<String>,
    /// 1 = explicit BT.709 conversion; none in older sessions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color_pipeline: Option<u32>,
    /// 3; none in sessions of version 2, which cannot be resumed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<u32>,
    /// What upscaled the finished segments, with its version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_hash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pipeline_version: Option<u32>,
    /// "hw" or "sw".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decode_mode: Option<String>,
    /// As the request's, so that a resumed job does the same.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub differential: Option<String>,
    /// As the request's; none is medium, also in sessions from before there were
    /// levels.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Source frames in each finished segment.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub segment_frames: std::collections::BTreeMap<u64, u64>,
    /// Set in the list for the page: offer to start again instead of resuming.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub legacy: bool,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchVideoItemResult {
    pub video_path: String,
    pub status: ItemStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done_info: Option<VideoDoneInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchVideoProgressInfo {
    /// Counts from 1.
    pub video_index: usize,
    pub total_videos: usize,
    pub current_video_path: String,
    pub completed_videos: usize,
    pub video_progress: Option<VideoProgressInfo>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct BatchVideoDonePayload {
    pub results: Vec<BatchVideoItemResult>,
    pub stopped: bool,
}

/// The event of a finished segment that the page can play.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoSegment {
    pub session_id: String,
    pub index: u64,
    pub path: String,
    pub start_seconds: f64,
    pub duration_seconds: f64,
    pub playable: bool,
}
