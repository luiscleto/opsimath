//! A folder a test makes under the system's temporary one, removed when the test is done,
//! also when it fails.

use std::ops::Deref;
use std::path::{Path, PathBuf};

pub struct Scratch(PathBuf);

impl Scratch {
    /// A new empty folder named for `name` and this process.
    pub fn new(name: &str) -> Scratch {
        let path = std::env::temp_dir().join(format!("opsimath-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Scratch(path)
    }
}

impl Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// A failing test unwinds through this too, so its folder goes either way.
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::Scratch;

    #[test]
    fn a_scratch_folder_goes_when_its_test_is_done_or_fails() {
        let kept = std::panic::catch_unwind(|| {
            let dir = Scratch::new("scratch-failed");
            std::fs::write(dir.join("left.txt"), "x").unwrap();
            let path = dir.to_path_buf();
            assert!(path.exists());
            panic!("the test fails at {}", path.display());
        });
        assert!(kept.is_err());
        let path =
            std::env::temp_dir().join(format!("opsimath-scratch-failed-{}", std::process::id()));
        assert!(!path.exists(), "{} was left", path.display());
    }
}
