//! The lab drawer: the task and the last check in words, what opsi said of a check, and
//! where the drawer stands beside or over the thread.

use chrono::{DateTime, Local};

use crate::views::{Lab, LastCheck, TextBlock, Time, Unrecorded};

use super::words::{clock_words, split_title};

/// Where the lab drawer stands, and what becomes of the day column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    /// The day column stands beside the thread; otherwise it folds into the top bar's
    /// button.
    pub day_column: bool,
    pub drawer: Placement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Closed,
    /// On the right of the thread, which keeps its width.
    Beside,
    /// Over the thread, in a window too narrow for both.
    Sheet,
}

/// Where the drawer stands in a `narrow` window or a wide one.
pub fn layout(narrow: bool, drawer_open: bool) -> Layout {
    let drawer = match (drawer_open, narrow) {
        (false, _) => Placement::Closed,
        (true, false) => Placement::Beside,
        (true, true) => Placement::Sheet,
    };
    Layout {
        day_column: !narrow && drawer == Placement::Closed,
        drawer,
    }
}

/// Something stands over the thread: a `sheet` (Subjects, Settings or a picture opened
/// larger), the day column opened over it while folded, or the lab drawer as a sheet.
pub fn covered(layout: Layout, sheet: bool, day_open: bool) -> bool {
    sheet || (day_open && !layout.day_column) || layout.drawer == Placement::Sheet
}

/// What the lab drawer shows of `opsi lab`.
#[derive(Debug, Clone, PartialEq)]
pub struct LabCard {
    /// The task's own heading, else the lesson's title.
    pub title: String,
    /// The task under its heading, in Markdown.
    pub task: Option<String>,
    /// Why there is no task, or no check, to work on yet.
    pub missing: Option<String>,
    pub folder: bool,
    pub can_check: bool,
    pub last: Option<CheckWords>,
    /// The worked example's heading and the rest of it, as opsi split it.
    pub example: Option<(Option<String>, Vec<TextBlock>)>,
}

/// The last check in words.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckWords {
    pub passed: bool,
    pub verdict: &'static str,
    pub when: String,
    pub how: &'static str,
    pub recorded: bool,
    pub output: String,
}

/// What opsi said of the check the learner ran last: why it did not finish, or its notes
/// and warnings. The words stay while the drawer shows that check, and go once a newer
/// one, such as the tutor's, takes its place.
#[derive(Debug, Clone, PartialEq)]
pub struct Said {
    pub lines: Vec<String>,
    /// The check the words are about, as the first read of the lab after it shows it:
    /// none until then, and a check that never ran shows the one before it.
    about: Option<Option<Time>>,
}

impl Said {
    pub fn new(lines: Vec<String>) -> Said {
        Said { lines, about: None }
    }

    /// A read of the lab, begun after the check ended, shows the kept check of `at`.
    /// Says whether the words stay.
    pub fn read(&mut self, at: Option<Time>) -> bool {
        match self.about {
            None => {
                self.about = Some(at);
                true
            }
            Some(about) => about == at,
        }
    }
}

/// How the check stands in the record, in opsi's terms: recorded, recorded as assisted
/// work, or why not.
fn recorded_words(check: &LastCheck) -> &'static str {
    match (check.recorded, check.assisted, check.unrecorded) {
        (true, false, _) => "Recorded",
        (true, true, _) => "Recorded as assisted work",
        (false, _, Some(Unrecorded::Tutor)) => {
            "Not recorded: your tutor records your practice and labs, since only it knows \
             whether it helped. Tell it what you did."
        }
        (false, _, Some(Unrecorded::NoRecord)) => {
            "Not recorded: this check was run without recording."
        }
        (false, _, Some(Unrecorded::Refused)) => "Not recorded: the record was refused.",
        (false, _, Some(Unrecorded::Failed)) => "Not recorded: the record could not be written.",
        (false, _, Some(Unrecorded::CouldNotRun)) => "Not recorded: the checker did not run.",
        (false, _, Some(Unrecorded::Other) | None) => "Not recorded",
    }
}

/// What the drawer shows of `lab` at `now`.
pub fn lab_card(lab: &Lab, now: DateTime<Local>) -> LabCard {
    let task = lab.task.as_deref().map(split_title);
    let title = task
        .as_ref()
        .and_then(|(title, _)| title.clone())
        .unwrap_or_else(|| lab.title.clone());
    let task = task
        .map(|(_, body)| body)
        .filter(|body| !body.trim().is_empty());
    let missing = lab.waiting().or_else(|| {
        task.is_none()
            .then(|| "No task yet: the builder writes it in the lab folder.".to_string())
    });
    let last = lab.last_check.as_ref().map(|check| CheckWords {
        passed: check.passed,
        verdict: if check.passed {
            "Passed"
        } else {
            "Not passed yet"
        },
        when: format!("checked {}", clock_words(check.at, now)),
        how: recorded_words(check),
        recorded: check.recorded,
        output: check.output.trim_end().to_string(),
    });
    LabCard {
        title,
        task,
        missing,
        folder: lab.exists,
        can_check: lab.can_check(),
        last,
        example: example(lab),
    }
}

/// The worked example's heading, from a first line `# heading`, and the rest of it as opsi
/// split it; from an opsi that splits nothing, the rest as prose.
fn example(lab: &Lab) -> Option<(Option<String>, Vec<TextBlock>)> {
    let mut split = match (&lab.example_blocks, &lab.example) {
        (Some(split), _) => split.clone(),
        (None, Some(text)) => vec![TextBlock::Prose { text: text.clone() }],
        (None, None) => return None,
    };
    let mut title = None;
    if let Some(TextBlock::Prose { text }) = split.first_mut() {
        let (heading, rest) = split_title(text);
        title = heading;
        *text = rest;
    }
    split.retain(|block| !matches!(block, TextBlock::Prose { text } if text.trim().is_empty()));
    (!split.is_empty()).then_some((title, split))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::fixtures::{at, now};

    fn lab(task: Option<&str>, example: Option<&str>, last: Option<LastCheck>) -> Lab {
        Lab {
            node: "go/g3.1".into(),
            title: "Errors as values".into(),
            folder: "/v/go/labs/g3.1".into(),
            exists: true,
            check: "code".into(),
            check_cmd: Some("go test ./...".into()),
            task: task.map(String::from),
            example: example.map(String::from),
            example_blocks: None,
            last_check: last,
            opsi_has_lab: None,
            opsi_can_check: None,
            opsi_waiting: None,
        }
    }

    #[test]
    fn the_drawer_folds_the_day_column_and_covers_the_thread_when_narrow() {
        let wide = layout(false, false);
        assert_eq!((wide.day_column, wide.drawer), (true, Placement::Closed));
        let open = layout(false, true);
        assert_eq!((open.day_column, open.drawer), (false, Placement::Beside));
        let narrow = layout(true, true);
        assert_eq!(
            (narrow.day_column, narrow.drawer),
            (false, Placement::Sheet)
        );
        assert!(!layout(true, false).day_column);
    }

    #[test]
    fn the_thread_is_covered_by_a_sheet_the_day_column_or_the_lab_over_it() {
        assert!(!covered(layout(false, false), false, false));
        assert!(
            covered(layout(false, false), true, false),
            "Subjects, Settings or a picture"
        );
        assert!(
            !covered(layout(false, false), false, true),
            "the day column beside it"
        );
        assert!(
            covered(layout(true, false), false, true),
            "the day column over it"
        );
        assert!(
            covered(layout(true, true), false, false),
            "the lab sheet over it"
        );
        assert!(
            !covered(layout(false, true), false, false),
            "the lab beside it"
        );
    }

    #[test]
    fn a_lab_card_takes_its_title_from_the_task_and_words_its_last_check() {
        let check = LastCheck {
            at: at("2026-11-24T19:22:00Z"),
            passed: false,
            exit: 1,
            output: "--- FAIL: TestMissingFile\n\n".into(),
            recorded: true,
            assisted: false,
            unrecorded: None,
        };
        let card = lab_card(
            &lab(
                Some("\n# Load the config\n\nMake `loadConfig` name the file.\n"),
                Some("# The caller's side\n\n```go\nif err != nil {}\n```\n"),
                Some(check.clone()),
            ),
            now(),
        );
        assert_eq!(card.title, "Load the config");
        assert_eq!(
            card.task.as_deref(),
            Some("Make `loadConfig` name the file.")
        );
        assert_eq!(card.missing, None);
        assert!(card.folder && card.can_check);
        let last = card.last.unwrap();
        assert_eq!(
            (last.verdict, last.how, last.output.as_str()),
            ("Not passed yet", "Recorded", "--- FAIL: TestMissingFile")
        );
        assert_eq!(last.when, "checked 19:22");
        let (title, body) = card.example.unwrap();
        assert_eq!(title.as_deref(), Some("The caller's side"));
        assert_eq!(
            body,
            [TextBlock::Prose {
                text: "```go\nif err != nil {}\n```".into()
            }],
            "an opsi that splits nothing"
        );
        let mut split = lab(None, Some("# The caller's side\n\n```go\nx\n```\n"), None);
        split.example_blocks = Some(vec![
            TextBlock::Prose {
                text: "# The caller's side".into(),
            },
            TextBlock::Code {
                info: "go".into(),
                text: "x".into(),
            },
        ]);
        let (title, body) = lab_card(&split, now()).example.unwrap();
        assert_eq!(title.as_deref(), Some("The caller's side"));
        assert_eq!(
            body,
            [TextBlock::Code {
                info: "go".into(),
                text: "x".into()
            }]
        );

        let helped = LastCheck {
            passed: true,
            assisted: true,
            ..check.clone()
        };
        let last = lab_card(&lab(None, None, Some(helped)), now())
            .last
            .unwrap();
        assert_eq!(
            (last.verdict, last.how),
            ("Passed", "Recorded as assisted work")
        );
        let unrecorded = LastCheck {
            recorded: false,
            ..check
        };
        let last = lab_card(&lab(None, None, Some(unrecorded)), now())
            .last
            .unwrap();
        assert_eq!(last.how, "Not recorded");
    }

    #[test]
    fn opsis_words_on_a_check_go_once_a_newer_check_shows() {
        let stopped = at("2026-11-24T19:00:00Z");
        let mut said = Said::new(vec!["The check was stopped".into()]);
        assert!(said.read(Some(stopped)), "the first read names the check");
        assert!(
            said.read(Some(stopped)),
            "and the words stay while it shows"
        );
        assert!(
            !said.read(Some(at("2026-11-24T19:05:00Z"))),
            "the tutor checked since"
        );

        let mut refused = Said::new(vec!["The record was refused".into()]);
        assert!(refused.read(None), "no check kept yet");
        assert!(!refused.read(Some(stopped)));
    }

    #[test]
    fn a_check_not_recorded_says_why_in_opsis_terms() {
        let check = LastCheck {
            at: at("2026-11-24T19:22:00Z"),
            passed: true,
            exit: 0,
            output: String::new(),
            recorded: false,
            assisted: false,
            unrecorded: Some(Unrecorded::Tutor),
        };
        assert_eq!(
            recorded_words(&check),
            "Not recorded: your tutor records your practice and labs, since only it knows \
             whether it helped. Tell it what you did."
        );
        let why = |unrecorded| {
            recorded_words(&LastCheck {
                unrecorded,
                ..check.clone()
            })
        };
        assert_eq!(
            why(Some(Unrecorded::Refused)),
            "Not recorded: the record was refused."
        );
        assert_eq!(
            why(Some(Unrecorded::Failed)),
            "Not recorded: the record could not be written."
        );
        assert_eq!(
            why(Some(Unrecorded::NoRecord)),
            "Not recorded: this check was run without recording."
        );
        assert_eq!(why(Some(Unrecorded::Other)), "Not recorded");
        assert_eq!(
            why(None),
            "Not recorded",
            "a check kept before opsi said why"
        );
        let recorded = LastCheck {
            recorded: true,
            unrecorded: None,
            ..check
        };
        assert_eq!(recorded_words(&recorded), "Recorded");
    }

    #[test]
    fn a_lab_says_what_it_still_waits_for() {
        let card = lab_card(&lab(Some("Write `loadConfig`."), None, None), now());
        assert_eq!(
            card.title, "Errors as values",
            "no heading: the lesson's title"
        );
        assert_eq!(card.task.as_deref(), Some("Write `loadConfig`."));
        assert_eq!(card.last, None);
        assert_eq!(card.example, None);

        let untasked = lab_card(&lab(Some("# Only a title\n"), None, None), now());
        assert_eq!(untasked.task, None);
        assert!(untasked.missing.unwrap().starts_with("No task yet"));

        let unbuilt = Lab {
            exists: false,
            ..lab(None, None, None)
        };
        let card = lab_card(&unbuilt, now());
        assert!(!card.folder && !card.can_check);
        assert!(card.missing.unwrap().starts_with("No lab yet"));

        let unchecked = Lab {
            check_cmd: None,
            ..lab(Some("Do it."), None, None)
        };
        let card = lab_card(&unchecked, now());
        assert!(!card.can_check && card.folder);
        assert!(card.missing.unwrap().contains("no check yet"));
    }
}
