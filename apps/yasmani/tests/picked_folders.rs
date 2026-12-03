//! F1's YASMANI FOLDER and SHADER CACHE FOLDER (`yasmani_core::folders`): the next start uses the
//! picked folders and moves the old ones' files once; a folder set in Windows wins and moves
//! nothing.

use std::{fs, path::Path, process::Command};

fn yasmani(tmp: &Path, local: &Path) -> Command {
    let input = tmp.join("empty");
    fs::create_dir_all(&input).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_yasmani"));
    c.current_dir(tmp)
        .args(["translate", "--warm", "all"])
        .arg(input)
        .env("LOCALAPPDATA", local)
        .env_remove("YASMANI_HOME")
        .env_remove("YASMANI_HOME_PICKED")
        .env_remove("YASMANI_CACHE_DIR_PICKED")
        .env_remove("YASMANI_CONFIG")
        .env_remove("YASMANI_CACHE_DIR")
        .env_remove("YASMANI_LOG_FILE");
    c
}

fn old_home(local: &Path) -> std::path::PathBuf {
    let old = local.join("yasmani");
    fs::create_dir_all(old.join("data/saves")).unwrap();
    fs::create_dir_all(old.join("cache/shaders")).unwrap();
    fs::write(old.join("yasmani-settings.txt"), "YASMANI_MENU_DLSS=quality\r\n").unwrap();
    fs::write(old.join("data/saves/slot1"), "save").unwrap();
    fs::write(old.join("cache/shaders/made.bin"), "shader").unwrap();
    old
}

#[test]
fn a_picked_home_gets_the_files_and_the_cache_once() {
    let tmp = tempfile::tempdir().unwrap();
    let local = tmp.path().join("AppData");
    let old = old_home(&local);
    let new = tmp.path().join("D").join("yasmani");
    fs::write(
        old.join("folders.txt"),
        format!(
            "YASMANI_HOME={}\r\nYASMANI_CACHE_DIR=\r\nMOVE_HOME_FROM={}\r\nMOVE_CACHE_FROM={}\r\n",
            new.display(),
            old.display(),
            old.join("cache").display()
        ),
    )
    .unwrap();

    let output = yasmani(tmp.path(), &local).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fs::read_to_string(new.join("data/saves/slot1")).unwrap(), "save");
    assert!(new.join("yasmani-settings.txt").is_file());
    assert_eq!(fs::read_to_string(new.join("cache/shaders/made.bin")).unwrap(), "shader");
    assert!(!old.join("cache").exists(), "the cache is moved");
    assert!(old.join("data/saves/slot1").is_file(), "the saves are copied, the old ones kept");
    let file = fs::read_to_string(old.join("folders.txt")).unwrap();
    assert!(!file.contains("MOVE_"), "{file}");
    assert!(file.contains(&format!("YASMANI_HOME={}", new.display())), "{file}");

    // The next start uses the folder and moves nothing again.
    let output = yasmani(tmp.path(), &local).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!String::from_utf8_lossy(&output.stdout).contains("Shader cache:"));
}

#[test]
fn a_folder_set_in_windows_wins_and_nothing_moves() {
    let tmp = tempfile::tempdir().unwrap();
    let local = tmp.path().join("AppData");
    let old = old_home(&local);
    let picked = tmp.path().join("picked-cache");
    let windows = tmp.path().join("windows-home");
    fs::write(
        old.join("folders.txt"),
        format!("YASMANI_CACHE_DIR={}\r\nMOVE_CACHE_FROM={}\r\n", picked.display(), old.join("cache").display()),
    )
    .unwrap();

    let output = yasmani(tmp.path(), &local).env("YASMANI_HOME", &windows).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    // The picked cache is moved to: it is no folder of Windows'.
    assert_eq!(fs::read_to_string(picked.join("shaders/made.bin")).unwrap(), "shader");
    assert!(!windows.join("data").exists(), "nothing is copied into a home set in Windows");
}

#[test]
fn a_cache_in_a_home_set_in_windows_waits() {
    let tmp = tempfile::tempdir().unwrap();
    let local = tmp.path().join("AppData");
    let old = old_home(&local);
    let windows = tmp.path().join("windows-home");
    let new = tmp.path().join("D").join("yasmani");
    fs::write(
        old.join("folders.txt"),
        format!(
            "YASMANI_HOME={}\r\nMOVE_HOME_FROM={}\r\nMOVE_CACHE_FROM={}\r\n",
            new.display(),
            old.display(),
            old.join("cache").display()
        ),
    )
    .unwrap();

    let output = yasmani(tmp.path(), &local).env("YASMANI_HOME", &windows).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(old.join("cache/shaders/made.bin").is_file());
    assert!(!new.exists() && !windows.join("cache/shaders/made.bin").exists());
    let file = fs::read_to_string(old.join("folders.txt")).unwrap();
    assert!(file.contains("MOVE_HOME_FROM") && file.contains("MOVE_CACHE_FROM"), "the moves wait: {file}");
}
