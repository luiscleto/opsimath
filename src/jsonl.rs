//! Append-only files of one JSON record per line, such as the evidence and message logs.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Reads every record. A missing file holds none. A last line without its newline, as a
/// crash mid-write leaves, is ignored with a warning unless it holds a whole record or
/// only blanks.
pub fn read<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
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
        let record = serde_json::from_str(line)
            .with_context(|| format!("{} line {}", path.display(), index + 1))?;
        records.push(record);
    }
    if let Some(tail) = tail.filter(|tail| !tail.trim().is_empty()) {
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

/// Appends one record as a single write. The caller holds the file's lock. An unfinished
/// last line is removed first, and the returned note says so.
pub fn append<T: Serialize + DeserializeOwned>(path: &Path, record: &T) -> Result<Option<String>> {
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
        if serde_json::from_str::<T>(tail).is_ok() {
            buffer.push('\n');
        } else {
            file.set_len(complete.len() as u64)
                .with_context(|| format!("truncating {}", path.display()))?;
            if !tail.trim().is_empty() {
                note = Some(format!(
                    "removed the unfinished last line of {}",
                    path.display()
                ));
            }
        }
    }
    buffer.push_str(&serde_json::to_string(record)?);
    buffer.push('\n');
    file.write_all(buffer.as_bytes())
        .with_context(|| format!("writing {}", path.display()))?;
    Ok(note)
}
