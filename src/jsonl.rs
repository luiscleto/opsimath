//! Append-only files of one JSON record per line, such as the evidence and message logs.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;
use serde::de::DeserializeOwned;

/// Reads every record. A missing file holds none. A last line without its newline, as a
/// crash mid-write leaves, is ignored with a warning unless it holds a whole record or
/// only blanks; it may end inside a character.
pub fn read<T: DeserializeOwned>(path: &Path) -> Result<Vec<T>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    let (complete, tail) = split_tail(&bytes);
    let complete = text(complete, path)?;
    let mut records = Vec::new();
    for (index, line) in complete.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record = serde_json::from_str(line)
            .with_context(|| format!("{} line {}", path.display(), index + 1))?;
        records.push(record);
    }
    if let Some(tail) = tail.filter(|tail| !blank(tail)) {
        match whole::<T>(tail) {
            Some(record) => records.push(record),
            None => eprintln!(
                "warning: {} ends in an unfinished last line, which is ignored",
                path.display()
            ),
        }
    }
    Ok(records)
}

/// The bytes up to the last newline, and what follows it when that is not empty. The cut
/// comes before any decoding, since an unfinished line may end inside a character.
fn split_tail(bytes: &[u8]) -> (&[u8], Option<&[u8]>) {
    let cut = bytes
        .iter()
        .rposition(|byte| *byte == b'\n')
        .map_or(0, |index| index + 1);
    if cut == bytes.len() {
        (bytes, None)
    } else {
        (&bytes[..cut], Some(&bytes[cut..]))
    }
}

fn text<'a>(bytes: &'a [u8], path: &Path) -> Result<&'a str> {
    std::str::from_utf8(bytes).with_context(|| format!("reading {}", path.display()))
}

/// The record an unfinished last line holds, when it holds a whole one.
fn whole<T: DeserializeOwned>(tail: &[u8]) -> Option<T> {
    let tail = std::str::from_utf8(tail).ok()?;
    serde_json::from_str(tail).ok()
}

fn blank(tail: &[u8]) -> bool {
    tail.iter().all(u8::is_ascii_whitespace)
}

/// Appends one record as a single write. The caller holds the file's lock. An unfinished
/// last line is removed first, and the returned note says so.
pub fn append<T: Serialize + DeserializeOwned>(path: &Path, record: &T) -> Result<Option<String>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .with_context(|| format!("opening {}", path.display()))?;
    let mut buffer = String::new();
    let mut note = None;
    let (complete, tail) = split_tail(&bytes);
    if let Some(tail) = tail {
        if whole::<T>(tail).is_some() {
            buffer.push('\n');
        } else {
            file.set_len(complete.len() as u64)
                .with_context(|| format!("truncating {}", path.display()))?;
            if !blank(tail) {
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
