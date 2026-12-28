//! Where Python is looked for. A test binary of its own, because it changes the
//! environment and the current folder.

use std::path::{Path, PathBuf};

use upn_core::fallback::find_python;
use upn_core::testing::TempFolder;
use upn_core::Paths;

const EXE: &str = std::env::consts::EXE_SUFFIX;

/// A program that answers `--version` like Python does.
fn program(folder: &Path, name: &str) -> PathBuf {
    std::fs::create_dir_all(folder).unwrap();
    let file = folder.join(format!("{name}{EXE}"));
    #[cfg(windows)]
    std::fs::copy(upn_core::process::system_tool("curl.exe"), &file).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::write(&file, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    file
}

fn venv(folder: &Path) -> PathBuf {
    if cfg!(windows) {
        program(&folder.join("Scripts"), "python")
    } else {
        program(&folder.join("bin"), "python")
    }
}

#[test]
fn variable_then_environments_then_path_and_never_the_current_folder() {
    let temp = TempFolder::new("python");
    let root = temp.path();
    let paths = Paths {
        data: root.join("data"),
        resources: root.join("resources"),
        temp: root.join("temp"),
        exe: root.join("app"),
    };
    let first = if cfg!(windows) { "python" } else { "python3" };
    let second = if cfg!(windows) { "py" } else { "python" };

    // Programs planted where the user happens to be.
    let here = root.join("current");
    program(&here, first);
    program(&here, "mine");
    venv(&here.join(".venv"));
    venv(&here.join("Upscayl-Next/native/.venv"));
    std::env::set_current_dir(&here).unwrap();
    std::env::set_var("LOCALAPPDATA", "");
    let relative = std::env::join_paths([".", ""]).unwrap();
    std::env::set_var("PATH", &relative);
    for explicit in ["", "  ", "mine", "./mine", first] {
        std::env::set_var("UPSCAYL_PYTHON", explicit);
        assert_eq!(find_python(&paths), None, "{explicit:?}");
    }

    // PATH: an entry that does not run (the Store alias) is passed over.
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join(format!("{first}{EXE}")), "").unwrap();
    let on_path = program(&bin, second);
    std::env::set_var("PATH", &bin);
    std::env::remove_var("UPSCAYL_PYTHON");
    assert_eq!(find_python(&paths), Some(on_path));

    // The environments win over PATH, and the earlier ones over the later.
    let local = root.join("local");
    std::env::set_var("LOCALAPPDATA", &local);
    let downloaded = venv(&paths.data.join("native-backend/venv"));
    assert_eq!(find_python(&paths), Some(downloaded));
    if cfg!(windows) {
        let installed = venv(&local.join("Upscayl-Next/native/.venv"));
        assert_eq!(find_python(&paths), Some(installed));
    }
    let bundled = venv(&paths.native_dir().join(".venv"));
    assert_eq!(find_python(&paths), Some(bundled.clone()));

    // The variable wins over all of them; a wrong one is passed over.
    let chosen = program(&root.join("chosen"), "mine");
    std::env::set_var("UPSCAYL_PYTHON", format!(" {} ", chosen.display()));
    assert_eq!(find_python(&paths), Some(chosen));
    std::env::set_var("UPSCAYL_PYTHON", root.join("missing"));
    assert_eq!(find_python(&paths), Some(bundled));

    std::env::set_current_dir(root).unwrap();
}
