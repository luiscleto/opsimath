//! Opens a terminal on a session, through the system's terminal emulator, for a session
//! waiting on a prompt in its own terminal that its host cannot bring forward.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context as _, Result, bail};

/// The program that runs a command in the learner's chosen terminal emulator.
const TERMINAL_EXEC: &str = "xdg-terminal-exec";

/// Where `program` is on `path`, a list of folders as `PATH` holds it: the first file of
/// that name that may run, as a shell finds it.
fn find(program: &str, path: Option<&OsStr>) -> Option<PathBuf> {
    std::env::split_paths(path?)
        .map(|folder| folder.join(program))
        .find(|candidate| runs(candidate))
}

#[cfg(unix)]
fn runs(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn runs(path: &Path) -> bool {
    path.is_file()
}

/// Where `program` is on this process's `PATH`.
pub fn on_path(program: &str) -> Option<PathBuf> {
    find(program, std::env::var_os("PATH").as_deref())
}

/// A terminal can be opened here.
pub fn can_open() -> bool {
    on_path(TERMINAL_EXEC).is_some()
}

/// Opens a terminal running `argv`, and leaves it to the learner.
pub fn open(argv: &[String]) -> Result<()> {
    let Some(program) = on_path(TERMINAL_EXEC) else {
        bail!("{TERMINAL_EXEC} is not installed");
    };
    open_with(&program, argv)
}

/// The terminal program takes `argv` after `--`, so a word of it is never its option.
fn open_with(program: &Path, argv: &[String]) -> Result<()> {
    let mut words = vec!["--".to_string()];
    words.extend(argv.iter().cloned());
    start(program, &words)
}

/// Starts `program` with `argv` and leaves it to run; a thread waits for it, so it is
/// reaped whenever it ends.
pub fn start(program: &Path, argv: &[String]) -> Result<()> {
    let mut child = Command::new(program)
        .args(argv)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("running {}", program.display()))?;
    // The terminal may stay open for long after; waiting for it elsewhere reaps it.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::{find, open_with};
    use crate::opsi::tests::turn;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::time::{Duration, Instant};

    /// A stand-in program at `path` that keeps its arguments in `args`, one to a line,
    /// written whole once it has them all.
    pub fn recorder(path: &Path, args: &Path) {
        std::fs::write(
            path,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{0}.tmp' && mv '{0}.tmp' '{0}'\n",
                args.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// What the stand-in was given, once it has written it.
    pub fn recorded(args: &Path) -> String {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !args.exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        std::fs::read_to_string(args).unwrap()
    }

    #[test]
    fn the_terminal_program_is_found_on_the_path_or_not_at_all() {
        let _turn = turn();
        let root = std::env::temp_dir().join(format!("opsimath-terminal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (empty, plain, bin) = (root.join("empty"), root.join("plain"), root.join("bin"));
        std::fs::create_dir_all(empty.join("xdg-terminal-exec")).unwrap();
        std::fs::create_dir_all(&plain).unwrap();
        std::fs::write(plain.join("xdg-terminal-exec"), "not a program").unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let path = std::env::join_paths([&empty, &plain, &bin]).unwrap();
        assert_eq!(
            find("xdg-terminal-exec", Some(&path)),
            None,
            "neither a folder nor a file that may not run"
        );
        let program = bin.join("xdg-terminal-exec");
        recorder(&program, &root.join("args"));
        assert_eq!(
            find("xdg-terminal-exec", Some(&path)),
            Some(program.clone())
        );
        assert_eq!(find("xdg-terminal-exec", None), None);

        let argv = [
            "--dir=/".to_string(),
            "attach".to_string(),
            "my studies".to_string(),
        ];
        open_with(&program, &argv).unwrap();
        assert_eq!(
            recorded(&root.join("args")),
            "--\n--dir=/\nattach\nmy studies\n",
            "each word stays one, and none of opsi's is read as the terminal's option"
        );
        std::fs::write(&program, "#!/nonexistent/sh\n").unwrap();
        assert!(
            open_with(&program, &argv).is_err(),
            "a terminal program that cannot start"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
