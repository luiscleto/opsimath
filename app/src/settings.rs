//! What the app remembers between runs, each in a small file of its own in the user's
//! config folder: the theme, the day column's width and the vault it last opened.

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context as _, Result};

/// The day column's width when nothing is remembered, and how far it may be dragged.
pub const DAY_WIDTH: f32 = 272.;
pub const DAY_NARROWEST: f32 = 220.;
pub const DAY_WIDEST: f32 = 440.;

/// The file a setting lives in.
fn file(name: &str) -> Option<PathBuf> {
    let folder = settings_folder(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        std::env::var_os("APPDATA"),
    )?;
    Some(folder.join("opsimath").join(name))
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

/// A setting's text, or none when it was never written or cannot be read.
pub fn read(name: &str) -> Option<String> {
    file(name)
        .and_then(|path| fs::read_to_string(path).ok())
        .map(|text| text.trim().to_string())
}

pub fn write(name: &str, value: &str) -> Result<()> {
    let path = file(name).context("no folder for settings: HOME is not set")?;
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
    }
    fs::write(&path, format!("{value}\n")).with_context(|| format!("writing {}", path.display()))
}

/// The vault the app last opened.
pub fn remembered_vault() -> Option<PathBuf> {
    read("vault")
        .filter(|text| !text.is_empty())
        .map(PathBuf::from)
}

/// A day column width the learner dragged to, kept within its limits.
pub fn day_width(width: f32) -> f32 {
    width.clamp(DAY_NARROWEST, DAY_WIDEST)
}

/// The remembered day column width, or the usual one.
pub fn remembered_day_width() -> f32 {
    read("day-width")
        .and_then(|text| text.parse::<f32>().ok())
        .filter(|width| width.is_finite())
        .map_or(DAY_WIDTH, day_width)
}

#[cfg(test)]
mod tests {
    use super::{DAY_NARROWEST, DAY_WIDEST, day_width, settings_folder};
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
    }
}
