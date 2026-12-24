//! Where the profile and recordings live on disk.

use std::fs;
use std::io::{ErrorKind, Write};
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

/// The largest recording that will be opened. A real one is a few
/// kilobytes; this only stops a file from somewhere else exhausting memory.
pub const MAX_RECORDING_BYTES: u64 = 4 * 1024 * 1024;

/// Reads a recording from a path given on the command line.
pub fn read_recording(path: &Path) -> Result<String, String> {
    let name = path.display();
    let size = fs::metadata(path)
        .map_err(|e| format!("{name}: {e}"))?
        .len();
    if size > MAX_RECORDING_BYTES {
        return Err(format!(
            "{name}: too large to be a recording ({size} bytes)"
        ));
    }
    fs::read_to_string(path).map_err(|e| format!("{name}: {e}"))
}

/// Reads and writes the profile and the last recording. With no directory
/// it does nothing, which is how `--no-save` works.
pub struct Storage {
    dir: Option<PathBuf>,
    problem: Option<String>,
    /// Set when a profile is on disk that could be neither read nor moved
    /// aside: nothing may be written over it.
    keep_profile: bool,
}

impl Storage {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Storage {
            dir,
            problem: None,
            keep_profile: false,
        }
    }

    /// The first thing that went wrong while saving, if anything did.
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }

    /// The saved profile, if there is one. A file that is there but cannot
    /// be read, or is not a profile, is moved aside and never thrown away:
    /// the next save would otherwise overwrite it. If it cannot even be
    /// moved, the profile is not saved at all this session.
    pub fn load_profile(&mut self) -> Option<String> {
        let dir = self.dir.clone()?;
        let path = dir.join(PROFILE_FILE);
        let why = match fs::read(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return None,
            Err(e) => format!("could not be read ({e})"),
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(json) if crate::profile::Profile::parses(&json) => return Some(json),
                _ => "is not a profile".to_string(),
            },
        };
        // A name of its own, so an earlier damaged file is not lost to this
        // one.
        let kept = (0..100)
            .map(|n| match n {
                0 => dir.join(format!("{PROFILE_FILE}.bad")),
                n => dir.join(format!("{PROFILE_FILE}.bad.{n}")),
            })
            .find(|p| !p.exists())
            .filter(|kept| fs::rename(&path, kept).is_ok());
        let then = match &kept {
            Some(kept) => format!(
                "it was kept as {}, and a fresh profile started",
                kept.display()
            ),
            None => {
                self.keep_profile = true;
                "it could not be moved aside, so progress will not be saved this time".to_string()
            }
        };
        self.problem
            .get_or_insert(format!("{} {why}: {then}", path.display()));
        None
    }

    pub fn save_profile(&mut self, json: &str) {
        if self.keep_profile {
            return;
        }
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

/// Writes to a temporary file, flushes it to disk and renames it into
/// place, so that a crash part-way through never leaves a truncated
/// profile, and a power cut should not either. The temporary file is this process's own and is
/// created fresh, so two programs saving at once cannot write into each
/// other's, and a link left at that name is never followed.
fn write_atomically(dir: &Path, name: &str, contents: &str) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
    let _ = fs::remove_file(&tmp);
    let written = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        fs::rename(&tmp, dir.join(name))?;
        // The rename itself is only durable once the directory is. Not
        // every system lets a directory be opened for this, so it is best
        // effort.
        if let Ok(d) = fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    })();
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written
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

    #[test]
    fn a_damaged_profile_is_kept_aside_and_not_overwritten() {
        let dir = scratch("damaged");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(PROFILE_FILE), "{ this is not json").unwrap();
        let mut storage = Storage::new(Some(dir.clone()));
        assert_eq!(storage.load_profile(), None);
        let problem = storage.problem().unwrap();
        assert!(problem.contains("is not a profile"), "{problem}");
        assert!(problem.contains("profile.json.bad"), "{problem}");
        assert!(!dir.join(PROFILE_FILE).exists());
        assert_eq!(
            fs::read_to_string(dir.join("profile.json.bad")).unwrap(),
            "{ this is not json"
        );
        // Saving a new one leaves the old one where it was put.
        storage.save_profile("{\"runs\":1}");
        assert_eq!(storage.load_profile().as_deref(), Some("{\"runs\":1}"));
        assert!(dir.join("profile.json.bad").exists());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_profile_that_is_not_text_is_kept_too_and_earlier_ones_are_not_lost() {
        let dir = scratch("binary");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("profile.json.bad"), "an earlier one").unwrap();
        fs::write(dir.join(PROFILE_FILE), [0xff, 0xfe, 0x00, 0x7b]).unwrap();
        let mut storage = Storage::new(Some(dir.clone()));
        assert_eq!(storage.load_profile(), None);
        assert!(storage.problem().unwrap().contains("is not a profile"));
        assert_eq!(
            fs::read(dir.join("profile.json.bad.1")).unwrap(),
            [0xff, 0xfe, 0x00, 0x7b]
        );
        assert_eq!(
            fs::read_to_string(dir.join("profile.json.bad")).unwrap(),
            "an earlier one"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_profile_that_cannot_be_moved_aside_is_never_written_over() {
        // A directory where the profile should be can be neither read as a
        // file nor, with every spare name taken, moved.
        let dir = scratch("stuck");
        fs::create_dir_all(dir.join(PROFILE_FILE)).unwrap();
        for n in 0..100 {
            let name = match n {
                0 => "profile.json.bad".to_string(),
                n => format!("profile.json.bad.{n}"),
            };
            fs::write(dir.join(name), "taken").unwrap();
        }
        let mut storage = Storage::new(Some(dir.clone()));
        assert_eq!(storage.load_profile(), None);
        assert!(storage.problem().unwrap().contains("will not be saved"));
        storage.save_profile("{\"runs\":9}");
        assert!(
            dir.join(PROFILE_FILE).is_dir(),
            "what was there is untouched"
        );
        // The last recording is a different file and is still written.
        storage.save_replay("{}");
        assert_eq!(fs::read_to_string(dir.join(REPLAY_FILE)).unwrap(), "{}");
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_missing_profile_is_simply_a_first_run() {
        let dir = scratch("first");
        let mut storage = Storage::new(Some(dir.clone()));
        assert_eq!(storage.load_profile(), None);
        assert_eq!(storage.problem(), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_oversized_recording_is_refused_before_it_is_read() {
        let dir = scratch("big");
        fs::create_dir_all(&dir).unwrap();
        let small = dir.join("small.replay");
        fs::write(&small, "{}").unwrap();
        assert_eq!(read_recording(&small).as_deref(), Ok("{}"));
        let big = dir.join("big.replay");
        let file = fs::File::create(&big).unwrap();
        file.set_len(MAX_RECORDING_BYTES + 1).unwrap();
        assert!(read_recording(&big).unwrap_err().contains("too large"));
        assert!(read_recording(&dir.join("none.replay")).is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_leaves_no_temporary_file_behind() {
        let dir = scratch("tidy");
        let mut storage = Storage::new(Some(dir.clone()));
        storage.save_profile("{}");
        storage.save_profile("{\"runs\":2}");
        assert_eq!(storage.problem(), None);
        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec![PROFILE_FILE.to_string()], "{names:?}");
        let _ = fs::remove_dir_all(&dir);
    }
}
