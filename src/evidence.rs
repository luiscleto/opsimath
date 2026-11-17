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

/// Reads a log. A missing file is an empty log. A last line without its newline, as a
/// crash mid-write leaves, is ignored with a warning unless it holds a whole record.
pub fn read_log(path: &Path) -> Result<Vec<Record>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let (complete, tail) = split_tail(&text);
    let mut records = Vec::new();
    for (index, line) in complete.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record: Record = serde_json::from_str(line)
            .with_context(|| format!("{} line {}", path.display(), index + 1))?;
        records.push(record);
    }
    if let Some(tail) = tail {
        match serde_json::from_str(tail) {
            Ok(record) => records.push(record),
            Err(_) => eprintln!(
                "warning: {} ends in an unfinished last line, which is ignored",
                path.display()
            ),
        }
    }
    Ok(records)
}

/// The text up to its last newline, and what follows it when that is not empty.
fn split_tail(text: &str) -> (&str, Option<&str>) {
    let cut = text.rfind('\n').map_or(0, |index| index + 1);
    if cut == text.len() {
        (text, None)
    } else {
        (&text[..cut], Some(&text[cut..]))
    }
}

/// Appends one record as a single write. The caller holds the log lock. An unfinished last
/// line is removed first, and the returned note says so.
pub fn append(path: &Path, record: &Record) -> Result<Option<String>> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    let mut buffer = String::new();
    let mut note = None;
    let (complete, tail) = split_tail(&text);
    if let Some(tail) = tail {
        if serde_json::from_str::<Record>(tail).is_ok() {
            buffer.push('\n');
        } else {
            file.set_len(complete.len() as u64)
                .with_context(|| format!("truncating {}", path.display()))?;
            note = Some(format!(
                "removed the unfinished last line of {}",
                path.display()
            ));
        }
    }
    buffer.push_str(&serde_json::to_string(record)?);
    buffer.push('\n');
    file.write_all(buffer.as_bytes())
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(note)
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
    fn an_unfinished_last_line_is_dropped_unless_it_is_a_whole_record() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        let good = r#"{"ts":"2026-11-14T19:02:11+00:00","node":"a","kind":"lesson","grader":"tutor","session":"s"}"#;
        std::fs::write(&path, format!("{good}\n{{\"ts\":")).unwrap();
        assert_eq!(read_log(&path).unwrap().len(), 1);
        let record = read_log(&path).unwrap().remove(0);
        let note = append(&path, &record).unwrap();
        assert!(note.unwrap().contains("removed the unfinished last line"));
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            format!("{good}\n{}\n", serde_json::to_string(&record).unwrap())
        );

        std::fs::write(&path, good).unwrap();
        assert_eq!(read_log(&path).unwrap().len(), 1);
        assert_eq!(append(&path, &record).unwrap(), None);
        assert_eq!(read_log(&path).unwrap().len(), 2);
    }

    #[test]
    fn pass_and_fail_are_grades() {
        assert_eq!(Grade::parse("pass").unwrap(), Grade::Good);
        assert_eq!(Grade::parse("fail").unwrap(), Grade::Again);
        assert!(!Grade::Again.passes());
        assert!(Grade::Hard.passes());
    }
}
