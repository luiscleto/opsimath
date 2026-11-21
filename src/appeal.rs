//! Appeals against the grade of an exam, review or teach-back, and the dean's rulings on
//! them. Both are lines of the topic's log; a ruling amends how the appealed record counts
//! and never rewrites it.

use std::borrow::Cow;

use crate::clock::Time;
use crate::evidence::{Grade, Kind, Record, Ruling};

/// One appeal, with the record it contests and the ruling on it, if there is one yet.
#[derive(Debug, Clone, Copy)]
pub struct Appeal<'a> {
    pub filed: &'a Record,
    pub of: &'a Record,
    pub ruling: Option<&'a Record>,
}

impl Appeal<'_> {
    pub fn outcome(&self) -> Option<Ruling> {
        self.ruling.and_then(|ruling| ruling.ruling)
    }

    pub fn is_open(&self) -> bool {
        self.ruling.is_none()
    }
}

/// Whether `record` is the exam, review or teach-back that a line naming `node` and
/// `of` concerns.
fn concerns(record: &Record, node: &str, of: Option<Time>) -> bool {
    record.kind.is_exam() && record.node == node && Some(record.ts) == of
}

/// Every appeal in one topic's records, in log order. An appeal whose record is gone from
/// the log is left out.
pub fn appeals(records: &[Record]) -> Vec<Appeal<'_>> {
    let mut found = Vec::new();
    for filed in records.iter().filter(|record| record.kind == Kind::Appeal) {
        let Some(of) = records
            .iter()
            .find(|record| concerns(record, &filed.node, filed.of))
        else {
            continue;
        };
        let ruling = records.iter().find(|record| {
            record.kind == Kind::Ruling && record.node == filed.node && record.of == filed.of
        });
        found.push(Appeal { filed, of, ruling });
    }
    found
}

/// The appeal of `record`, if it was appealed.
pub fn of_record<'a>(records: &'a [Record], record: &Record) -> Option<Appeal<'a>> {
    appeals(records)
        .into_iter()
        .find(|appeal| appeal.of == record)
}

/// The open appeal on `node`, if there is one.
pub fn open_on<'a>(records: &'a [Record], node: &str) -> Option<Appeal<'a>> {
    appeals(records)
        .into_iter()
        .find(|appeal| appeal.filed.node == node && appeal.is_open())
}

/// The node's most recent exam, review or teach-back record: the one an appeal contests.
pub fn latest_exam<'a>(records: &'a [Record], node: &str) -> Option<&'a Record> {
    records
        .iter()
        .filter(|record| record.kind.is_exam() && record.node == node)
        .max_by_key(|record| record.ts)
}

/// Why a result cannot be appealed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Bar {
    /// A later exam, review or teach-back of the lesson came after it.
    NotLatest,
    /// It passed. Only a result that did not pass can be appealed.
    Passed,
    /// It was appealed already: still open, or ruled on.
    Appealed(Option<Ruling>),
}

/// What keeps `record` from being appealed, or None when it can be: it is the lesson's
/// latest exam, review or teach-back, it did not pass, and it has not been appealed.
pub fn bar(records: &[Record], record: &Record) -> Option<Bar> {
    if latest_exam(records, &record.node) != Some(record) {
        return Some(Bar::NotLatest);
    }
    if record.passed() {
        return Some(Bar::Passed);
    }
    of_record(records, record).map(|appeal| Bar::Appealed(appeal.outcome()))
}

/// How `record` counts once rulings are applied: None when it was set aside, a pass at
/// its own time when it was regraded, and as recorded otherwise, an open appeal included.
pub fn as_counted<'a>(
    record: &'a Record,
    rulings: &[(&str, Time, Ruling)],
) -> Option<Cow<'a, Record>> {
    let ruling = rulings
        .iter()
        .find(|(node, ts, _)| record.kind.is_exam() && *node == record.node && *ts == record.ts)
        .map(|(_, _, ruling)| *ruling);
    match ruling {
        Some(Ruling::SetAside) => None,
        Some(Ruling::Regraded) => {
            let mut regraded = record.clone();
            regraded.grade = Some(Grade::Good);
            Some(Cow::Owned(regraded))
        }
        _ => Some(Cow::Borrowed(record)),
    }
}

/// Each ruled record of a topic as (node, time, ruling).
pub fn rulings(records: &[Record]) -> Vec<(&str, Time, Ruling)> {
    let mut ruled = Vec::new();
    for appeal in appeals(records) {
        if let Some(outcome) = appeal.outcome() {
            ruled.push((appeal.of.node.as_str(), appeal.of.ts, outcome));
        }
    }
    ruled
}
