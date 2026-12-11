//! Finding a vault, loading its topics, and creating vaults and topics from templates.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};

use crate::clock::Time;
use crate::config::Config;
use crate::evidence::{self, Record};
use crate::graph::{Graph, Hold};
use crate::plan::{Day, RecapRequest};

pub const CONFIG_FILE: &str = "opsimath.toml";

const VAULT_TEMPLATES: [(&str, &str); 4] = [
    (
        CONFIG_FILE,
        include_str!("../templates/vault/opsimath.toml"),
    ),
    ("AGENTS.md", include_str!("../templates/vault/AGENTS.md")),
    ("CLAUDE.md", "@AGENTS.md\n"),
    (".gitignore", ".opsimath/\n"),
];

const TOPIC_TEMPLATES: [(&str, &str); 6] = [
    ("brief.md", include_str!("../templates/topic/brief.md")),
    ("graph.toml", include_str!("../templates/topic/graph.toml")),
    (
        "resources.md",
        include_str!("../templates/topic/resources.md"),
    ),
    (
        "misconceptions.md",
        include_str!("../templates/topic/misconceptions.md"),
    ),
    ("resume.md", RESUME_TEMPLATE),
    ("log.jsonl", ""),
];

/// The `resume.md` a new topic starts with, before any agent has left a note.
pub const RESUME_TEMPLATE: &str = include_str!("../templates/topic/resume.md");

const TOPIC_DIRS: [&str; 2] = ["labs", "sessions"];

/// The vault `--vault` names, set once when the command line is read.
static CHOSEN: OnceLock<PathBuf> = OnceLock::new();

/// Makes `Vault::find` use `root`, ahead of `OPSI_VAULT` and the working directory.
pub fn choose(root: PathBuf) {
    let _ = CHOSEN.set(root);
}

/// The vault `--vault` named, if it named one.
pub fn chosen() -> Option<&'static Path> {
    CHOSEN.get().map(PathBuf::as_path)
}

pub struct Vault {
    pub root: PathBuf,
    pub config: Config,
}

#[derive(Clone)]
pub struct Topic {
    pub name: String,
    pub dir: PathBuf,
    pub graph: Graph,
    /// The records that count: the log without struck sessions and their strikes.
    pub records: Vec<Record>,
    /// Every line of `log.jsonl`, struck or not.
    pub log: Vec<Record>,
}

impl Topic {
    /// The hold that lasts at `now`. A hold ends at the start of its `until` day.
    pub fn hold(&self, now: Time) -> Option<&Hold> {
        let hold = self.graph.hold.as_ref()?;
        match hold.until {
            Some(until) if now.date_naive() >= until => None,
            _ => Some(hold),
        }
    }

    /// What to call the topic: the title in its graph, else its name.
    pub fn title(&self) -> &str {
        match self.graph.title.as_deref().map(str::trim) {
            Some(title) if !title.is_empty() => title,
            _ => &self.name,
        }
    }
}

/// What `init` and `topic new` did with each file.
pub struct Scaffold {
    pub created: Vec<PathBuf>,
    pub kept: Vec<PathBuf>,
}

impl Vault {
    /// The vault `--vault` names, else `OPSI_VAULT`, else the nearest directory upward
    /// holding `opsimath.toml`.
    pub fn find() -> Result<Vault> {
        match Vault::root()? {
            Some(root) => Vault::open(&root),
            None => bail!(
                "no {CONFIG_FILE} in {} or above; run `opsi init`, pass --vault or set OPSI_VAULT",
                std::env::current_dir()
                    .context("reading the current directory")?
                    .display()
            ),
        }
    }

    /// Like `find`, but None where there is no vault yet, so a caller can offer to make one.
    pub fn find_if_any() -> Result<Option<Vault>> {
        match Vault::root()? {
            Some(root) if root.join(CONFIG_FILE).is_file() => Ok(Some(Vault::open(&root)?)),
            _ => Ok(None),
        }
    }

    /// The directory `find` opens, or None when no directory upward holds `opsimath.toml`.
    fn root() -> Result<Option<PathBuf>> {
        if let Some(root) = CHOSEN.get() {
            return Ok(Some(root.clone()));
        }
        if let Ok(root) = std::env::var("OPSI_VAULT") {
            return Ok(Some(PathBuf::from(root)));
        }
        let cwd = std::env::current_dir().context("reading the current directory")?;
        let mut dir = cwd.as_path();
        loop {
            if dir.join(CONFIG_FILE).is_file() {
                return Ok(Some(dir.to_path_buf()));
            }
            match dir.parent() {
                Some(parent) => dir = parent,
                None => return Ok(None),
            }
        }
    }

    pub fn open(root: &Path) -> Result<Vault> {
        let config_path = root.join(CONFIG_FILE);
        if !config_path.is_file() {
            bail!("{} is not a vault: no {CONFIG_FILE}", root.display());
        }
        let config = Config::load(&config_path)?;
        Ok(Vault {
            root: root.to_path_buf(),
            config,
        })
    }

    /// Topic names, sorted. A topic is a directory holding `graph.toml`.
    pub fn topic_names(&self) -> Result<Vec<String>> {
        let mut names = Vec::new();
        let entries = std::fs::read_dir(&self.root)
            .with_context(|| format!("reading {}", self.root.display()))?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            if entry.path().join("graph.toml").is_file() {
                names.push(name);
            }
        }
        names.sort();
        Ok(names)
    }

    pub fn load_topics(&self) -> Result<Vec<Topic>> {
        let mut topics = Vec::new();
        for name in self.topic_names()? {
            topics.push(self.read_topic(&name)?);
        }
        Ok(topics)
    }

    /// The topic a command names. The name follows the rule `topic new` applies, so it
    /// cannot point outside the vault.
    pub fn load_topic(&self, name: &str) -> Result<Topic> {
        check_topic_name(name)?;
        self.read_topic(name)
    }

    fn read_topic(&self, name: &str) -> Result<Topic> {
        let dir = self.root.join(name);
        let graph_path = dir.join("graph.toml");
        if !graph_path.is_file() {
            bail!("no subject {name:?} in this vault; `opsi topic new {name}` creates one");
        }
        let graph = Graph::load(&graph_path)?;
        let records = evidence::read_log(&dir.join("log.jsonl"))?;
        let counted = crate::state::counting_for_graph(&records, name, &graph);
        Ok(Topic {
            name: name.to_string(),
            dir,
            graph,
            records: counted,
            log: records,
        })
    }

    pub fn state_path(&self) -> PathBuf {
        self.root.join(".opsimath").join("state.json")
    }

    fn day_path(&self) -> PathBuf {
        self.root.join(".opsimath").join("day.json")
    }

    /// The minutes the learner last gave for a day, if any. The file is only a reminder,
    /// so one that cannot be read is skipped with a warning.
    pub fn day(&self) -> Option<Day> {
        let path = self.day_path();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return None,
            Err(err) => {
                eprintln!("warning: could not read {}: {err}", path.display());
                return None;
            }
        };
        match serde_json::from_str(&text) {
            Ok(day) => Some(day),
            Err(err) => {
                eprintln!(
                    "warning: {} cannot be read ({err}); today's minutes come from opsimath.toml",
                    path.display()
                );
                None
            }
        }
    }

    pub fn set_day(&self, day: &Day) -> Result<()> {
        let text = serde_json::to_string(day)?;
        write_atomic(&self.day_path(), &(text + "\n"))
    }

    fn requests_path(&self) -> PathBuf {
        self.root.join(".opsimath").join("requests.json")
    }

    /// Pending review-lesson requests kept beside `day.json`. Missing or unreadable files
    /// leave the list empty with a warning.
    pub fn recap_requests(&self) -> Vec<RecapRequest> {
        let path = self.requests_path();
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Vec::new(),
            Err(err) => {
                eprintln!("warning: could not read {}: {err}", path.display());
                return Vec::new();
            }
        };
        match serde_json::from_str(&text) {
            Ok(requests) => requests,
            Err(err) => {
                eprintln!(
                    "warning: {} cannot be read ({err}); ignoring queued recap requests",
                    path.display()
                );
                Vec::new()
            }
        }
    }

    pub fn set_recap_requests(&self, requests: &[RecapRequest]) -> Result<()> {
        let path = self.requests_path();
        if requests.is_empty() {
            match std::fs::remove_file(&path) {
                Ok(()) => return Ok(()),
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                Err(err) => {
                    return Err(err).with_context(|| format!("removing {}", path.display()));
                }
            }
        }
        let text = serde_json::to_string_pretty(requests)?;
        write_atomic(&path, &(text + "\n"))
    }

    /// Creates the topic's files that are missing, and sets its title when given.
    pub fn create_topic(&self, name: &str, title: Option<&str>) -> Result<Scaffold> {
        check_topic_name(name)?;
        let title = match title.map(str::trim) {
            Some("") => bail!("the title is empty; leave it out to show the subject as {name}"),
            Some(title) if title.contains('\n') => bail!("the title must be one line"),
            other => other,
        };
        let dir = self.root.join(name);
        let mut scaffold = write_files(&dir, &TOPIC_TEMPLATES)?;
        if let Some(title) = title {
            set_title(&dir.join("graph.toml"), title)?;
        }
        for sub in TOPIC_DIRS {
            let path = dir.join(sub);
            if path.is_dir() {
                scaffold.kept.push(path);
            } else {
                std::fs::create_dir_all(&path)
                    .with_context(|| format!("creating {}", path.display()))?;
                scaffold.created.push(path);
            }
        }
        Ok(scaffold)
    }
}

/// The topics no hold keeps out of the day at `now`.
pub fn unheld(topics: &[Topic], now: Time) -> Vec<Topic> {
    topics
        .iter()
        .filter(|topic| topic.hold(now).is_none())
        .cloned()
        .collect()
}

impl Vault {
    /// Holds a topic until a day, or until it is resumed; `None` resumes it.
    pub fn set_hold(&self, name: &str, hold: Option<&Hold>) -> Result<()> {
        let topic = self.load_topic(name)?;
        let path = topic.dir.join("graph.toml");
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let mut doc: toml_edit::DocumentMut = text
            .parse()
            .with_context(|| format!("parsing {}", path.display()))?;
        match hold {
            Some(hold) => {
                let mut table = toml_edit::InlineTable::new();
                if let Some(until) = hold.until {
                    table.insert("until", until.to_string().into());
                }
                doc["hold"] = toml_edit::value(table);
            }
            None => {
                doc.remove("hold");
            }
        }
        write_graph(&path, &doc.to_string())
    }
}

/// Sets `title` at the top of a graph file, keeping the rest of it as written.
fn set_title(path: &Path, title: &str) -> Result<()> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut doc: toml_edit::DocumentMut = text
        .parse()
        .with_context(|| format!("parsing {}", path.display()))?;
    doc["title"] = toml_edit::value(title);
    write_graph(path, &doc.to_string())
}

/// Writes a graph file only if `text` loads as a graph, so a failed edit leaves the file
/// as it was.
fn write_graph(path: &Path, text: &str) -> Result<()> {
    toml::from_str::<Graph>(text).with_context(|| format!("parsing {}", path.display()))?;
    write_atomic(path, text)
}

pub fn init(root: &Path) -> Result<Scaffold> {
    write_files(root, &VAULT_TEMPLATES)
}

pub fn check_topic_name(name: &str) -> Result<()> {
    let mut ok = !name.is_empty() && !name.starts_with('.') && !name.starts_with('-');
    for c in name.chars() {
        if !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.') {
            ok = false;
        }
    }
    if !ok {
        bail!(
            "subject name {name:?}: use letters, digits, '-', '_' or '.', like `rust` or `linear-algebra`"
        );
    }
    Ok(())
}

/// Writes the file through a temporary one beside it, so a reader sees the old text or
/// the new, never part of it.
pub fn write_atomic(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(format!(".{}.tmp", std::process::id()));
    let temporary = PathBuf::from(temporary);
    std::fs::write(&temporary, text).with_context(|| format!("writing {}", temporary.display()))?;
    let renamed = std::fs::rename(&temporary, path);
    if renamed.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    renamed.with_context(|| format!("writing {}", path.display()))
}

/// Holds `.opsimath/<name>.lock` until the returned file is dropped, so one opsi process
/// at a time reads and then changes what the lock guards.
pub fn lock(root: &Path, name: &str) -> Result<std::fs::File> {
    let dir = root.join(".opsimath");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(format!("{name}.lock"));
    let file =
        std::fs::File::create(&path).with_context(|| format!("opening {}", path.display()))?;
    file.lock()
        .with_context(|| format!("locking {}", path.display()))?;
    Ok(file)
}

/// How long `lock_by` waits before it tries a held lock again.
pub const LOCK_POLL: Duration = Duration::from_millis(50);

/// Like `lock`, but gives up at the deadline and then gives None.
pub fn lock_by(root: &Path, name: &str, deadline: Instant) -> Result<Option<std::fs::File>> {
    let dir = root.join(".opsimath");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(format!("{name}.lock"));
    let file =
        std::fs::File::create(&path).with_context(|| format!("opening {}", path.display()))?;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(std::fs::TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(LOCK_POLL);
            }
            Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
            Err(std::fs::TryLockError::Error(err)) => {
                return Err(err).with_context(|| format!("locking {}", path.display()));
            }
        }
    }
}

/// Writes each file that does not exist yet. Existing files are never touched.
fn write_files(dir: &Path, files: &[(&str, &str)]) -> Result<Scaffold> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut scaffold = Scaffold {
        created: Vec::new(),
        kept: Vec::new(),
    };
    for (name, content) in files {
        let path = dir.join(name);
        if path.exists() {
            scaffold.kept.push(path);
            continue;
        }
        std::fs::write(&path, content).with_context(|| format!("writing {}", path.display()))?;
        scaffold.created.push(path);
    }
    Ok(scaffold)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_and_topic_new_keep_existing_files() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("AGENTS.md"), "mine").unwrap();
        let scaffold = init(dir.path()).unwrap();
        assert_eq!(scaffold.created.len(), 3);
        assert_eq!(scaffold.kept, vec![dir.path().join("AGENTS.md")]);
        assert_eq!(
            std::fs::read_to_string(dir.path().join("AGENTS.md")).unwrap(),
            "mine"
        );
        assert_eq!(
            std::fs::read_to_string(dir.path().join("CLAUDE.md")).unwrap(),
            "@AGENTS.md\n"
        );

        let vault = Vault::open(dir.path()).unwrap();
        let scaffold = vault.create_topic("rust", None).unwrap();
        assert_eq!(scaffold.created.len(), 8);
        let again = vault.create_topic("rust", None).unwrap();
        assert!(again.created.is_empty());
        assert_eq!(vault.topic_names().unwrap(), vec!["rust"]);
        let topic = vault.load_topic("rust").unwrap();
        assert!(topic.graph.nodes.is_empty());
        assert!(vault.create_topic("../x", None).is_err());
    }
}
