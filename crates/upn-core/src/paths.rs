//! Where the app keeps its data and finds what ships with it. Nothing else
//! computes these paths.

use std::path::{Path, PathBuf};

const APP_FOLDER: &str = "Upscayl-Next";

#[derive(Debug, Clone)]
pub struct Paths {
    /// Settings, caches, custom models: `%APPDATA%\Upscayl-Next`.
    pub data: PathBuf,
    /// `resources` next to the program, or in the repository.
    pub resources: PathBuf,
    /// Where temporary folders are made.
    pub temp: PathBuf,
    /// This program.
    pub exe: PathBuf,
}

impl Paths {
    /// `UPN_DATA_DIR` and `UPN_RESOURCES` override the usual places.
    pub fn detect() -> Paths {
        let exe = std::env::current_exe().unwrap_or_default();
        let data = variable("UPN_DATA_DIR").unwrap_or_else(default_data);
        let resources = variable("UPN_RESOURCES").unwrap_or_else(|| find_resources(&exe));
        Paths {
            data,
            resources,
            temp: std::env::temp_dir(),
            exe,
        }
    }

    /// The folder of upscayl-bin: `resources/bin`, or `resources/<os>/bin` in
    /// the repository.
    pub fn bin_dir(&self) -> PathBuf {
        let packaged = self.resources.join("bin");
        if packaged.is_dir() {
            return packaged;
        }
        let os = if cfg!(windows) {
            "win"
        } else if cfg!(target_os = "macos") {
            "mac"
        } else {
            "linux"
        };
        self.resources.join(os).join("bin")
    }

    /// Folders with bundled models. The repository keeps some of them in
    /// `models` next to `resources`.
    pub fn model_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = vec![self.resources.join("models")];
        if let Some(root) = self.repository() {
            dirs.push(root.join("models"));
        }
        dirs
    }

    /// The Python backend.
    pub fn native_dir(&self) -> PathBuf {
        let packaged = self.resources.join("native");
        match self.repository() {
            Some(root) if !packaged.is_dir() => root.join("native"),
            _ => packaged,
        }
    }

    /// The repository, when the resources are those of a source tree.
    fn repository(&self) -> Option<&Path> {
        self.resources
            .parent()
            .filter(|root| root.join("Cargo.toml").is_file())
    }
}

fn variable(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(|value| std::path::absolute(&value).unwrap_or_else(|_| value.into()))
}

fn default_data() -> PathBuf {
    let base = if cfg!(windows) {
        variable("APPDATA")
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|home| home.join("Library/Application Support"))
    } else {
        variable("XDG_CONFIG_HOME").or_else(|| variable("HOME").map(|home| home.join(".config")))
    };
    base.unwrap_or_else(std::env::temp_dir).join(APP_FOLDER)
}

/// Next to the program when installed. In development the program is somewhere
/// below the repository, which has the `resources` folder.
fn find_resources(exe: &Path) -> PathBuf {
    let beside = exe.with_file_name("resources");
    let has_content = |folder: &Path| folder.join("models").is_dir();
    if has_content(&beside) {
        return beside;
    }
    exe.ancestors()
        .skip(1)
        .find(|folder| {
            folder.join("Cargo.toml").is_file() && has_content(&folder.join("resources"))
        })
        .map(|root| root.join("resources"))
        .unwrap_or(beside)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_tree_is_found_from_below_it() {
        let root = crate::testing::TempFolder::new("paths");
        let repository = root.path().join("repo");
        std::fs::create_dir_all(repository.join("resources/models")).unwrap();
        std::fs::write(repository.join("Cargo.toml"), "").unwrap();
        let exe = repository.join("target/debug/app.exe");
        let resources = find_resources(&exe);
        assert_eq!(resources, repository.join("resources"));
        let paths = Paths {
            data: root.path().join("data"),
            resources,
            temp: root.path().to_path_buf(),
            exe,
        };
        assert_eq!(paths.native_dir(), repository.join("native"));
        assert_eq!(paths.model_dirs()[1], repository.join("models"));
    }

    #[test]
    fn an_installed_app_uses_the_folder_beside_it() {
        let root = crate::testing::TempFolder::new("paths-installed");
        let exe = root.path().join("Upscayl-Next.exe");
        std::fs::create_dir_all(root.path().join("resources/models")).unwrap();
        std::fs::create_dir_all(root.path().join("resources/bin")).unwrap();
        let resources = find_resources(&exe);
        assert_eq!(resources, root.path().join("resources"));
        let paths = Paths {
            data: PathBuf::new(),
            resources: resources.clone(),
            temp: PathBuf::new(),
            exe,
        };
        assert_eq!(paths.bin_dir(), resources.join("bin"));
        assert_eq!(paths.native_dir(), resources.join("native"));
        assert_eq!(paths.model_dirs(), vec![resources.join("models")]);
    }
}
