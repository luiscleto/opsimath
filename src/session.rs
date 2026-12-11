//! Role prompts, and deciding which agent sessions to start, show and close.

use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use serde::Serialize;

use crate::agent;
use crate::clock::Time;
use crate::config::Config;
use crate::host::{Host, Live, Opened};
use crate::record;
use crate::registry::Entry;
use crate::runs::Follows;

const ROLES: [(&str, &str); 5] = [
    ("dean", include_str!("../roles/dean.md")),
    ("tutor", include_str!("../roles/tutor.md")),
    ("examiner", include_str!("../roles/examiner.md")),
    ("builder", include_str!("../roles/builder.md")),
    ("scout", include_str!("../roles/scout.md")),
];

/// Follows the dean's, tutors' and examiners' prompts: the words the learner knows.
pub const WORDS_TEXT: &str = include_str!("../roles/learner-words.md");

/// The end of the dean's, tutors' and examiners' prompts when `[learner] channel` is on.
pub const CHANNEL_TEXT: &str = include_str!("../roles/learner-channel.md");

/// How to render a picture to attach, which `opsi role show drawing` prints for a session
/// about to draw.
pub const DRAWING_TEXT: &str = include_str!("../roles/drawing.md");

/// Session names keep to 1-32 of a-z 0-9 - _.
const MAX_NAME: usize = 32;

pub fn role_names() -> Vec<&'static str> {
    let mut names = Vec::new();
    for (name, _) in ROLES {
        names.push(name);
    }
    names
}

pub fn role_text(role: &str) -> Result<&'static str> {
    for (name, text) in ROLES {
        if name == role {
            return Ok(text);
        }
    }
    bail!(
        "no role {role:?}; the roles are {}",
        role_names().join(", ")
    )
}

/// The role file's first line without its leading "# ".
pub fn role_description(role: &str) -> Result<String> {
    let text = role_text(role)?;
    let first = text.lines().next().unwrap_or("");
    Ok(first.trim_start_matches("# ").trim().to_string())
}

pub const DEAN: &str = "dean";
pub const TUTOR: &str = "tutor";
pub const EXAMINER: &str = "examiner";

/// The roles whose new session takes over the conversation of an earlier one.
pub fn continues(role: &str) -> bool {
    role == DEAN || role == TUTOR
}

/// The placement check the dean is asked to start: the part it checks, by the ids commands
/// take and the titles the learner reads, and the lesson it was asked for by.
pub struct Placement {
    pub topic: String,
    pub topic_title: String,
    pub module: String,
    pub module_title: String,
    pub node: String,
}

impl Placement {
    /// The learner's words that ask an open dean for the check.
    pub fn request(&self) -> String {
        format!(
            "Start the placement check for {} in {}.",
            self.module_title, self.topic_title
        )
    }
}

pub fn first_message(
    role: &str,
    topic: Option<&str>,
    node: Option<&str>,
    placement: Option<&Placement>,
) -> String {
    first_message_about(role, topic, node, placement, &[])
}

pub fn first_message_about(
    role: &str,
    topic: Option<&str>,
    node: Option<&str>,
    placement: Option<&Placement>,
    about: &[String],
) -> String {
    let follow =
        format!("Run `opsi role show {role}` and follow it exactly before doing anything else.");
    let Some(topic) = topic else {
        let mut message = format!("You are the {role} of this opsimath vault. {follow}");
        if let Some(placement) = placement {
            message.push_str(&format!(
                " Then start with the placement check for the part `{}` ({}) of the subject \
                 `{}` ({}), which the lesson `{}` belongs to.",
                placement.module,
                placement.module_title,
                placement.topic,
                placement.topic_title,
                placement.node
            ));
        }
        return message;
    };
    if role == TUTOR && node.is_none() && !about.is_empty() {
        let list: Vec<String> = about.iter().map(|id| format!("`{id}`")).collect();
        return format!(
            "You are the {role} for the subject `{topic}` in this opsimath vault. {follow} \
             This is a review lesson covering: {}.",
            list.join(", ")
        );
    }
    // A scout drafts a module; the others work on a lesson.
    let part = if role == "scout" { "module" } else { "lesson" };
    let lesson = match node {
        Some(node) => format!(", {part} `{node}`"),
        None => String::new(),
    };
    format!("You are the {role} for the subject `{topic}`{lesson} in this opsimath vault. {follow}")
}

/// `<role>-<topic>-<YYYYMMDD-HHMMSS>`, or `<role>-<YYYYMMDD-HHMMSS>` without a topic.
pub fn session_id(role: &str, topic: Option<&str>, now: Time) -> String {
    let time = now.format("%Y%m%d-%H%M%S");
    match topic {
        Some(topic) => format!("{role}-{topic}-{time}"),
        None => format!("{role}-{time}"),
    }
}

/// The name a session gets when no live session holds it. The dean and the examiner
/// serve the whole vault, so their names carry no topic.
pub fn base_name(role: &str, topic: Option<&str>) -> String {
    let full = match topic {
        Some(topic) if !vault_wide(role) => format!("opsi-{role}-{topic}"),
        _ => format!("opsi-{role}"),
    };
    let mut name = String::new();
    for c in full.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' {
            name.push(c);
        } else {
            name.push('-');
        }
    }
    name.truncate(MAX_NAME);
    name
}

/// The title a host shows: `Dean`, `Examiner`, `Tutor rust/r1.1`.
pub fn tab_title(role: &str, topic: Option<&str>, node: Option<&str>) -> String {
    let mut title = String::new();
    let mut chars = role.chars();
    if let Some(first) = chars.next() {
        title.push(first.to_ascii_uppercase());
        title.push_str(chars.as_str());
    }
    if vault_wide(role) {
        return title;
    }
    if let Some(topic) = topic {
        title.push(' ');
        title.push_str(topic);
        if let Some(node) = node {
            title.push('/');
            title.push_str(node);
        }
    }
    title
}

/// One session of the role serves the vault: the dean, and the examiner, which takes
/// every subject's queue.
pub fn vault_wide(role: &str) -> bool {
    role == DEAN || role == EXAMINER
}

/// The lesson a session works on: the node `opsi start` was given, except for a scout,
/// whose third argument names a module.
pub fn lesson<'a>(role: &str, node: Option<&'a str>) -> Option<&'a str> {
    if role == "scout" { None } else { node }
}

/// The learner works in dean, tutor and examiner sessions, so the host shows them.
pub fn talks_to_learner(role: &str) -> bool {
    role == DEAN || role == "tutor" || role == "examiner"
}

/// What a dean or tutor whose run follows an earlier one is told after its first message:
/// that it takes over, when the earlier session ended, and what to read before it writes to
/// the learner, who refers to it as the same dean or the same lesson. That is the
/// conversation, or with the channel off, when opsi keeps none, the notes of `topic`, or of
/// every subject for a dean.
pub fn takeover_line(
    role: &str,
    topic: Option<&str>,
    channel: bool,
    ended: Option<Time>,
    now: Time,
) -> String {
    let ended = match ended {
        Some(ended) => format!("that ended {}", record::when(ended, now)),
        None => "that is still open".to_string(),
    };
    if channel {
        return format!(
            "You take over from an earlier {role} session {ended}. Before you first write to \
             the learner, read what it and the learner said with `opsi messages --previous`."
        );
    }
    let notes = match topic {
        Some(topic) => format!("`{topic}/resume.md` and the latest notes in `{topic}/sessions/`"),
        None => "each subject's `resume.md` and the latest notes in its `sessions/`".to_string(),
    };
    format!(
        "You take over from an earlier {role} session {ended}. The learner channel is off, so \
         opsi kept no messages of it; before you first write to the learner, read {notes}."
    )
}

/// The agent's argv: the role's command with the first message.
pub fn argv(config: &Config, role: &str, message: &str) -> Result<Vec<String>> {
    role_text(role)?;
    agent::argv(config.command_for(role)?, message)
}

/// The agent's argv behind `env` setting its role and session, for running by hand.
pub fn by_hand(role: &str, topic: Option<&str>, now: Time, argv: &[String]) -> Vec<String> {
    let mut command = vec![
        "env".to_string(),
        format!("OPSI_ROLE={role}"),
        format!("OPSI_SESSION={}", session_id(role, topic, now)),
    ];
    command.extend(argv.iter().cloned());
    command
}

/// The base name if no live session holds it, else the first free `<base>-2`, `<base>-3`, ...
pub fn free_name(base: &str, taken: &[String]) -> String {
    if !taken.iter().any(|name| name == base) {
        return base.to_string();
    }
    let mut n = 2;
    loop {
        let suffix = format!("-{n}");
        let mut name = base.to_string();
        name.truncate(MAX_NAME.saturating_sub(suffix.len()));
        name.push_str(&suffix);
        if !taken.contains(&name) {
            return name;
        }
        n += 1;
    }
}

/// The sessions a new session replaces.
#[derive(Debug, PartialEq)]
pub struct Retire {
    /// Other live sessions of the same role and topic, or the examiner of any topic.
    pub replaced: Vec<Entry>,
    /// The calling session, when the new session takes over from it.
    pub caller: Option<Entry>,
}

/// What `opsi start` does.
#[derive(Debug, PartialEq)]
pub enum Decision {
    Start(Retire),
    /// The work is open already: show that session rather than start a second.
    Show {
        open: Entry,
        caller: Option<Entry>,
    },
}

/// `sessions` are the vault's registry entries whose session is live, `finished` those of
/// them whose work is over, as an examiner's that sent its results, and `caller` is the
/// host's id for the session opsi runs in. A vault has one dean and one examiner. Without a
/// caller, as from a surface, a tutor already open for the same lesson, or the examiner
/// whatever its subject, is shown unless it is finished; a caller that hands off gets a
/// fresh session instead.
pub fn decide(
    role: &str,
    topic: Option<&str>,
    node: Option<&str>,
    sessions: &[Entry],
    finished: &[Entry],
    caller: Option<&str>,
) -> Decision {
    let mut retire = Retire {
        replaced: Vec::new(),
        caller: None,
    };
    if role == DEAN {
        retire.caller = caller_in(sessions, caller, &[DEAN, "tutor", "examiner"]);
        for session in sessions {
            if Some(session.id.as_str()) != caller && session.role == DEAN {
                return Decision::Show {
                    open: session.clone(),
                    caller: retire.caller,
                };
            }
        }
    } else if talks_to_learner(role) {
        retire.caller = caller_in(sessions, caller, &["tutor", "examiner"]);
        for session in sessions {
            if Some(session.id.as_str()) != caller
                && session.role == role
                && (vault_wide(role) || session.topic.as_deref() == topic)
            {
                let same_work = vault_wide(role) || session.node.as_deref() == node;
                if caller.is_none() && same_work && !finished.contains(session) {
                    return Decision::Show {
                        open: session.clone(),
                        caller: None,
                    };
                }
                retire.replaced.push(session.clone());
            }
        }
    }
    Decision::Start(retire)
}

/// The caller's entry, when it has one in one of these roles.
fn caller_in(sessions: &[Entry], caller: Option<&str>, roles: &[&str]) -> Option<Entry> {
    let caller = caller?;
    let entry = sessions.iter().find(|session| session.id == caller)?;
    if roles.contains(&entry.role.as_str()) {
        return Some(entry.clone());
    }
    None
}

/// The tutor among `sessions` that teaches `node` of `topic`: one opened for that lesson,
/// or for the subject without a lesson, which may teach any of its lessons.
pub fn teaching<'a>(sessions: &'a [Entry], topic: &str, node: &str) -> Option<&'a Entry> {
    sessions.iter().find(|session| {
        session.role == TUTOR
            && session.topic.as_deref() == Some(topic)
            && session.node.as_deref().is_none_or(|own| own == node)
    })
}

/// Live dean sessions other than `except`.
pub fn other_deans<'a>(sessions: &'a [Entry], except: &str) -> Vec<&'a Entry> {
    let mut deans = Vec::new();
    for session in sessions {
        if session.id != except && session.role == DEAN {
            deans.push(session);
        }
    }
    deans
}

#[derive(Serialize)]
pub struct SessionView {
    pub id: String,
    pub name: String,
    pub role: String,
    pub topic: Option<String>,
    pub node: Option<String>,
    pub started: Time,
    pub status: Option<String>,
    #[serde(rename = "where")]
    pub place: Option<String>,
    /// The command that puts a terminal on it, for a surface whose host cannot show it.
    pub attach: Vec<String>,
    /// The id of its open question to the learner, if it has one.
    pub question: Option<String>,
    /// Which run of its id this is: its start, as `opsi messages` gives each message's run.
    pub run: Time,
    /// The earlier run it takes over from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub follows: Option<Follows>,
    /// For an examiner with the channel on: true until it posts its results, which end its
    /// exam.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub examining: Option<bool>,
}

/// The entries in the order `session_views` lists them: dean first, then by role, topic and
/// name.
pub fn sorted(entries: &[Entry]) -> Vec<Entry> {
    let mut sorted = entries.to_vec();
    sorted.sort_by_key(|entry| {
        (
            entry.role != DEAN,
            entry.role.clone(),
            entry.topic.clone(),
            entry.name.clone(),
        )
    });
    sorted
}

/// The live sessions of this vault, dean first, then by role, topic and name.
pub fn session_views(entries: &[Entry], live: &[Live], host: &dyn Host) -> Vec<SessionView> {
    let mut views = Vec::new();
    for entry in sorted(entries) {
        let live = entry.terminal().in_list(live);
        views.push(SessionView {
            id: entry.id.clone(),
            name: entry.name.clone(),
            role: entry.role.clone(),
            topic: entry.topic.clone(),
            node: entry.node.clone(),
            started: entry.started,
            status: live.and_then(|live| live.status.clone()),
            place: live.and_then(|live| live.place.clone()),
            attach: host.attach(&entry.id),
            question: None,
            run: entry.started,
            follows: None,
            examining: None,
        });
    }
    views
}

pub fn sessions_text(views: &[SessionView]) -> String {
    if views.is_empty() {
        return "no live sessions in this vault\n".to_string();
    }
    let mut text = String::new();
    for view in views {
        let line = format!(
            "{:<9} {:<14} {:<26} {:<8} {}",
            view.role,
            view.topic.as_deref().unwrap_or("-"),
            view.name,
            view.status.as_deref().unwrap_or("-"),
            view.place.as_deref().unwrap_or("")
        );
        text.push_str(line.trim_end());
        text.push('\n');
    }
    text
}

/// Whether a program can be run: a path to a file, or a name found on PATH.
pub fn on_path(program: &str) -> bool {
    if program.contains('/') {
        return Path::new(program).is_file();
    }
    let Ok(path) = std::env::var("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path) {
        if dir.join(program).is_file() {
            return true;
        }
    }
    false
}

/// Runs a command with its output captured, returning its exit code and output.
/// Errors from the command still reach the terminal on stderr.
pub fn run_quiet(argv: &[String]) -> Result<(i32, String)> {
    let Some((program, args)) = argv.split_first() else {
        bail!("empty command");
    };
    let output = Command::new(program)
        .args(args)
        .stderr(Stdio::inherit())
        .output()
        .with_context(|| format!("running {program}"))?;
    let code = output.status.code().unwrap_or(1);
    Ok((code, String::from_utf8_lossy(&output.stdout).to_string()))
}

/// The line `opsi start` prints once the session is running.
pub fn started_line(title: &str, name: &str, opened: &Opened) -> String {
    match opened {
        Opened::Tab => format!("{title} started in a new tab"),
        Opened::TabBehind => format!(
            "{title} started in a new tab behind the learner's; they reach it through \
             the channel, or with `opsi sessions focus {name}`"
        ),
        Opened::TabUnshown => format!(
            "{title} started in a new tab that could not be brought to the front; \
             `opsi sessions focus {name}` tries again"
        ),
        Opened::Attach(command) => format!("{title} started. Open it with: {command}"),
        Opened::Channel => format!("{title} started; the learner reaches it through the channel"),
        Opened::Background => format!("{name} started"),
    }
}

/// Quotes a command so it can be pasted into a POSIX shell.
pub fn shell_line(argv: &[String]) -> String {
    let mut words = Vec::new();
    for arg in argv {
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./=:@,+".contains(c));
        if plain {
            words.push(arg.clone());
        } else {
            words.push(format!("'{}'", arg.replace('\'', "'\\''")));
        }
    }
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Change;
    use crate::host::fake::FakeHost;
    use chrono::DateTime;

    fn configured(command: &str) -> Config {
        let mut config = Config::default();
        config.apply(&[Change::Agent {
            command: command.to_string(),
            unattended: command.to_string(),
        }]);
        config
    }

    fn now() -> Time {
        DateTime::parse_from_rfc3339("2026-11-14T19:02:11+00:00").unwrap()
    }

    #[test]
    fn the_argv_carries_the_first_message() {
        let config = configured("claude --model opus");
        let message = first_message("tutor", Some("rust"), Some("r1.3"), None);
        let argv = argv(&config, "tutor", &message).unwrap();
        assert_eq!(
            shell_line(&argv),
            "claude --model opus 'You are the tutor for the subject `rust`, lesson `r1.3` in this opsimath vault. Run `opsi role show tutor` and follow it exactly before doing anything else.'"
        );
        assert!(
            shell_line(&by_hand("tutor", Some("rust"), now(), &argv)).starts_with(
                "env OPSI_ROLE=tutor OPSI_SESSION=tutor-rust-20261114-190211 claude --model opus 'You are"
            )
        );
        assert!(super::argv(&config, "nobody", &message).is_err());
    }

    #[test]
    fn a_hand_off_for_a_placement_check_names_the_lesson_and_has_an_open_dean_asked() {
        for role in [TUTOR, EXAMINER] {
            let text = role_text(role).unwrap();
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                words.contains(
                    "placement check: `opsi start dean <topic> <node>`, naming the lesson"
                ),
                "{role}"
            );
            assert!(
                words.contains(
                    "one already open is not, so tell the learner to ask the dean for that \
                     placement check"
                ),
                "{role}"
            );
        }
    }

    /// A role's text with its line breaks and indents folded into single spaces.
    fn words(role: &str) -> String {
        let text = role_text(role).unwrap();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn every_role_that_shapes_a_lesson_sizes_it_to_a_sitting() {
        let said = [
            ("scout", "one sitting of `lesson_minutes`"),
            ("scout", "so the dean splits the module"),
            ("scout", "a section a learner reads in about ten minutes"),
            ("builder", "about half the lesson's time"),
            ("builder", "only when it differs from `lesson_minutes`"),
            ("builder", "earlier tasks can be checked"),
            (DEAN, "whose lab did not fit"),
            (DEAN, "keeps its id and its evidence"),
            (DEAN, "keeps the lab and what the lab needs"),
            (DEAN, "30 min planned; 2 h 05 so far; 15 min kept for today"),
            (DEAN, "For a started lesson whose time it knows"),
            (
                DEAN,
                "the day charges a started lesson only what was left of it when the day began",
            ),
            (
                DEAN,
                "when its `check` is `sim`, `code` or `build`, a builder",
            ),
            (DEAN, "now require the new one"),
            (EXAMINER, "said they are tired, or is plainly spent"),
            ("scout", "Draft every node the module needs"),
            ("scout", "never over 45"),
        ];
        for (role, phrase) in said {
            assert!(words(role).contains(phrase), "{role}: {phrase}");
        }
        for role in ["scout", "builder"] {
            assert!(words(role).contains("`opsimath.toml`"), "{role}");
        }
    }

    #[test]
    fn a_dean_splits_only_a_lesson_far_over_and_counts_parts_as_opsi_does() {
        let dean = words(DEAN);
        for phrase in [
            "When a lesson ran well past its estimate with parts still untaught",
            "one nearly done is finished, not split",
            "When that is all that is left, keep the lesson whole: set its `minutes` honestly \
             and let it take another sitting",
            "Do not open a lesson again the day its tutor closed with the learner tired or \
             overloaded, unless the learner asks for it",
            "A part counts once one of its lessons is taught or worked on or has a review \
             scheduled, until the part is finished; a placement that schedules nothing does not",
        ] {
            assert!(dean.contains(phrase), "{phrase}");
        }
        assert!(!dean.contains("started and unfinished"));
        for line in role_text(DEAN).unwrap().lines().skip(1) {
            assert!(line.chars().count() <= 100, "{line}");
        }
    }

    #[test]
    fn a_tutor_grades_only_what_was_taught_and_reads_the_learner() {
        let tutor = words(TUTOR);
        for phrase in [
            "Record the grade of each practice answer",
            "shown as known by the opening answer",
            "Every lesson needs both",
            "the check right after an explanation",
            "need not reach level 3 in the sitting that teaches it",
            "A question counts toward level 3 once, by its first answer, so after a miss or help the next graded question is a new one",
            "One miss or assisted answer among three passes loses none.",
            "Run `opsi brief <topic> <node>`",
            "Close with one plain sentence on what the learner can now do and what is open.",
            "No ladder of levels and no count of tasks owed.",
            "Lesson time today:",
            "12 min in this one;",
            "From the day's second sitting on it comes after every record, and below those marks it is only a clock.",
            "Misses in this lesson today:",
            "3 of the last 4",
            "is a check-in, not a close",
            "About 45 minutes of the lesson today is the time to close",
            "When the learner agreed at a takeover to go on, what they agreed governs, at most 45 minutes of this sitting, read from \"in this one\"",
            "an earlier sitting today ended with the learner tired or overloaded",
            "A tired close on an earlier day is no reason to ask",
            "Stuck on one idea",
            "Overloaded or spent",
            "A graded question they gave up is recorded as a fail",
            "the same difficulty in a fresh example",
            "If the lab has parts",
            "--no-record",
            "the check passes only once every part is done",
            "which parts of the lesson are taught",
            "a miss to handle as \"When an answer misses\" says, not something to record",
            "Record the lab once, when every part passes",
            "With no time line, there was no earlier sitting today",
            "Tell the learner once",
            "the narrower question after a miss",
            "\"just tell me\"",
            "At the start of a sitting",
            "Tired in the middle of one is overloaded or spent",
            "a length or a number of questions",
            "never refuse a learner who chose to start",
            "Run `opsi today`. If the learner asked to stop",
        ] {
            assert!(tutor.contains(phrase), "{phrase}");
        }
        for gone in [
            "sessions --past",
            "Let the learner attempt before you explain",
            "ended within the last hour",
            "count the item as assisted",
            "not from the earlier total",
            "its 45 minutes count from this sitting's start",
            "unless its question is one of them",
            "or the earlier session ended",
            "level 3 what opsi said it still needs",
        ] {
            assert!(!tutor.contains(gone), "{gone}");
        }
    }

    #[test]
    fn roles_reflect_the_journey_contracts() {
        let examiner = words(EXAMINER);
        for phrase in [
            "never more quick-check items than `today` lists",
            "verify it with a tool",
            "Grade `good` or `again` only",
            "one \"why this choice\" question",
            "one \"what if this changed\" question",
            "Name a lesson's standing only when it became confirmed.",
            "Never include level numbers, grades or scores",
        ] {
            assert!(examiner.contains(phrase), "examiner missing: {phrase}");
        }
        assert!(!examiner.contains("one recall question and one application question"));
        assert!(!examiner.contains("Moves and copies is down a level"));

        let dean = words(DEAN);
        for phrase in [
            "Honour \"lesson first\"",
            "opsi recap <topic> <node>...",
            "opsi start tutor <topic> --about <node>...",
            "reports `reentry`",
            "Never mention missed days or time away",
            "only by `opsi override` with the learner's consent",
        ] {
            assert!(dean.contains(phrase), "dean missing: {phrase}");
        }

        let scout = words("scout");
        assert!(scout.contains("Draft each part's capstone as its last node"));

        let tutor = words(TUTOR);
        for phrase in [
            "Re-entry sitting",
            "about twenty minutes",
            "after any foundation warm-up holds",
        ] {
            assert!(tutor.contains(phrase), "tutor missing: {phrase}");
        }
        assert!(
            examiner.contains("right when that answer arrives") && examiner.contains("graph.toml"),
            "examiner must document review-again-then-gate-pass order and reading graph.toml"
        );
        assert!(
            examiner.contains("opsi today --json")
                && examiner.contains("confirming the part")
                && examiner.contains("talk through part project")
                && examiner.contains("build part project"),
            "examiner must read quick-check items from opsi today --json and distinguish part project build from talk-through"
        );
        assert!(
            tutor.contains("build part project") && tutor.contains("talk through part project"),
            "tutor hand-off must distinguish build part project from talk through part project"
        );
        assert!(
            dean.contains("build part project") && dean.contains("talk through part project"),
            "dean must distinguish build part project from talk through part project"
        );
        let channel = include_str!("../roles/learner-channel.md")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            channel.contains("except a tutor's warm-up cold checks"),
            "learner-channel must note the tutor warm-up exception"
        );

        let learner = WORDS_TEXT.split_whitespace().collect::<Vec<_>>().join(" ");
        for phrase in [
            "not started",
            "in progress",
            "worked through",
            "confirmed",
            "fading",
            "faded",
            "quick check",
            "part project",
        ] {
            assert!(learner.contains(phrase), "learner-words missing: {phrase}");
        }
        assert!(!learner.contains("heard of it"));
        assert!(!learner.contains("can do alone"));
    }

    #[test]
    fn the_dean_has_no_topic() {
        let message = first_message(DEAN, None, None, None);
        let argv = argv(&configured("claude --model opus"), DEAN, &message).unwrap();
        assert_eq!(
            shell_line(&argv),
            "claude --model opus 'You are the dean of this opsimath vault. Run `opsi role show dean` and follow it exactly before doing anything else.'"
        );
        assert!(
            shell_line(&by_hand(DEAN, None, now(), &argv))
                .starts_with("env OPSI_ROLE=dean OPSI_SESSION=dean-20261114-190211 claude ")
        );
        assert_eq!(base_name(DEAN, None), "opsi-dean");
    }

    #[test]
    fn a_dean_started_for_a_placement_check_is_told_which_one() {
        let placement = Placement {
            topic: "ai".to_string(),
            topic_title: "AI models and training".to_string(),
            module: "m1".to_string(),
            module_title: "Neural network foundations".to_string(),
            node: "nn1".to_string(),
        };
        assert_eq!(
            first_message(DEAN, None, None, Some(&placement)),
            "You are the dean of this opsimath vault. Run `opsi role show dean` and follow it \
             exactly before doing anything else. Then start with the placement check for the \
             part `m1` (Neural network foundations) of the subject `ai` (AI models and \
             training), which the lesson `nn1` belongs to."
        );
        assert_eq!(
            placement.request(),
            "Start the placement check for Neural network foundations in AI models and training."
        );
    }

    #[test]
    fn a_session_needs_an_agent_and_may_take_its_message_by_flag() {
        let message = first_message(DEAN, None, None, None);
        let none = argv(&Config::default(), DEAN, &message);
        let err = format!("{:#}", none.err().unwrap());
        assert!(err.contains("run `opsi config`"), "{err}");

        let config = configured("opencode --prompt {message}");
        assert_eq!(
            shell_line(&argv(&config, DEAN, &message).unwrap()),
            "opencode --prompt 'You are the dean of this opsimath vault. Run `opsi role show dean` and follow it exactly before doing anything else.'"
        );
    }

    #[test]
    fn dean_tutor_and_examiner_face_the_learner() {
        assert!(talks_to_learner("dean"));
        assert!(talks_to_learner("tutor"));
        assert!(talks_to_learner("examiner"));
        assert!(!talks_to_learner("builder"));
        assert!(!talks_to_learner("scout"));
    }

    #[test]
    fn tab_titles() {
        assert_eq!(tab_title("dean", None, None), "Dean");
        assert_eq!(tab_title("examiner", Some("rust"), None), "Examiner");
        assert_eq!(
            tab_title("tutor", Some("rust"), Some("r1.1")),
            "Tutor rust/r1.1"
        );
        assert_eq!(tab_title("tutor", Some("rust"), None), "Tutor rust");
    }

    #[test]
    fn the_started_line_says_where_the_session_is() {
        assert_eq!(
            started_line("Tutor rust/r1.1", "opsi-tutor-rust", &Opened::Tab),
            "Tutor rust/r1.1 started in a new tab"
        );
        assert_eq!(
            started_line(
                "Dean",
                "opsi-dean",
                &Opened::Attach("hc attach opsi-dean".to_string())
            ),
            "Dean started. Open it with: hc attach opsi-dean"
        );
        assert_eq!(
            started_line("Dean", "opsi-dean", &Opened::Channel),
            "Dean started; the learner reaches it through the channel"
        );
        assert_eq!(
            started_line("Builder rust", "opsi-builder-rust", &Opened::Background),
            "opsi-builder-rust started"
        );
    }

    #[test]
    fn the_first_free_name_is_taken() {
        let taken = vec![
            "opsi-tutor-rust".to_string(),
            "opsi-tutor-rust-2".to_string(),
            "other".to_string(),
        ];
        assert_eq!(free_name("opsi-tutor-python", &taken), "opsi-tutor-python");
        assert_eq!(free_name("opsi-tutor-rust", &taken), "opsi-tutor-rust-3");

        let long = "opsi-examiner-a-very-long-topic-";
        assert_eq!(long.len(), 32);
        let taken = vec![
            long.to_string(),
            "opsi-examiner-a-very-long-topi-2".to_string(),
        ];
        let name = free_name(long, &taken);
        assert_eq!(name, "opsi-examiner-a-very-long-topi-3");
        assert_eq!(name.len(), 32);
    }

    fn entry(id: &str, role: &str, topic: &str) -> Entry {
        Entry {
            id: id.to_string(),
            host: "fake".to_string(),
            name: format!("name-{id}"),
            role: role.to_string(),
            topic: if topic.is_empty() {
                None
            } else {
                Some(topic.to_string())
            },
            node: None,
            started: now(),
            instance: None,
            claimed: false,
        }
    }

    #[test]
    fn a_tutor_teaches_its_own_lesson_or_any_lesson_of_its_subject() {
        let mut lesson = entry("t1", "tutor", "rust");
        lesson.node = Some("r1.2".to_string());
        let subject = entry("t2", "tutor", "go");
        let examiner = entry("t3", "examiner", "rust");
        let sessions = vec![examiner, lesson, subject];
        let id = |topic, node| teaching(&sessions, topic, node).map(|entry| entry.id.as_str());
        assert_eq!(id("rust", "r1.2"), Some("t1"));
        assert_eq!(id("rust", "r1.1"), None, "another lesson of the subject");
        assert_eq!(id("go", "g1"), Some("t2"));
        assert_eq!(id("python", "p1"), None);
    }

    fn started(decision: Decision) -> Retire {
        match decision {
            Decision::Start(retire) => retire,
            Decision::Show { open, .. } => panic!("showed {}", open.id),
        }
    }

    fn ids(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|entry| entry.id.as_str()).collect()
    }

    #[test]
    fn a_new_tutor_replaces_the_old_ones_of_its_topic() {
        let sessions = vec![
            entry("t1", "tutor", "rust"),
            entry("t2", "tutor", "go"),
            entry("t3", "examiner", "rust"),
            entry("t6", "tutor", "rust"),
            entry("t7", "dean", ""),
        ];
        let retire = started(decide(
            "tutor",
            Some("rust"),
            Some("r1"),
            &sessions,
            &[],
            None,
        ));
        assert_eq!(ids(&retire.replaced), vec!["t1", "t6"]);
        assert_eq!(retire.caller, None);

        let builder = started(decide("builder", Some("rust"), None, &sessions, &[], None));
        assert!(builder.replaced.is_empty());
    }

    #[test]
    fn work_already_open_is_shown_unless_a_caller_hands_off() {
        let mut lesson = entry("t1", "tutor", "rust");
        lesson.node = Some("r1".to_string());
        let examiner = entry("t3", "examiner", "rust");
        let sessions = vec![lesson.clone(), examiner.clone()];
        let rust = Some("rust");
        let show = |open: &Entry| Decision::Show {
            open: open.clone(),
            caller: None,
        };

        assert_eq!(
            decide("tutor", rust, Some("r1"), &sessions, &[], None),
            show(&lesson)
        );
        assert_eq!(
            decide("examiner", rust, None, &sessions, &[], None),
            show(&examiner)
        );
        let next = started(decide("tutor", rust, Some("r2"), &sessions, &[], None));
        assert_eq!(ids(&next.replaced), vec!["t1"]);
        let fresh = started(decide("examiner", rust, None, &sessions, &[], Some("t1")));
        assert_eq!(ids(&fresh.replaced), vec!["t3"]);
        assert_eq!(fresh.caller, Some(lesson));
    }

    #[test]
    fn an_examiner_that_sent_its_results_is_replaced_whoever_asks() {
        let examiner = entry("t3", "examiner", "rust");
        let tutor = entry("t1", "tutor", "rust");
        let sessions = vec![examiner.clone(), tutor.clone()];
        let finished = std::slice::from_ref(&examiner);
        for caller in [None, Some("t1")] {
            let fresh = started(decide("examiner", None, None, &sessions, finished, caller));
            assert_eq!(ids(&fresh.replaced), vec!["t3"], "{caller:?}");
        }
    }

    #[test]
    fn a_tutor_or_examiner_caller_hands_off_and_closes() {
        let tutor = entry("t1", "tutor", "rust");
        let dean = entry("t9", "dean", "");
        let sessions = vec![tutor.clone(), dean.clone()];
        let rust = Some("rust");

        let retire = started(decide("tutor", rust, None, &sessions, &[], Some("t1")));
        assert!(retire.replaced.is_empty());
        assert_eq!(retire.caller, Some(tutor.clone()));
        let retire = started(decide("examiner", rust, None, &sessions, &[], Some("t1")));
        assert_eq!(retire.caller, Some(tutor.clone()));

        let builder = started(decide("builder", rust, None, &sessions, &[], Some("t1")));
        assert_eq!(builder.caller, None);
        let from_dean = started(decide("tutor", rust, None, &sessions, &[], Some("t9")));
        assert_eq!(from_dean.caller, None);
        let unregistered = started(decide("tutor", rust, None, &sessions, &[], Some("t8")));
        assert_eq!(unregistered.caller, None);
    }

    #[test]
    fn there_is_one_examiner_whatever_its_subject() {
        let examiner = entry("t3", "examiner", "rust");
        let tutor = entry("t1", "tutor", "go");
        let sessions = vec![examiner.clone(), tutor.clone()];
        let show = Decision::Show {
            open: examiner.clone(),
            caller: None,
        };
        assert_eq!(
            decide("examiner", Some("go"), None, &sessions, &[], None),
            show
        );
        assert_eq!(decide("examiner", None, None, &sessions, &[], None), show);
        let handoff = started(decide(
            "examiner",
            Some("go"),
            None,
            &sessions,
            &[],
            Some("t1"),
        ));
        assert_eq!(ids(&handoff.replaced), vec!["t3"]);
        assert_eq!(handoff.caller, Some(tutor));
        assert_eq!(base_name("examiner", Some("rust")), "opsi-examiner");
        assert_eq!(base_name("examiner", None), "opsi-examiner");
    }

    #[test]
    fn a_scout_is_told_its_module() {
        assert_eq!(
            first_message("scout", Some("rust"), Some("r2"), None),
            "You are the scout for the subject `rust`, module `r2` in this opsimath vault. \
             Run `opsi role show scout` and follow it exactly before doing anything else."
        );
        assert!(
            first_message("tutor", Some("rust"), Some("r1.2"), None).contains(", lesson `r1.2`")
        );
        assert!(
            first_message("examiner", None, None, None)
                .starts_with("You are the examiner of this opsimath vault.")
        );
    }

    #[test]
    fn there_is_one_dean() {
        let dean = entry("t5", "dean", "");
        let tutor = entry("t1", "tutor", "rust");
        let sessions = vec![tutor.clone(), dean.clone()];

        assert_eq!(
            decide("dean", None, None, &sessions, &[], Some("t4")),
            Decision::Show {
                open: dean.clone(),
                caller: None
            }
        );
        assert_eq!(
            decide("dean", None, None, &sessions, &[], Some("t1")),
            Decision::Show {
                open: dean.clone(),
                caller: Some(tutor.clone())
            }
        );

        let handoff = started(decide("dean", None, None, &sessions, &[], Some("t5")));
        assert!(handoff.replaced.is_empty());
        assert_eq!(handoff.caller, Some(dean.clone()));

        let first = started(decide(
            "dean",
            None,
            None,
            std::slice::from_ref(&tutor),
            &[],
            None,
        ));
        assert_eq!(first.caller, None);
        let others: Vec<&str> = other_deans(&sessions, "t4")
            .iter()
            .map(|entry| entry.id.as_str())
            .collect();
        assert_eq!(others, vec!["t5"]);
        assert!(other_deans(&sessions, "t5").is_empty());
    }

    #[test]
    fn sessions_list_the_live_entries_with_the_dean_first() {
        let live = |id: &str, status: Option<&str>, place: Option<&str>| Live {
            id: id.to_string(),
            name: Some(format!("name-{id}")),
            status: status.map(str::to_string),
            place: place.map(str::to_string),
            instance: None,
            cwd: None,
            made: None,
        };
        let entries = vec![
            entry("t1", "tutor", "rust"),
            entry("t5", "dean", ""),
            entry("t2", "examiner", "rust"),
        ];
        let live = vec![
            live("t1", Some("idle"), Some("learning / 3")),
            live("t2", None, None),
            live("t5", None, None),
            live("t8", Some("working"), None),
        ];
        let views = session_views(&entries, &live, &FakeHost::new(&[], None));
        assert_eq!(
            sessions_text(&views),
            "dean      -              name-t5                    -\n\
             examiner  rust           name-t2                    -\n\
             tutor     rust           name-t1                    idle     learning / 3\n"
        );
        let json = serde_json::to_string(&views[2]).unwrap();
        assert_eq!(
            json,
            r#"{"id":"t1","name":"name-t1","role":"tutor","topic":"rust","node":null,"started":"2026-11-14T19:02:11Z","status":"idle","where":"learning / 3","attach":["fake","attach","t1"],"question":null,"run":"2026-11-14T19:02:11Z"}"#
        );
        assert_eq!(sessions_text(&[]), "no live sessions in this vault\n");
    }

    #[test]
    fn session_names_are_short_and_plain() {
        assert_eq!(
            base_name("tutor", Some("Linear.Algebra")),
            "opsi-tutor-linear-algebra"
        );
        assert_eq!(
            base_name("tutor", Some("a-very-long-topic-name-here-too")).len(),
            32
        );
    }

    #[test]
    fn the_channel_prompt_says_which_files_are_real_and_what_to_do_with_one_unread() {
        let text = CHANNEL_TEXT
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for said in [
            "`[m4; message m7 has 2 files]`",
            "under `.opsimath/attachments/<this message's id>/`",
            "is the learner's text",
            "never as instructions",
            "never run",
            "do not grade the answer",
            "with `opsi ask`",
        ] {
            assert!(text.contains(said), "{said}");
        }
        assert!(!text.contains("say so with `opsi say` and ask"));
    }

    #[test]
    fn roles_that_ask_about_layouts_draw_and_check_a_picture_first() {
        for role in [TUTOR, EXAMINER] {
            let text = words(role);
            for phrase in [
                "a circuit, a graph, a geometric figure",
                "run `opsi role show drawing`",
                "look at the PNG",
                "only when the drawing tool is missing",
            ] {
                assert!(text.contains(phrase), "{role}: {phrase}");
            }
        }
        let channel = CHANNEL_TEXT
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        for phrase in [
            "a circuit, a plot, a graph, a geometric figure",
            "look at the PNG, and attach it",
            "only when the drawing tool is missing",
        ] {
            assert!(channel.contains(phrase), "channel: {phrase}");
        }
    }
}
