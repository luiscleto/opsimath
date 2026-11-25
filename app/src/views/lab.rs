//! `opsi lab` and `check`: a lesson's lab, its last check, and why one was not recorded.

use std::path::PathBuf;

use serde::Deserialize;

use super::{TextBlock, Time};

/// A lesson's lab, from `opsi lab --json`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Lab {
    /// The lesson, as `topic/node`.
    pub node: String,
    pub title: String,
    pub folder: PathBuf,
    /// The builder has made the folder.
    pub exists: bool,
    /// How the lesson is checked: `question` for one with no lab.
    pub check: String,
    #[serde(default)]
    pub check_cmd: Option<String>,
    /// The task, the folder's `README.md`, in Markdown.
    #[serde(default)]
    pub task: Option<String>,
    /// The worked example, the folder's `example.md`, in Markdown.
    #[serde(default)]
    pub example: Option<String>,
    /// The worked example as opsi splits it; none from an opsi too old to.
    #[serde(default)]
    pub example_blocks: Option<Vec<TextBlock>>,
    #[serde(default)]
    pub last_check: Option<LastCheck>,
    /// opsi's word on whether the lesson has a lab, whether `opsi check` would run its
    /// checker now, and why the lab cannot be worked or checked yet. An opsi from before
    /// them gives none, and the app works them out as that opsi did.
    #[serde(default, rename = "has_lab")]
    pub opsi_has_lab: Option<bool>,
    #[serde(default, rename = "can_check")]
    pub opsi_can_check: Option<bool>,
    #[serde(default, rename = "waiting")]
    pub opsi_waiting: Option<String>,
}

impl Lab {
    pub fn has_lab(&self) -> bool {
        self.opsi_has_lab
            .unwrap_or(self.check != "question" || self.check_cmd.is_some() || self.exists)
    }

    pub fn can_check(&self) -> bool {
        self.opsi_can_check
            .unwrap_or(self.exists && self.check_cmd.is_some())
    }

    pub fn waiting(&self) -> Option<String> {
        if self.opsi_has_lab.is_some() {
            return self.opsi_waiting.clone();
        }
        if !self.exists {
            Some("No lab yet: the builder creates its folder.".to_string())
        } else if self.check_cmd.is_none() && self.check != "question" {
            Some("This lab has no check yet: the builder sets one.".to_string())
        } else {
            None
        }
    }
}

/// The last `opsi check` of a lesson, which opsi keeps outside the evidence.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct LastCheck {
    pub at: Time,
    pub passed: bool,
    pub exit: i32,
    /// The end of what the checker printed.
    pub output: String,
    /// It was logged as a lab record.
    pub recorded: bool,
    pub assisted: bool,
    /// Why it was not logged, where opsi says.
    #[serde(default)]
    pub unrecorded: Option<Unrecorded>,
}

/// Why an `opsi check` recorded nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unrecorded {
    /// Run with `--no-record`.
    NoRecord,
    /// A tutor is open for the lesson and records its practice and labs, since only it
    /// knows whether it helped.
    Tutor,
    /// The record was refused after the checker ran.
    Refused,
    /// Writing the record failed.
    Failed,
    /// The checker could not run, or opsi stopped before it ran.
    CouldNotRun,
    /// A reason this app does not know, from a newer opsi.
    #[serde(other)]
    Other,
}

/// What `opsi check --json` answers. The checker's output is not in it; `opsi lab` keeps
/// it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CheckRun {
    pub node: String,
    /// The checker ran to its end.
    pub ran: bool,
    pub passed: bool,
    pub recorded: bool,
    #[serde(default)]
    pub unrecorded: Option<Unrecorded>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    /// What stopped the check or its record, in opsi's words.
    #[serde(default)]
    pub error: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::parse;

    #[test]
    fn whether_a_lab_is_there_and_can_be_checked_comes_from_opsi() {
        let said: Lab = parse(
            "lab",
            r#"{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":false,
                "check":"code","check_cmd":"go test","has_lab":false,"can_check":false,
                "waiting":"No lab yet: the builder creates its folder.","a_later_field":[1]}"#,
        )
        .unwrap();
        assert!(
            !said.has_lab(),
            "opsi's word, over what the app would work out"
        );
        assert!(!said.can_check());
        assert_eq!(
            said.waiting().as_deref(),
            Some("No lab yet: the builder creates its folder.")
        );
        let ready: Lab = parse(
            "lab",
            r#"{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":true,
                "check":"question","check_cmd":null,"has_lab":true,"can_check":true,"waiting":null}"#,
        )
        .unwrap();
        assert!(ready.has_lab() && ready.can_check());
        assert_eq!(ready.waiting(), None);

        let questions_with_a_folder: Lab = parse(
            "lab",
            r#"{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":true,
                "check":"question","check_cmd":null}"#,
        )
        .unwrap();
        assert!(questions_with_a_folder.has_lab(), "an older opsi: its rule");
        assert!(!questions_with_a_folder.can_check());
        assert_eq!(
            questions_with_a_folder.waiting(),
            None,
            "questions check it; no checker is missing"
        );
        let unbuilt = Lab {
            exists: false,
            check: "code".into(),
            ..questions_with_a_folder.clone()
        };
        assert_eq!(
            unbuilt.waiting().as_deref(),
            Some("No lab yet: the builder creates its folder.")
        );
        let unchecked = Lab {
            check: "code".into(),
            ..questions_with_a_folder
        };
        assert!(unchecked.waiting().unwrap().contains("no check yet"));
    }

    #[test]
    fn a_lab_reads_with_its_last_check_and_a_lesson_of_questions_has_none() {
        let lab: Lab = parse(
            "lab",
            r##"{"node":"go/g3.1","title":"Errors as values","folder":"/v/go/labs/g3.1","exists":true,
                "check":"code","check_cmd":"go test ./...","task":"# Load the config\n","example":null,
                "last_check":{"at":"2026-11-24T19:22:00+01:00","passed":false,"exit":1,
                "output":"--- FAIL: TestMissingFile\n","recorded":true,"assisted":false}}"##,
        )
        .unwrap();
        assert!(lab.has_lab());
        let check = lab.last_check.unwrap();
        assert!(!check.passed && check.recorded);
        assert_eq!(check.exit, 1);
        assert_eq!(check.unrecorded, None, "a check kept before opsi said why");

        let held: LastCheck = parse(
            "lab",
            r#"{"at":"2026-11-24T18:15:19Z","passed":false,"exit":101,"output":"","recorded":false,
                "assisted":false,"unrecorded":"tutor"}"#,
        )
        .unwrap();
        assert_eq!(held.unrecorded, Some(Unrecorded::Tutor));
        let newer: LastCheck = parse(
            "lab",
            r#"{"at":"2026-11-24T18:15:19Z","passed":false,"exit":101,"output":"","recorded":false,
                "assisted":false,"unrecorded":"later_reason","by":"someone"}"#,
        )
        .unwrap();
        assert_eq!(newer.unrecorded, Some(Unrecorded::Other));

        let run: CheckRun = parse(
            "check",
            r#"{"node":"rust/r9.2","ran":true,"exit":101,"passed":false,"recorded":false,
                "unrecorded":"tutor","tutor":"opsi-tutor-rust","assisted":false,"outcome":null,
                "notes":[],"warnings":[],"error":null,"a_field_from_later":1}"#,
        )
        .unwrap();
        assert!(run.ran && !run.recorded);
        assert_eq!(run.unrecorded, Some(Unrecorded::Tutor));

        let none: Lab = parse(
            "lab",
            r#"{"node":"go/g3.2","title":"Wrapping","folder":"/v/go/labs/g3.2","exists":false,
                "check":"question","check_cmd":null,"task":null,"example":null,"last_check":null}"#,
        )
        .unwrap();
        assert!(!none.has_lab());
        let unbuilt = Lab {
            check: "code".into(),
            ..none.clone()
        };
        assert!(unbuilt.has_lab(), "the builder has not made it yet");
        let folder = Lab {
            exists: true,
            ..none
        };
        assert!(folder.has_lab());
    }
}
