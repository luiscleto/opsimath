//! The current time, which `OPSI_NOW` can pin for tests.

use anyhow::{Context, Result};
use chrono::{DateTime, FixedOffset, Local, SubsecRound};

pub type Time = DateTime<FixedOffset>;

pub fn now() -> Result<Time> {
    match std::env::var("OPSI_NOW") {
        Ok(text) => DateTime::parse_from_rfc3339(&text)
            .with_context(|| format!("OPSI_NOW is not an RFC 3339 time: {text}")),
        Err(_) => Ok(Local::now().fixed_offset().trunc_subsecs(0)),
    }
}
