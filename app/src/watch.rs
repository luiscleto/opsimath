//! What the app watches in a vault, and which writes there change what the window shows
//! or the lab drawer. Setting up the watches reads the vault's folders; no GPUI here.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use notify::event::{CreateKind, RemoveKind};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};

/// Watches the top of the vault and each folder in it, with the events sent to the
/// receiver.
pub fn vault(
    vault: &Path,
) -> notify::Result<(RecommendedWatcher, Receiver<notify::Result<notify::Event>>)> {
    let (sender, receiver) = channel();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = sender.send(event);
    })?;
    // Each folder alone, not recursively: a subject's labs hold build trees that would
    // take thousands of watches and change on every check.
    watcher.watch(vault, RecursiveMode::NonRecursive)?;
    for entry in std::fs::read_dir(vault)?.flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if entry.path().is_dir() && (!hidden || entry.file_name() == ".opsimath") {
            watcher.watch(&entry.path(), RecursiveMode::NonRecursive)?;
        }
    }
    Ok((watcher, receiver))
}

/// The folders made at the top of the vault that need watching: a subject's, and the
/// record folder opsi makes when a new vault's first session starts.
pub fn new_folders(vault: &Path, events: &[notify::Event]) -> Vec<PathBuf> {
    events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Create(CreateKind::Folder)))
        .flat_map(|event| event.paths.iter())
        .filter(|path| path.parent() == Some(vault))
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy())
                .is_some_and(|name| !name.starts_with('.') || name == ".opsimath")
        })
        .cloned()
        .collect()
}

/// A write that changes what the window shows. opsi writes its own bookkeeping under
/// .opsimath on every read; only the message log, the sessions, the runs and the day
/// there say something changed. In a subject's folder, its graph, log and notes do.
pub fn relevant(vault: &Path, event: &notify::Event) -> bool {
    let folder = makes_or_removes_folder(event);
    writes(event)
        && event.paths.iter().any(|path| {
            let Some(parts) = parts_inside(vault, path) else {
                return false;
            };
            match parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                [".opsimath", file] => {
                    ["messages.jsonl", "sessions.json", "runs.json", "day.json"].contains(&file)
                }
                ["opsimath.toml"] => true,
                [name] => folder && (!name.starts_with('.') || name == ".opsimath"),
                [topic, file] => {
                    !topic.starts_with('.')
                        && ["log.jsonl", "graph.toml", "resume.md", "resources.md"].contains(&file)
                }
                _ => false,
            }
        })
}

/// The folders on the way to the lab of `key` and to the check opsi keeps of it,
/// outermost first: the parts of the vault that say the drawer changed.
pub fn lab_folders(vault: &Path, key: &str) -> Vec<PathBuf> {
    let Some((topic, node)) = key.split_once('/') else {
        return Vec::new();
    };
    let checks = vault.join(".opsimath").join("checks");
    let labs = vault.join(topic).join("labs");
    vec![
        checks.clone(),
        checks.join(topic),
        labs.clone(),
        labs.join(node),
    ]
}

/// What a write means for the lab drawer, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LabChange {
    None,
    /// The task, the worked example or the kept check: read the lab again.
    Files,
    /// A folder on the way to them was made or removed: watch again, then read.
    Folders,
}

/// What a write means for the lab drawer of `key`. The learner's files, the build folders
/// in the lab, and a folder's times changing say nothing.
pub fn touches_lab(vault: &Path, key: &str, event: &notify::Event) -> LabChange {
    let Some((topic, node)) = key.split_once('/') else {
        return LabChange::None;
    };
    let kept = format!("{node}.json");
    let folder = makes_or_removes_folder(event);
    if !writes(event) {
        return LabChange::None;
    }
    let change = |path: &PathBuf| {
        let Some(parts) = parts_inside(vault, path) else {
            return LabChange::None;
        };
        let on_the_way = match parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [".opsimath", "checks"] => true,
            [".opsimath", "checks", t] => t == topic,
            [t, "labs"] => t == topic,
            [t, "labs", n] => t == topic && n == node,
            [".opsimath", "checks", t, file] => {
                return match t == topic && file == kept {
                    true => LabChange::Files,
                    false => LabChange::None,
                };
            }
            [t, "labs", n, file] => {
                let shown = t == topic && n == node && ["README.md", "example.md"].contains(&file);
                return match shown {
                    true => LabChange::Files,
                    false => LabChange::None,
                };
            }
            _ => false,
        };
        match on_the_way && folder {
            true => LabChange::Folders,
            false => LabChange::None,
        }
    };
    event
        .paths
        .iter()
        .map(change)
        .max()
        .unwrap_or(LabChange::None)
}

/// The event makes, changes or removes something, rather than only reading it.
fn writes(event: &notify::Event) -> bool {
    matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    )
}

fn makes_or_removes_folder(event: &notify::Event) -> bool {
    matches!(
        event.kind,
        EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder)
    )
}

/// The names on the way from the vault to `path`; none for a path outside it.
fn parts_inside(vault: &Path, path: &Path) -> Option<Vec<String>> {
    let inside = path.strip_prefix(vault).ok()?;
    let parts = inside.components();
    Some(
        parts
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::{LabChange, lab_folders, new_folders, relevant, touches_lab};
    use notify::EventKind;
    use notify::event::{AccessKind, CreateKind, MetadataKind, ModifyKind, RemoveKind, RenameMode};
    use std::path::Path;

    fn event(kind: EventKind, path: &str) -> notify::Event {
        notify::Event::new(kind).add_path(Path::new("/v").join(path))
    }

    #[test]
    fn only_writes_that_change_what_the_window_shows_refresh_it() {
        let vault = Path::new("/v");
        let write = EventKind::Modify(ModifyKind::Any);
        assert!(relevant(vault, &event(write, ".opsimath/messages.jsonl")));
        assert!(relevant(vault, &event(write, ".opsimath/sessions.json")));
        assert!(relevant(
            vault,
            &event(EventKind::Create(CreateKind::File), "rust/log.jsonl")
        ));
        assert!(!relevant(vault, &event(write, ".opsimath/state.json")));
        assert!(relevant(vault, &event(write, ".opsimath/day.json")));
        assert!(relevant(vault, &event(write, ".opsimath/runs.json")));
        assert!(relevant(vault, &event(write, "opsimath.toml")));
        for file in ["graph.toml", "resume.md", "resources.md"] {
            assert!(
                relevant(vault, &event(write, &format!("rust/{file}"))),
                "{file}"
            );
        }
        assert!(relevant(
            vault,
            &event(EventKind::Create(CreateKind::Folder), "go")
        ));
        assert!(!relevant(
            vault,
            &event(write, "rust/labs/r9.2/target/debug/app")
        ));
        assert!(!relevant(vault, &event(write, "rust/labs/r9.2/src/lib.rs")));
        assert!(!relevant(vault, &event(write, "rust/sessions/t1.md")));
        assert!(!relevant(vault, &event(write, ".git/index")));
        assert!(!relevant(
            vault,
            &event(EventKind::Access(AccessKind::Any), "rust/log.jsonl")
        ));
    }
    #[test]
    fn the_drawer_follows_its_labs_task_and_kept_check_but_not_the_build() {
        let vault = Path::new("/v");
        let write = EventKind::Modify(ModifyKind::Any);
        let made = EventKind::Create(CreateKind::Folder);
        let gone = EventKind::Remove(RemoveKind::Folder);
        let touches = |kind, path: &str| touches_lab(vault, "go/g3.1", &event(kind, path));
        assert_eq!(touches(write, "go/labs/g3.1/README.md"), LabChange::Files);
        assert_eq!(touches(write, "go/labs/g3.1/example.md"), LabChange::Files);
        assert_eq!(
            touches(
                EventKind::Create(CreateKind::File),
                ".opsimath/checks/go/g3.1.json"
            ),
            LabChange::Files
        );
        assert_eq!(
            touches(
                EventKind::Modify(ModifyKind::Name(RenameMode::To)),
                ".opsimath/checks/go/g3.1.json"
            ),
            LabChange::Files,
            "opsi writes the kept check beside it and moves it into place"
        );
        for folder in [
            ".opsimath/checks",
            ".opsimath/checks/go",
            "go/labs",
            "go/labs/g3.1",
        ] {
            assert_eq!(touches(made, folder), LabChange::Folders, "{folder}");
            assert_eq!(touches(gone, folder), LabChange::Folders, "{folder}");
            assert_eq!(
                touches(
                    EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
                    folder
                ),
                LabChange::None,
                "a folder's times change with every build: {folder}"
            );
            assert_eq!(touches(write, folder), LabChange::None, "{folder}");
        }
        assert_eq!(touches(write, "go/labs/g3.1/config.go"), LabChange::None);
        assert_eq!(
            touches(write, "go/labs/g3.1/target/debug/app"),
            LabChange::None
        );
        assert_eq!(touches(write, "go/labs/g3.2/README.md"), LabChange::None);
        assert_eq!(touches(made, "go/labs/g3.2"), LabChange::None);
        assert_eq!(
            touches(write, ".opsimath/checks/go/g3.2.json"),
            LabChange::None
        );
        assert_eq!(touches(write, "rust/labs/g3.1/README.md"), LabChange::None);
        assert_eq!(
            touches(EventKind::Access(AccessKind::Any), "go/labs/g3.1/README.md"),
            LabChange::None
        );
        assert_eq!(
            touches_lab(vault, "nothing", &event(write, "go/labs/g3.1/README.md")),
            LabChange::None
        );
        assert!(LabChange::Folders > LabChange::Files && LabChange::Files > LabChange::None);
        assert_eq!(
            lab_folders(vault, "go/g3.1"),
            [
                Path::new("/v/.opsimath/checks"),
                Path::new("/v/.opsimath/checks/go"),
                Path::new("/v/go/labs"),
                Path::new("/v/go/labs/g3.1"),
            ],
            "outermost first"
        );
    }

    #[test]
    fn a_new_vaults_record_folder_is_watched_once_opsi_makes_it() {
        let vault = Path::new("/v");
        let made = |path: &str| event(EventKind::Create(CreateKind::Folder), path);
        assert!(relevant(vault, &made(".opsimath")));
        assert!(!relevant(vault, &made(".git")));
        let events = [made(".opsimath"), made(".git"), made("go"), made("go/labs")];
        assert_eq!(
            new_folders(vault, &events),
            [Path::new("/v/.opsimath"), Path::new("/v/go")]
        );
    }
}
