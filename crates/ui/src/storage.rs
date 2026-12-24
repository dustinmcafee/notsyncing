//! Where the profile and recordings live on disk.

use std::fs;
use std::path::{Path, PathBuf};

const PROFILE_FILE: &str = "profile.json";
const REPLAY_FILE: &str = "last.replay";

/// The per-user data directory for this platform, without any dependency:
/// `%APPDATA%` on Windows, `~/Library/Application Support` on macOS, and
/// `$XDG_DATA_HOME` or `~/.local/share` elsewhere.
pub fn default_dir() -> Option<PathBuf> {
    let var = |name: &str| {
        std::env::var_os(name)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library").join("Application Support"))
    } else {
        var("XDG_DATA_HOME").or_else(|| var("HOME").map(|h| h.join(".local").join("share")))
    };
    base.map(|b| b.join("notsyncing"))
}

/// Reads and writes the profile and the last recording. With no directory
/// it does nothing, which is how `--no-save` works.
pub struct Storage {
    dir: Option<PathBuf>,
    problem: Option<String>,
}

impl Storage {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Storage { dir, problem: None }
    }

    /// The first thing that went wrong while saving, if anything did.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    pub fn load_profile(&self) -> Option<String> {
        fs::read_to_string(self.dir.as_ref()?.join(PROFILE_FILE)).ok()
    }

    pub fn save_profile(&mut self, json: &str) {
        self.write(PROFILE_FILE, json);
    }

    pub fn save_replay(&mut self, json: &str) {
        self.write(REPLAY_FILE, json);
    }

    fn write(&mut self, name: &str, contents: &str) {
        let Some(dir) = self.dir.clone() else { return };
        if let Err(e) = write_atomically(&dir, name, contents) {
            // Report the first failure only; the rest would be the same.
            self.problem
                .get_or_insert(format!("could not save {name} in {}: {e}", dir.display()));
        }
    }
}

/// Writes to a temporary file and renames it into place, so that a crash
/// part-way through never leaves a truncated profile.
fn write_atomically(dir: &Path, name: &str, contents: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{name}.tmp"));
    fs::write(&tmp, contents)?;
    fs::rename(&tmp, dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("notsyncing-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn profile_round_trips_through_a_new_directory() {
        let dir = scratch("roundtrip").join("nested").join("deeper");
        let mut storage = Storage::new(Some(dir.clone()));
        assert_eq!(storage.load_profile(), None);
        storage.save_profile("{\"runs\":3}");
        storage.save_replay("{}");
        assert_eq!(storage.problem(), None);
        assert_eq!(storage.load_profile().as_deref(), Some("{\"runs\":3}"));
        assert!(dir.join(REPLAY_FILE).exists());
        // No temporary files are left behind.
        let leftovers: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(leftovers.len(), 2, "{leftovers:?}");
        // Saving again replaces rather than appends.
        storage.save_profile("{}");
        assert_eq!(storage.load_profile().as_deref(), Some("{}"));
        let _ = fs::remove_dir_all(scratch("roundtrip"));
    }

    #[test]
    fn without_a_directory_nothing_is_touched() {
        let mut storage = Storage::new(None);
        storage.save_profile("{}");
        storage.save_replay("{}");
        assert_eq!(storage.load_profile(), None);
        assert_eq!(storage.problem(), None);
    }

    #[test]
    fn a_failed_save_is_reported_once_and_does_not_panic() {
        // A file where the directory should be.
        let blocker = scratch("blocked");
        fs::write(&blocker, "in the way").unwrap();
        let mut storage = Storage::new(Some(blocker.clone()));
        storage.save_profile("{}");
        let first = storage
            .problem()
            .map(str::to_string)
            .expect("a problem is recorded");
        assert!(first.contains("profile.json"), "{first}");
        storage.save_replay("{}");
        assert_eq!(storage.problem(), Some(first.as_str()));
        let _ = fs::remove_file(blocker);
    }

    #[test]
    fn the_default_directory_ends_with_the_app_name() {
        if let Some(dir) = default_dir() {
            assert_eq!(dir.file_name().and_then(|n| n.to_str()), Some("notsyncing"));
        }
    }
}
