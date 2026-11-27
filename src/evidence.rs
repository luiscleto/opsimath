//! Evidence records and the append-only `log.jsonl` that holds them.

use std::path::Path;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::clock::Time;
use crate::jsonl;

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Record {
    pub ts: Time,
    /// Empty only on a strike, which concerns a session, not a node.
    #[serde(default, skip_serializing_if = "String::is_empty")]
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
    /// For an appeal or a ruling: the time of the exam, review or teach-back record of
    /// the same node that it concerns.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Time>,
    /// For a ruling: what the dean decided.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ruling: Option<Ruling>,
    /// For a strike: the session whose records in this log count for nothing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub struck: Option<String>,
    /// For a grade, placement or appeal from a session with the learner channel on: the id of
    /// the learner's message it rests on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// For a strike: when the struck run began. Without it, the strike takes every earlier
    /// record of the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Time>,
    /// For a strike: when the struck run ended, if it ended before the strike.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Time>,
    /// The start of the registered run that recorded it, which with `session` names the
    /// run, whatever the clock said. None for a session opsi did not start, and in logs
    /// written before records named their run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<Time>,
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
    /// The learner contests a grade. It changes nothing until the dean rules.
    Appeal,
    /// The dean's ruling on an appeal, which amends how the appealed record counts.
    Ruling,
    /// The dean strikes one session: none of its records in this log count.
    Strike,
}

/// What the dean decides on an appeal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Ruling {
    /// The grade stands.
    Upheld,
    /// The record counts as a pass (`good`), at its own time.
    Regraded,
    /// The record counts for nothing.
    SetAside,
}

impl Ruling {
    pub fn parse(text: &str) -> Result<Ruling> {
        let ruling = match text {
            "upheld" => Ruling::Upheld,
            "regraded" => Ruling::Regraded,
            "set-aside" => Ruling::SetAside,
            _ => bail!("unknown ruling {text:?}; use upheld, regraded or set-aside"),
        };
        Ok(ruling)
    }

    pub fn name(self) -> &'static str {
        match self {
            Ruling::Upheld => "upheld",
            Ruling::Regraded => "regraded",
            Ruling::SetAside => "set-aside",
        }
    }

    /// The ruling as the learner reads it.
    pub fn word(self) -> &'static str {
        match self {
            Ruling::SetAside => "set aside",
            ruling => ruling.name(),
        }
    }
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
    Dean,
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
            Kind::Appeal => "appeal",
            Kind::Ruling => "ruling",
            Kind::Strike => "strike",
        }
    }

    /// The kind as the learner reads it.
    pub fn word(self) -> &'static str {
        match self {
            Kind::Diagnostic => "placement check",
            Kind::Gate => "exam",
            Kind::Teach => "teach-back",
            kind => kind.name(),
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
            "dean" => Grader::Dean,
            "examiner" => Grader::Examiner,
            "tutor" => Grader::Tutor,
            "learner" => Grader::Learner,
            _ => bail!("unknown grader {text:?}; use machine, dean, examiner, tutor or learner"),
        };
        Ok(grader)
    }

    pub fn name(self) -> &'static str {
        match self {
            Grader::Machine => "machine",
            Grader::Dean => "dean",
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
    jsonl::read(path)
}

/// The records of a log that count: all but the strikes and the records each strike takes.
/// An appeal the dean ruled on stays with its ruling: the ruling is the dean's, and a strike
/// of the session that filed the appeal takes back only an appeal still open.
pub fn counted(log: &[Record]) -> Vec<Record> {
    log.iter()
        .filter(|record| {
            record.kind != Kind::Strike && (!is_struck(log, record) || ruled_on(log, record))
        })
        .cloned()
        .collect()
}

/// Whether the dean ruled on this appeal: a ruling on its result follows it in the log
/// before any later appeal of the same result, which that ruling would answer instead.
pub fn ruled_on(log: &[Record], appeal: &Record) -> bool {
    if appeal.kind != Kind::Appeal {
        return false;
    }
    let Some(at) = log.iter().position(|line| line == appeal) else {
        return false;
    };
    for later in &log[at + 1..] {
        if later.node != appeal.node || later.of != appeal.of {
            continue;
        }
        match later.kind {
            Kind::Ruling if !is_struck(log, later) => return true,
            Kind::Appeal => return false,
            _ => {}
        }
    }
    false
}

/// Whether a strike in `log` takes `record` out of what counts: a record of the struck
/// run. A record that names its run matches the strike's run start when the strike names
/// one, whatever the clock said; a strike from before strikes named a run takes every run
/// that began by its end. A record that names no run goes by time: from the start of the
/// struck run, when the strike names one, to the run's end or the strike.
pub fn is_struck(log: &[Record], record: &Record) -> bool {
    log.iter().any(|strike| {
        let end = strike.until.map_or(strike.ts, |until| until.min(strike.ts));
        strike.kind == Kind::Strike
            && strike.struck.as_deref() == Some(record.session.as_str())
            && match (record.run, strike.since) {
                (Some(run), Some(since)) => run == since,
                (Some(run), None) => run <= end,
                (None, _) => {
                    strike.since.is_none_or(|since| since <= record.ts) && record.ts <= end
                }
            }
    })
}

/// Appends one record as a single write. The caller holds the log lock. An unfinished last
/// line is removed first, and the returned note says so.
pub fn append(path: &Path, record: &Record) -> Result<Option<String>> {
    jsonl::append(path, record)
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
    fn a_last_line_cut_inside_a_character_is_unfinished() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.jsonl");
        let good = r#"{"ts":"2026-11-14T19:02:11+00:00","node":"a","kind":"lesson","grader":"tutor","session":"s","note":"a — b"}"#;
        let mut bytes = format!("{good}\n{{\"note\":\"foo ").into_bytes();
        bytes.extend_from_slice(&[0xE2, 0x80]);
        std::fs::write(&path, &bytes).unwrap();
        let records = read_log(&path).unwrap();
        assert_eq!(records.len(), 1);
        let note = append(&path, &records[0]).unwrap();
        assert!(note.unwrap().contains("removed the unfinished last line"));
        assert_eq!(read_log(&path).unwrap().len(), 2);

        let mut broken = good.as_bytes().to_vec();
        broken.insert(10, 0xFF);
        broken.push(b'\n');
        std::fs::write(&path, &broken).unwrap();
        assert!(
            read_log(&path).is_err(),
            "a whole line that is not text still fails"
        );
    }

    #[test]
    fn a_struck_appeal_stays_out_when_a_later_appeal_of_the_result_is_ruled() {
        let lines = [
            r#"{"ts":"2026-11-14T10:00:00Z","node":"a","kind":"gate","grade":"again","grader":"examiner","session":"e1"}"#,
            r#"{"ts":"2026-11-14T10:01:00Z","node":"a","kind":"appeal","grader":"learner","session":"t8","note":"struck","of":"2026-11-14T10:00:00Z"}"#,
            r#"{"ts":"2026-11-14T10:30:00Z","kind":"strike","grader":"dean","session":"d1","struck":"t8"}"#,
            r#"{"ts":"2026-11-14T10:40:00Z","node":"a","kind":"appeal","grader":"learner","session":"manual","note":"own","of":"2026-11-14T10:00:00Z"}"#,
            r#"{"ts":"2026-11-14T10:50:00Z","node":"a","kind":"ruling","grader":"dean","session":"d1","note":"fair","of":"2026-11-14T10:00:00Z","ruling":"upheld"}"#,
        ];
        let log: Vec<Record> = lines
            .iter()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let notes: Vec<Option<String>> = counted(&log)
            .into_iter()
            .filter(|record| record.kind == Kind::Appeal)
            .map(|record| record.note)
            .collect();
        assert_eq!(notes, vec![Some("own".to_string())]);
        // Ruled on before the strike, it stands.
        let mut ruled = log.clone();
        ruled.swap(2, 4);
        ruled.remove(3);
        assert!(
            counted(&ruled)
                .iter()
                .any(|record| record.note.as_deref() == Some("struck"))
        );
    }

    #[test]
    fn pass_and_fail_are_grades() {
        assert_eq!(Grade::parse("pass").unwrap(), Grade::Good);
        assert_eq!(Grade::parse("fail").unwrap(), Grade::Again);
        assert!(!Grade::Again.passes());
        assert!(Grade::Hard.passes());
    }
}
