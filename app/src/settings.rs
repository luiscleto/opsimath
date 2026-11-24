//! What the app remembers between runs, each in a small file of its own in the user's
//! config folder: the theme, the widths of the day column and the lab drawer, whether it
//! notifies, and the vault it last opened.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context as _, Result};

/// The day column's width when nothing is remembered, and how far it may be dragged.
pub const DAY_WIDTH: f32 = 272.;
pub const DAY_NARROWEST: f32 = 220.;
pub const DAY_WIDEST: f32 = 440.;
/// The lab drawer's, the same way.
pub const LAB_WIDTH: f32 = 392.;
pub const LAB_NARROWEST: f32 = 320.;
pub const LAB_WIDEST: f32 = 620.;

/// The folder settings live in.
fn folder() -> Option<PathBuf> {
    settings_folder(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        std::env::var_os("APPDATA"),
    )
    .map(|folder| folder.join("opsimath"))
}

/// Where per-user settings live: XDG's config folder, else `~/.config`, else Windows'
/// roaming application data.
fn settings_folder(
    xdg: Option<OsString>,
    home: Option<OsString>,
    appdata: Option<OsString>,
) -> Option<PathBuf> {
    let set = |value: Option<OsString>| value.filter(|v| !v.is_empty()).map(PathBuf::from);
    set(xdg)
        .or_else(|| set(home).map(|home| home.join(".config")))
        .or_else(|| set(appdata))
}

/// A setting's text without its line break, or none when it was never written or cannot
/// be read. Spaces stay: a vault's folder may end in one.
pub fn read(name: &str) -> Option<String> {
    read_in(&folder()?, name)
}

fn read_in(folder: &Path, name: &str) -> Option<String> {
    fs::read_to_string(folder.join(name))
        .ok()
        .map(|text| text.trim_end_matches(['\n', '\r']).to_string())
}

/// The newest ticket handed out for each setting.
static TICKETS: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
/// Held while a setting is written, so writes of one setting land in ticket order.
static WRITING: Mutex<()> = Mutex::new(());
/// Names each temporary file apart from another written at the same moment.
static TEMPORARY: AtomicU64 = AtomicU64::new(0);

/// A place in line for writing `name`: take it when the value is chosen, then write
/// with it from the background. A write whose ticket is no longer the newest is skipped,
/// so an older value never lands after a newer one.
pub fn ticket(name: &str) -> u64 {
    let mut tickets = TICKETS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let entry = tickets
        .get_or_insert_with(HashMap::new)
        .entry(name.to_string())
        .or_insert(0);
    *entry += 1;
    *entry
}

/// Writes `value` for `name` if `ticket` is still the newest, and says whether it did.
pub fn write(name: &str, value: &str, ticket: u64) -> Result<bool> {
    let folder = folder().context("no folder for settings: HOME is not set")?;
    write_in(&folder, name, value, ticket)
}

fn write_in(folder: &Path, name: &str, value: &str, ticket: u64) -> Result<bool> {
    let _writing = WRITING
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let newest = TICKETS
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .as_ref()
        .and_then(|tickets| tickets.get(name).copied());
    if newest.is_some_and(|newest| newest != ticket) {
        return Ok(false);
    }
    fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
    let path = folder.join(name);
    // Written beside it and moved into place, so a reader never sees half a value.
    let temporary = folder.join(format!(
        ".{name}.{}-{}",
        std::process::id(),
        TEMPORARY.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&temporary, format!("{value}\n"))
        .with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, &path).with_context(|| format!("writing {}", path.display()))?;
    Ok(true)
}

/// Whether the app notifies when a session starts to wait for the learner: on unless the
/// learner turned it off.
pub fn remembered_notifications() -> bool {
    notifications_from(read("notifications").as_deref())
}

fn notifications_from(text: Option<&str>) -> bool {
    text.map(str::trim) != Some("off")
}

/// The word kept for the notifications setting.
pub fn notifications_word(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The vault the app last opened.
pub fn remembered_vault() -> Option<PathBuf> {
    read("vault")
        .filter(|text| !text.is_empty())
        .map(PathBuf::from)
}

/// How wide the learner made the day column and the lab drawer, carried from one vault
/// to the next.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Widths {
    pub day: f32,
    pub lab: f32,
}

pub fn remembered_widths() -> Widths {
    Widths {
        day: remembered_day_width(),
        lab: remembered_lab_width(),
    }
}

/// A day column width the learner dragged to, kept within its limits.
pub fn day_width(width: f32) -> f32 {
    width.clamp(DAY_NARROWEST, DAY_WIDEST)
}

/// The remembered day column width, or the usual one.
fn remembered_day_width() -> f32 {
    width_from(read("day-width").as_deref(), DAY_WIDTH, day_width)
}

/// A lab drawer width the learner dragged to, kept within its limits.
pub fn lab_width(width: f32) -> f32 {
    width.clamp(LAB_NARROWEST, LAB_WIDEST)
}

/// The remembered lab drawer width, or the usual one.
fn remembered_lab_width() -> f32 {
    width_from(read("lab-width").as_deref(), LAB_WIDTH, lab_width)
}

/// A width read back: within the limits `within` keeps, or `usual` for anything not a
/// number.
fn width_from(text: Option<&str>, usual: f32, within: fn(f32) -> f32) -> f32 {
    text.and_then(|text| text.trim().parse::<f32>().ok())
        .filter(|width| width.is_finite())
        .map_or(usual, within)
}

#[cfg(test)]
mod tests {
    use super::{
        DAY_NARROWEST, DAY_WIDEST, DAY_WIDTH, LAB_NARROWEST, LAB_WIDEST, LAB_WIDTH, day_width,
        lab_width, notifications_from, notifications_word, read_in, settings_folder, ticket,
        width_from, write_in,
    };
    use std::ffi::OsString;
    use std::path::PathBuf;

    #[test]
    fn settings_go_to_the_config_folder_the_system_names() {
        let some = |text: &str| Some(OsString::from(text));
        assert_eq!(
            settings_folder(some("/x"), some("/home/a"), None),
            Some(PathBuf::from("/x"))
        );
        assert_eq!(
            settings_folder(some(""), some("/home/a"), None),
            Some(PathBuf::from("/home/a/.config"))
        );
        assert_eq!(
            settings_folder(None, None, some("C:\\AppData")),
            Some(PathBuf::from("C:\\AppData"))
        );
        assert_eq!(settings_folder(None, None, None), None);
    }

    #[test]
    fn the_day_column_stays_within_its_limits() {
        assert_eq!(day_width(300.), 300.);
        assert_eq!(day_width(40.), DAY_NARROWEST);
        assert_eq!(day_width(2000.), DAY_WIDEST);
        let day = |text| width_from(text, DAY_WIDTH, day_width);
        assert_eq!(day(Some("330\n")), 330.);
        for odd in ["NaN", "inf", "-inf", "wide", ""] {
            assert_eq!(day(Some(odd)), DAY_WIDTH, "{odd}");
        }
        assert_eq!(day(Some("-50")), DAY_NARROWEST);
        assert_eq!(day(None), DAY_WIDTH);
    }

    #[test]
    fn notifications_are_on_until_turned_off() {
        assert!(notifications_from(None));
        assert!(notifications_from(Some("on")));
        assert!(notifications_from(Some("garbled")));
        assert!(!notifications_from(Some("off\n")));
        assert!(!notifications_from(Some(notifications_word(false))));
        assert!(notifications_from(Some(notifications_word(true))));
    }

    #[test]
    fn the_lab_drawer_stays_within_its_limits() {
        assert_eq!(lab_width(400.), 400.);
        assert_eq!(lab_width(100.), LAB_NARROWEST);
        assert_eq!(lab_width(5000.), LAB_WIDEST);
        let lab = |text| width_from(text, LAB_WIDTH, lab_width);
        assert_eq!(lab(Some("450")), 450.);
        assert_eq!(lab(Some("wide")), LAB_WIDTH);
        assert_eq!(lab(Some("9000")), LAB_WIDEST);
    }

    #[test]
    fn a_setting_reads_back_as_written_and_only_the_newest_write_lands() {
        let folder = std::env::temp_dir().join(format!("opsimath-settings-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let name = "vault-test";
        let first = ticket(name);
        let second = ticket(name);
        assert!(write_in(&folder, name, "/home/a/My studies ", second).unwrap());
        assert!(
            !write_in(&folder, name, "/home/a/old", first).unwrap(),
            "an older choice written last is skipped"
        );
        assert_eq!(
            read_in(&folder, name).as_deref(),
            Some("/home/a/My studies "),
            "a folder's trailing space stays"
        );
        assert_eq!(read_in(&folder, "never-written"), None);
        let left: Vec<_> = std::fs::read_dir(&folder).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "no temporary file stays behind");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
