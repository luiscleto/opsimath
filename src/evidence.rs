//! Evidence records and the append-only `log.jsonl` that holds them.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::clock::Time;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub ts: Time,
    pub node: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<Grade>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    #[serde(default)]
    pub assisted: bool,
    pub grader: Grader,
    pub session: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Diagnostic,
    Lesson,
    Practice,
    Lab,
    Review,
    Gate,
    Teach,
    Override,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Grade {
    Again,
    Hard,
    Good,
    Easy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Grader {
    Machine,
    Examiner,
    Tutor,
    Learner,
}

impl Kind {
    pub fn parse(text: &str) -> Result<Kind> {
        let kind = match text {
            "diagnostic" => Kind::Diagnostic,
            "lesson" => Kind::Lesson,
            "practice" => Kind::Practice,
            "lab" => Kind::Lab,
            "review" => Kind::Review,
            "gate" => Kind::Gate,
            "teach" => Kind::Teach,
            "override" => Kind::Override,
            _ => bail!(
                "unknown kind {text:?}; use diagnostic, lesson, practice, lab, review, gate, teach or override"
            ),
        };
        Ok(kind)
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Diagnostic => "diagnostic",
            Kind::Lesson => "lesson",
            Kind::Practice => "practice",
            Kind::Lab => "lab",
            Kind::Review => "review",
            Kind::Gate => "gate",
            Kind::Teach => "teach",
            Kind::Override => "override",
        }
    }

    /// Kinds that examine retention and so must come from someone other than the tutor.
    pub fn is_exam(self) -> bool {
        matches!(self, Kind::Review | Kind::Gate | Kind::Teach)
    }
}

impl Grade {
    pub fn parse(text: &str) -> Result<Grade> {
        let grade = match text {
            "again" | "fail" => Grade::Again,
            "hard" => Grade::Hard,
            "good" | "pass" => Grade::Good,
            "easy" => Grade::Easy,
            _ => bail!("unknown grade {text:?}; use again, hard, good, easy, pass or fail"),
        };
        Ok(grade)
    }

    pub fn name(self) -> &'static str {
        match self {
            Grade::Again => "again",
            Grade::Hard => "hard",
            Grade::Good => "good",
            Grade::Easy => "easy",
        }
    }

    pub fn passes(self) -> bool {
        self != Grade::Again
    }
}

impl Grader {
    pub fn parse(text: &str) -> Result<Grader> {
        let grader = match text {
            "machine" => Grader::Machine,
            "examiner" => Grader::Examiner,
            "tutor" => Grader::Tutor,
            "learner" => Grader::Learner,
            _ => bail!("unknown grader {text:?}; use machine, examiner, tutor or learner"),
        };
        Ok(grader)
    }

    pub fn name(self) -> &'static str {
        match self {
            Grader::Machine => "machine",
            Grader::Examiner => "examiner",
            Grader::Tutor => "tutor",
            Grader::Learner => "learner",
        }
    }
}

impl Record {
    pub fn passed(&self) -> bool {
        match self.grade {
            Some(grade) => grade.passes(),
            None => false,
        }
    }
}

/// Reads a log. A missing file is an empty log.
pub fn read_log(path: &Path) -> Result<Vec<Record>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let mut records = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record: Record = serde_json::from_str(line)
            .with_context(|| format!("{} line {}", path.display(), index + 1))?;
        records.push(record);
    }
    Ok(records)
}

pub fn append(path: &Path, record: &Record) -> Result<()> {
    let line = serde_json::to_string(record)?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    writeln!(file, "{line}").with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_documented_line_parses() {
        let line = r#"{"ts":"2026-11-14T19:02:11+00:00","node":"r1.3","kind":"review","grade":"good","assisted":false,"grader":"examiner","session":"t3a","role":"examiner","question":"why does this not compile ...","note":"slow but correct"}"#;
        let record: Record = serde_json::from_str(line).unwrap();
        assert_eq!(record.kind, Kind::Review);
        assert!(record.passed());
        let written = serde_json::to_string(&record).unwrap();
        assert_eq!(serde_json::from_str::<Record>(&written).unwrap(), record);
    }

    #[test]
    fn a_bad_line_names_file_and_line() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        let good = r#"{"ts":"2026-11-14T19:02:11+00:00","node":"a","kind":"lesson","grader":"tutor","session":"s"}"#;
        std::fs::write(&path, format!("{good}\n{{oops\n")).unwrap();
        let err = read_log(&path).unwrap_err();
        assert!(format!("{err:#}").contains("log.jsonl line 2"));
    }

    #[test]
    fn pass_and_fail_are_grades() {
        assert_eq!(Grade::parse("pass").unwrap(), Grade::Good);
        assert_eq!(Grade::parse("fail").unwrap(), Grade::Again);
        assert!(!Grade::Again.passes());
        assert!(Grade::Hard.passes());
    }
}
