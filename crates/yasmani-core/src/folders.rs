//! The folders F1 picks (TOOLS page: YASMANI FOLDER, SHADER CACHE FOLDER).
//!
//! The menu writes them to `%LOCALAPPDATA%\yasmani\folders.txt`, always there: the settings file
//! lives in the Yasmani folder, so it cannot say where that folder is. At a start, [`apply`] puts
//! them into the environment as `YASMANI_HOME` and `YASMANI_CACHE_DIR`, and moves what was in the
//! old folders the first time. A variable set in Windows (`setx YASMANI_HOME ...`, a bench's own)
//! wins over the file, and then nothing is moved.
//!
//! The file's lines (`KEY=value`):
//! - `YASMANI_HOME`, `YASMANI_CACHE_DIR`: the picked folders, empty for the default;
//! - `MOVE_HOME_FROM`, `MOVE_CACHE_FROM`: the folders in use when the pick was saved, until the
//!   next start has moved their files.

use std::path::{Path, PathBuf};

/// The file's name, in `%LOCALAPPDATA%\yasmani`.
pub const FILE: &str = "folders.txt";
/// Set beside `YASMANI_HOME` / `YASMANI_CACHE_DIR` when [`apply`] put it there from the file, so a
/// restart (which inherits the environment) reads the file again instead of taking the
/// variable as set in Windows.
pub const PICKED_HOME: &str = "YASMANI_HOME_PICKED";
pub const PICKED_CACHE: &str = "YASMANI_CACHE_DIR_PICKED";
pub const HOME: &str = "YASMANI_HOME";
pub const CACHE: &str = "YASMANI_CACHE_DIR";
pub const MOVE_HOME_FROM: &str = "MOVE_HOME_FROM";
pub const MOVE_CACHE_FROM: &str = "MOVE_CACHE_FROM";

/// `%LOCALAPPDATA%\yasmani\folders.txt`.
pub fn file() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()).map(|base| PathBuf::from(base).join("yasmani").join(FILE))
}

/// The file's `KEY=value` lines (the last of a key wins).
pub fn parse(text: &str) -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = Vec::new();
    for (k, v) in text.lines().filter_map(|l| l.split_once('=')) {
        let (k, v) = (k.trim().to_owned(), v.trim().to_owned());
        if k.starts_with('#') {
            continue;
        }
        all.retain(|(old, _)| *old != k);
        all.push((k, v));
    }
    all
}

pub fn value<'a>(lines: &'a [(String, String)], key: &str) -> Option<&'a str> {
    lines.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

/// Whether `YASMANI_CACHE_DIR` names a folder someone set for this run (a bench, a test, the
/// Windows variable): then a start keeps an older translator's shaders and preloads only for
/// missing pipelines. A folder picked in F1 is the player's cache like the default one.
pub fn cache_named() -> bool {
    std::env::var_os(CACHE).is_some() && !picked(PICKED_CACHE)
}

fn picked(marker: &str) -> bool {
    std::env::var_os(marker).is_some_and(|v| v == "1")
}

/// Set from the outside: present and not put there by [`apply`].
fn outside(var: &str, marker: &str) -> bool {
    std::env::var_os(var).is_some_and(|v| !v.is_empty()) && !picked(marker)
}

/// At a start, before anything reads the folders: puts F1's picked folders into the environment
/// and, the first start after a pick, moves the old folders' files. Returns lines to show.
///
/// # Safety
/// Sets environment variables: call before any other thread is started.
pub unsafe fn apply() -> Vec<String> {
    let Some(file) = file() else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(&file) else { return Vec::new() };
    let lines = parse(&text);
    let mut said = Vec::new();
    let home_outside = outside(HOME, PICKED_HOME);
    let cache_outside = outside(CACHE, PICKED_CACHE);
    for (var, marker, from_outside) in [(HOME, PICKED_HOME, home_outside), (CACHE, PICKED_CACHE, cache_outside)] {
        if from_outside {
            continue;
        }
        match value(&lines, var).filter(|v| !v.is_empty()) {
            // SAFETY: the caller's: no other thread yet.
            Some(v) => unsafe {
                std::env::set_var(var, v);
                std::env::set_var(marker, "1");
            },
            None => unsafe {
                std::env::remove_var(var);
                std::env::remove_var(marker);
            },
        }
    }
    let home_from = value(&lines, MOVE_HOME_FROM).filter(|v| !v.is_empty()).map(PathBuf::from);
    let cache_from = value(&lines, MOVE_CACHE_FROM).filter(|v| !v.is_empty()).map(PathBuf::from);
    if home_from.is_none() && cache_from.is_none() {
        return said;
    }
    // A folder set in Windows decides this run: its move waits. So does the cache's when it is
    // the one in a Yasmani folder set in Windows (a bench's own home).
    let cache_picked = value(&lines, CACHE).is_some_and(|v| !v.is_empty());
    let home_from = home_from.filter(|_| !home_outside);
    let cache_from = cache_from.filter(|_| !cache_outside && (cache_picked || !home_outside));
    let Some(home) = crate::config::home_override().or_else(|| file.parent().map(Path::to_path_buf)) else { return said };
    let cache = std::env::var_os(CACHE).filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home.join("cache"));
    let (home_tried, cache_tried) = (home_from.is_some(), cache_from.is_some());
    if !home_tried && !cache_tried {
        return said;
    }
    if let Some(from) = home_from.filter(|from| !same(from, &home) && from.is_dir()) {
        said.push(format!("Yasmani folder: copying settings, saves and downloads from {} to {} ...", from.display(), home.display()));
        match copy_home(&from, &home) {
            Ok(()) => said.push(format!("Yasmani folder: done. The old folder {} is kept; delete it once all is well.", from.display())),
            Err(e) => said.push(format!("Yasmani folder: not all was copied ({e}); the old folder {} is kept.", from.display())),
        }
    }
    if let Some(from) = cache_from.filter(|from| !same(from, &cache) && from.is_dir()) {
        said.push(move_cache(&from, &cache));
    }
    // Done (or said why not): the next start moves nothing. A move that waits stays.
    let kept: String = lines
        .iter()
        .filter(|(k, _)| !(home_tried && k == MOVE_HOME_FROM) && !(cache_tried && k == MOVE_CACHE_FROM))
        .map(|(k, v)| format!("{k}={v}\r\n"))
        .collect();
    let _ = std::fs::write(&file, format!("# The folders picked in F1 (TOOLS). Empty: the default.\r\n{kept}"));
    said
}

fn same(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().trim_end_matches(['\\', '/']).to_ascii_lowercase();
    norm(a) == norm(b)
}

/// One folder inside the other: nothing can be moved between them.
fn nested(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| format!("{}\\", p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_ascii_lowercase());
    let (a, b) = (norm(a), norm(b));
    a.starts_with(&b) || b.starts_with(&a)
}

/// What a home move leaves behind: the caches (moved on their own, or made again), the logs.
fn stays(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name == "cache" || name.starts_with("cache-") || name == "logs" || name == FILE
}

/// Copies the old home's files (settings, saves, bindings, NVIDIA's and AMD's downloads) into
/// the new one, never over a file already there.
fn copy_home(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    let mut first_error = None;
    for entry in std::fs::read_dir(from)?.flatten() {
        let name = entry.file_name();
        if stays(&name.to_string_lossy()) {
            continue;
        }
        if let Err(e) = copy_tree(&entry.path(), &to.join(&name)) {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// Copies `from` (a file or a folder) to `to`, keeping any file already at `to`.
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    let kind = std::fs::symlink_metadata(from)?.file_type();
    if kind.is_dir() {
        std::fs::create_dir_all(to)?;
        for entry in std::fs::read_dir(from)?.flatten() {
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else if kind.is_file() {
        if !to.exists() {
            std::fs::copy(from, to)?;
        }
        Ok(())
    } else {
        // (Links are left out: the folder holds none of ours.)
        Ok(())
    }
}

fn is_empty_dir(p: &Path) -> bool {
    std::fs::read_dir(p).map_or(true, |mut d| d.next().is_none())
}

/// Moves the shader cache: renamed on the same drive, else copied, then the old one deleted
/// (it is ours and made again when missing). A new folder that already holds a cache is used
/// as it is and the old one kept.
fn move_cache(from: &Path, to: &Path) -> String {
    if nested(from, to) {
        return format!("Shader cache: {} and {} are one inside the other; not moved.", from.display(), to.display());
    }
    if to.exists() && !is_empty_dir(to) {
        return format!("Shader cache: {} already holds files and is used as it is; the old cache {} is kept.", to.display(), from.display());
    }
    if let Some(parent) = to.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::remove_dir(to);
    // F1's SAVE AND RESTART NOW starts us while the last run may still be saving its pipeline
    // library: a folder with an open file cannot be renamed, so wait for it a little.
    let same_drive = |a: &Path, b: &Path| a.components().next() == b.components().next();
    for _ in 0..if same_drive(from, to) { 20 } else { 1 } {
        if std::fs::rename(from, to).is_ok() {
            return format!("Shader cache: moved from {} to {}.", from.display(), to.display());
        }
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    println!("Shader cache: copying {} to {} (other drive, this can take a few minutes) ...", from.display(), to.display());
    match copy_tree(from, to) {
        Ok(()) => match std::fs::remove_dir_all(from) {
            Ok(()) => format!("Shader cache: moved to {}.", to.display()),
            Err(e) => format!("Shader cache: copied to {}; the old one at {} could not all be deleted ({e}).", to.display(), from.display()),
        },
        Err(e) => format!("Shader cache: copying to {} failed ({e}); shaders the new folder lacks are made again. The old cache {} is kept.", to.display(), from.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_line_of_a_key_wins_and_comments_are_skipped() {
        let lines = parse("# x\r\nYASMANI_HOME=C:\\a\r\nYASMANI_HOME=D:\\yasmani\r\nYASMANI_CACHE_DIR=\r\n");
        assert_eq!(value(&lines, HOME), Some("D:\\yasmani"));
        assert_eq!(value(&lines, CACHE), Some(""));
        assert_eq!(lines.len(), 2);
    }

    #[test]
    fn folders_compare_without_case_or_a_last_slash() {
        assert!(same(Path::new(r"D:\Yasmani\"), Path::new(r"d:\yasmani")));
        assert!(nested(Path::new(r"D:\yasmani"), Path::new(r"D:\yasmani\cache")));
        assert!(!nested(Path::new(r"D:\yasmani"), Path::new(r"D:\yasmani-cache")));
    }

    #[test]
    fn a_cache_moves_and_a_home_copies_without_writing_over() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("old"), tmp.path().join("new"));
        std::fs::create_dir_all(old.join("data/saves")).unwrap();
        std::fs::create_dir_all(old.join("cache/shaders")).unwrap();
        std::fs::create_dir_all(old.join("logs")).unwrap();
        std::fs::write(old.join("yasmani-settings.txt"), "old").unwrap();
        std::fs::write(old.join("data/saves/1.sav"), "save").unwrap();
        std::fs::write(old.join("cache/shaders/a.bin"), "shader").unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("yasmani-settings.txt"), "new").unwrap();
        copy_home(&old, &new).unwrap();
        assert_eq!(std::fs::read_to_string(new.join("yasmani-settings.txt")).unwrap(), "new");
        assert_eq!(std::fs::read_to_string(new.join("data/saves/1.sav")).unwrap(), "save");
        assert!(!new.join("cache").exists() && !new.join("logs").exists());
        assert!(old.join("data/saves/1.sav").is_file(), "a home is copied, not moved");
        let said = move_cache(&old.join("cache"), &new.join("cache"));
        assert!(said.contains("moved"), "{said}");
        assert_eq!(std::fs::read_to_string(new.join("cache/shaders/a.bin")).unwrap(), "shader");
        assert!(!old.join("cache").exists());
        // A new folder that already holds a cache is used as it is.
        std::fs::create_dir_all(old.join("cache2")).unwrap();
        std::fs::write(old.join("cache2/b.bin"), "b").unwrap();
        let said = move_cache(&old.join("cache2"), &new.join("cache"));
        assert!(said.contains("already holds"), "{said}");
        assert!(old.join("cache2/b.bin").is_file());
    }
}
