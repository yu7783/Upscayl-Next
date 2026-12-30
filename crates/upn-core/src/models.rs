//! Which files belong to a model id and which runtime can run it.

use std::path::{Path, PathBuf};

use upn_engine::graph::Graph;

use crate::content::Shares;
use crate::effort::{Effort, Kind, Plan};
use crate::family::{AUTO_ID, CORE_ID};
use crate::paths::Paths;
use crate::{Error, Result};

/// Ids whose files ship with the app.
pub const BUNDLED: [&str; 13] = [
    "upscayl-standard-4x",
    "upscayl-lite-4x",
    "high-fidelity-4x",
    "remacri-4x",
    "ultramix-balanced-4x",
    "ultrasharp-4x",
    "digital-art-4x",
    "orca-sr-core-x2",
    "orca-sr-real-x2",
    "orca-sr-anime-x2",
    "realesr-animevideov3-x2",
    "realesr-animevideov3-x3",
    "realesr-animevideov3-x4",
];

const NCNN_EXTENSIONS: [&str; 2] = [".param", ".bin"];
const NATIVE_EXTENSIONS: [&str; 5] = [".pth", ".pt", ".ckpt", ".safetensors", ".onnx"];

/// The lower-cased extension with its dot, or "".
fn extension(name: &str) -> String {
    name.rfind('.')
        .map_or_else(String::new, |dot| name[dot..].to_lowercase())
}

/// `token` in `value`, not surrounded by letters or digits.
fn has_token(value: &str, token: &str) -> bool {
    let boundary = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
    value.match_indices(token).any(|(start, _)| {
        boundary(value[..start].chars().next_back())
            && boundary(value[start + token.len()..].chars().next())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelEngine {
    Ncnn,
    Onnx,
    Pytorch,
    Diffusion,
    Transformer,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compatibility {
    pub engine: ModelEngine,
    pub supported_by_built_in_engine: bool,
    /// Runs in the optional Python backend.
    pub requires_optional_backend: bool,
    pub label: String,
}

fn compatibility_of(engine: ModelEngine, optional: bool, label: &str) -> Compatibility {
    Compatibility {
        engine,
        supported_by_built_in_engine: engine != ModelEngine::Unknown,
        requires_optional_backend: optional,
        label: label.to_string(),
    }
}

/// Port of `getModelCompatibility`: by extension, else by the name of the
/// architecture.
pub fn compatibility(model_id: &str) -> Compatibility {
    use ModelEngine::*;
    let value = model_id.to_lowercase();
    let ext = extension(&value);
    if NCNN_EXTENSIONS.contains(&ext.as_str()) {
        return compatibility_of(Ncnn, false, "NCNN");
    }
    if NATIVE_EXTENSIONS.contains(&ext.as_str()) {
        let by_name = compatibility(&value[..value.len() - ext.len()]);
        let (engine, kind) = if ext == ".onnx" {
            (Onnx, "ONNX")
        } else {
            (Pytorch, "PyTorch")
        };
        let label = match by_name.engine {
            Diffusion | Transformer => format!("{kind} / {}", by_name.label),
            _ => kind.to_string(),
        };
        return compatibility_of(engine, true, &label);
    }
    let diffusion = ["sdxl", "diffusion", "stable-diffusion", "stablediffusion"];
    if value.contains("supir") || diffusion.iter().any(|t| has_token(&value, t)) {
        return compatibility_of(Diffusion, true, "Diffusion / SUPIR");
    }
    // The token keeps words like "what" from matching.
    if has_token(&value, "hat")
        || value.contains("hybrid attention")
        || value.contains("hybridattention")
    {
        return compatibility_of(Transformer, true, "HAT");
    }
    if value.contains("nomos8kdat")
        || has_token(&value, "dat")
        || has_token(&value, "dat2")
        || value.contains("dual aggregation")
    {
        return compatibility_of(Transformer, true, "DAT / DAT2");
    }
    compatibility_of(Ncnn, false, "NCNN")
}

/// Port of `getModelFileSupport`, for a file in the custom models folder.
/// Returns the classification and the extension.
pub fn file_support(file_name: &str) -> (Compatibility, String) {
    use ModelEngine::*;
    let ext = extension(file_name);
    let support = if NCNN_EXTENSIONS.contains(&ext.as_str()) {
        compatibility_of(Ncnn, false, "NCNN")
    } else if NATIVE_EXTENSIONS.contains(&ext.as_str()) {
        let by_name = compatibility(&file_name[..file_name.len() - ext.len()]);
        let (engine, mut label) = if ext == ".onnx" {
            (Onnx, "ONNX".to_string())
        } else {
            (Pytorch, "PyTorch".to_string())
        };
        if !matches!(by_name.engine, Ncnn | Unknown) {
            label = format!("{label} / {}", by_name.label);
        }
        compatibility_of(engine, true, &label)
    } else {
        compatibility_of(Unknown, true, "Unknown")
    };
    (support, ext)
}

pub fn has_external_extension(model_id: &str) -> bool {
    NATIVE_EXTENSIONS.contains(&extension(model_id).as_str())
}

/// File names to look for when a model id has no extension.
pub fn native_file_candidates(model_id: &str) -> Vec<String> {
    if has_external_extension(model_id) {
        return vec![model_id.to_string()];
    }
    [
        ".safetensors",
        ".pth",
        ".pt",
        ".ckpt",
        ".onnx",
        ".yaml",
        ".yml",
    ]
    .iter()
    .map(|ext| format!("{model_id}{ext}"))
    .collect()
}

/// Which program family runs a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Runtime {
    /// upn-engine, or upscayl-bin for what the engine cannot do.
    Ncnn,
    Python,
}

/// Port of `resolveModelRuntime`. A transformer-sounding name can still have an
/// ncnn pair, which then wins.
pub fn resolve_runtime(model_id: &str, has_ncnn_files: bool) -> Runtime {
    let ext = extension(model_id);
    if model_id.is_empty() || NCNN_EXTENSIONS.contains(&ext.as_str()) {
        return Runtime::Ncnn;
    }
    if has_external_extension(model_id) {
        return Runtime::Python;
    }
    if has_ncnn_files || compatibility(model_id).engine == ModelEngine::Ncnn {
        Runtime::Ncnn
    } else {
        Runtime::Python
    }
}

/// Short name of the Python engine used for a model.
pub fn native_engine_label(model_id: &str) -> &'static str {
    if extension(model_id) == ".onnx" {
        return "ONNX Runtime";
    }
    match compatibility(model_id).engine {
        ModelEngine::Diffusion => "SUPIR",
        ModelEngine::Transformer => "HAT / DAT",
        _ => "PyTorch",
    }
}

/// The scale that the name promises, as version 2 uses it for file names and
/// upscayl-bin assumes it. The real one is `graph_scale`.
pub fn name_scale(model_id: &str) -> u32 {
    let name = model_id.to_lowercase();
    if name.contains("x2") || name.contains("2x") {
        2
    } else if name.contains("x3") || name.contains("3x") {
        3
    } else {
        4
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSpec {
    pub id: String,
    /// The folder with the files of the model.
    pub dir: PathBuf,
    pub runtime: Runtime,
}

impl ModelSpec {
    /// The id without ".param" or ".bin". What mixes several models has the
    /// name of its first one wherever nothing is mixed.
    pub fn ncnn_name(&self) -> &str {
        if let Some(name) = stand_in(&self.id) {
            return name;
        }
        let ext = extension(&self.id);
        if NCNN_EXTENSIONS.contains(&ext.as_str()) {
            &self.id[..self.id.len() - ext.len()]
        } else {
            &self.id
        }
    }

    fn has_ncnn_files(&self) -> bool {
        let name = self.ncnn_name();
        NCNN_EXTENSIONS
            .iter()
            .all(|ext| self.dir.join(format!("{name}{ext}")).is_file())
    }

    /// What the network does for each input pixel. Fails like `graph_scale`.
    pub(crate) fn work(&self) -> Result<Work> {
        if self.runtime == Runtime::Python {
            return Err(Error::Unsupported("a Python model".into()));
        }
        let layers = upn_engine::ncnn::load(&self.dir, self.ncnn_name())?;
        let graph = Graph::new(&layers)?;
        Ok(Work {
            scale: graph.scale,
            macs: graph.macs_per_pixel(),
        })
    }

    /// The scale of the network itself. Fails for Python models and for graphs
    /// that the engine does not understand (`Unsupported`).
    pub fn graph_scale(&self) -> Result<u32> {
        Ok(self.work()?.scale)
    }
}

/// See `ModelSpec::work`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Work {
    pub scale: u32,
    /// Multiply-adds per input pixel.
    pub macs: f64,
}

/// The plan for a picture with this content when `id` is "Auto". Every other
/// id is returned unchanged.
pub fn resolve_picture_model(id: &str, shares: &Shares, effort: Effort) -> String {
    if id != AUTO_ID {
        return id.to_string();
    }
    let kind = Kind::of(shares);
    Plan { effort, kind }.id()
}

/// The bundled model that has the files for an id which is not a model itself.
fn stand_in(id: &str) -> Option<&'static str> {
    if id == AUTO_ID {
        return Some(CORE_ID);
    }
    Plan::parse(id).map(|plan| plan.models()[0])
}

/// Where the files of `id` are. Bundled ids are taken from the app, all others
/// from the custom models folder, or from the app when none is set.
pub fn locate(id: &str, custom_dir: Option<&Path>, paths: &Paths) -> Result<ModelSpec> {
    // The id becomes a file name.
    if id.is_empty() || id.contains(['/', '\\', ':']) || id == ".." {
        return Err(Error::Failed(format!("Invalid model name: {id}")));
    }
    let bundled = paths.model_dirs();
    let stand_in = stand_in(id);
    let file = stand_in.unwrap_or(id);
    let has = |dir: &Path| {
        dir.join(format!("{file}.param")).is_file() || dir.join(format!("{file}.bin")).is_file()
    };
    let in_app = bundled
        .iter()
        .find(|dir| has(dir))
        .or_else(|| bundled.first())
        .cloned()
        .unwrap_or_else(|| paths.resources.join("models"));
    let dir = match custom_dir {
        Some(custom) if !BUNDLED.contains(&id) && stand_in.is_none() => custom.to_path_buf(),
        _ => in_app,
    };
    let mut spec = ModelSpec {
        id: id.to_string(),
        dir,
        runtime: Runtime::Ncnn,
    };
    spec.runtime = resolve_runtime(id, spec.has_ncnn_files());
    Ok(spec)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::TempFolder;
    use ModelEngine::*;

    /// model-compatibility.test.cjs of version 2.
    #[test]
    fn engines_and_labels_follow_the_name_and_extension() {
        for (id, engine, label) in [
            ("upscayl-standard-4x", Ncnn, "NCNN"),
            ("4x-HAT.param", Ncnn, "NCNN"),
            ("model.BIN", Ncnn, "NCNN"),
            ("4xNomos8kDAT", Transformer, "DAT / DAT2"),
            ("4x-DAT2", Transformer, "DAT / DAT2"),
            ("HAT_SRx4", Transformer, "HAT"),
            ("what-4x", Ncnn, "NCNN"),
            ("data-4x", Ncnn, "NCNN"),
            ("SUPIR-v0Q", Diffusion, "Diffusion / SUPIR"),
            ("my-sdxl-up", Diffusion, "Diffusion / SUPIR"),
            ("foo.onnx", Onnx, "ONNX"),
            ("4x-HAT.onnx", Onnx, "ONNX / HAT"),
            ("SUPIR.safetensors", Pytorch, "PyTorch / Diffusion / SUPIR"),
            ("x.pth", Pytorch, "PyTorch"),
        ] {
            let got = compatibility(id);
            assert_eq!((got.engine, got.label.as_str()), (engine, label), "{id}");
            assert_eq!(got.requires_optional_backend, engine != Ncnn, "{id}");
        }
        assert_eq!(file_support("a.PTH").0.engine, Pytorch);
        assert_eq!(file_support("4x-DAT.ckpt").0.label, "PyTorch / DAT / DAT2");
        let (unknown, ext) = file_support("readme.txt");
        assert_eq!((unknown.engine, ext.as_str()), (Unknown, ".txt"));
        assert!(!unknown.supported_by_built_in_engine);
    }

    /// model-runtime.test.cjs of version 2.
    #[test]
    fn the_runtime_is_chosen_as_in_version_2() {
        assert_eq!(resolve_runtime("", false), Runtime::Ncnn);
        assert_eq!(resolve_runtime("upscayl-standard-4x", false), Runtime::Ncnn);
        assert_eq!(resolve_runtime("4x-HAT", false), Runtime::Python);
        assert_eq!(resolve_runtime("4x-HAT", true), Runtime::Ncnn);
        assert_eq!(resolve_runtime("4x-HAT.param", false), Runtime::Ncnn);
        assert_eq!(resolve_runtime("model.safetensors", true), Runtime::Python);
        assert_eq!(native_engine_label("a.onnx"), "ONNX Runtime");
        assert_eq!(native_engine_label("SUPIR"), "SUPIR");
        assert_eq!(native_engine_label("4x-DAT"), "HAT / DAT");
        assert_eq!(native_engine_label("net.pth"), "PyTorch");
        assert_eq!(native_file_candidates("a.pth"), ["a.pth"]);
        assert_eq!(native_file_candidates("a")[0], "a.safetensors");
        assert_eq!(native_file_candidates("a").len(), 7);
        for (id, scale) in [("orca-sr-core-x2", 2), ("2x-net", 2), ("x3", 3), ("net", 4)] {
            assert_eq!(name_scale(id), scale, "{id}");
        }
    }

    #[test]
    fn files_are_located_and_the_scale_comes_from_the_graph() {
        let folder = TempFolder::new("models");
        let paths = crate::testing::paths(folder.path());
        for id in ["upscayl-lite-4x", "orca-sr-core-x2"] {
            let spec = locate(id, Some(folder.path()), &paths).unwrap();
            assert!(spec.dir.join(format!("{id}.param")).is_file(), "{id}");
        }
        let spec = locate("orca-sr-core-x2", None, &paths).unwrap();
        assert_eq!(spec.graph_scale().unwrap(), 2);
        // The members of the family are the app's own, also before they exist.
        for id in ["orca-sr-real-x2", "orca-sr-anime-x2"] {
            let spec = locate(id, Some(folder.path()), &paths).unwrap();
            assert_ne!(spec.dir, folder.path(), "{id}");
        }
        let custom = locate("mine.pth", Some(folder.path()), &paths).unwrap();
        assert_eq!(custom.dir, folder.path());
        assert_eq!(custom.runtime, Runtime::Python);
        assert!(locate("..\\x", None, &paths).is_err());
    }
}
