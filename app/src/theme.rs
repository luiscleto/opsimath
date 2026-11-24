//! The app's colours and type. gpui-kit's components read its theme; the app's own
//! elements read the palette.

use std::borrow::Cow;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use anyhow::{Context as _, Result};
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, Window, WindowAppearance};

pub const SERIF: &str = "Source Serif 4";
pub const SANS: &str = "Geist";
pub const MONO: &str = "JetBrains Mono";

const FONTS: [&[u8]; 8] = [
    include_bytes!("../../third_party/source-serif-4/SourceSerif4-Regular.ttf"),
    include_bytes!("../../third_party/source-serif-4/SourceSerif4-Semibold.ttf"),
    include_bytes!("../../third_party/source-serif-4/SourceSerif4-It.ttf"),
    include_bytes!("../../third_party/geist/Geist-Regular.ttf"),
    include_bytes!("../../third_party/geist/Geist-Medium.ttf"),
    include_bytes!("../../third_party/geist/Geist-SemiBold.ttf"),
    include_bytes!("../../third_party/jetbrains-mono/JetBrainsMono-Regular.ttf"),
    include_bytes!("../../third_party/jetbrains-mono/JetBrainsMono-SemiBold.ttf"),
];

pub fn load(cx: &mut App) -> Result<()> {
    cx.text_system()
        .add_fonts(FONTS.iter().map(|font| Cow::Borrowed(*font)).collect())
        .context("registering the bundled fonts")?;
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(include_str!("theme.json"))
        .context("loading the colour themes")?;
    Ok(())
}

/// The learner's choice; the system's appearance until they switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    System,
    Light,
    Dark,
}

impl Choice {
    pub fn next(self) -> Choice {
        match self {
            Choice::System => Choice::Light,
            Choice::Light => Choice::Dark,
            Choice::Dark => Choice::System,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Choice::System => "Theme: as the system",
            Choice::Light => "Theme: light",
            Choice::Dark => "Theme: dark",
        }
    }

    fn word(self) -> &'static str {
        match self {
            Choice::System => "system",
            Choice::Light => "light",
            Choice::Dark => "dark",
        }
    }

    fn from_word(word: &str) -> Option<Choice> {
        [Choice::System, Choice::Light, Choice::Dark]
            .into_iter()
            .find(|choice| choice.word() == word.trim())
    }

    /// The choice saved by the last run, or the system's appearance.
    pub fn remembered() -> Choice {
        choice_file()
            .and_then(|path| fs::read_to_string(path).ok())
            .and_then(|word| Choice::from_word(&word))
            .unwrap_or(Choice::System)
    }

    pub fn remember(self) -> Result<()> {
        let path = choice_file().context("no folder for settings: HOME is not set")?;
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).with_context(|| format!("creating {}", folder.display()))?;
        }
        fs::write(&path, format!("{}\n", self.word()))
            .with_context(|| format!("writing {}", path.display()))
    }

    fn dark(self, appearance: WindowAppearance) -> bool {
        match self {
            Choice::System => matches!(
                appearance,
                WindowAppearance::Dark | WindowAppearance::VibrantDark
            ),
            Choice::Light => false,
            Choice::Dark => true,
        }
    }
}

fn choice_file() -> Option<PathBuf> {
    let folder = settings_folder(
        std::env::var_os("XDG_CONFIG_HOME"),
        std::env::var_os("HOME"),
        std::env::var_os("APPDATA"),
    )?;
    Some(folder.join("opsimath").join("theme"))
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

pub fn apply(choice: Choice, window: &mut Window, cx: &mut App) {
    let dark = choice.dark(window.appearance());
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::change(mode, Some(window), cx);
    let name = if dark {
        "Opsimath Dark"
    } else {
        "Opsimath Light"
    };
    if let Some(config) = ThemeRegistry::global(cx).themes().get(name).cloned() {
        Theme::global_mut(cx).apply_config(&config);
    }
    window.refresh();
}

/// The app's own colours.
#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub paper: Hsla,
    pub column: Hsla,
    pub raised: Hsla,
    pub sunk: Hsla,
    /// What a pointer over a row, chip or button fills it with. At least about 6 points of
    /// lightness (CIELAB L*) from every ground it sits on, the paper, the column, raised
    /// cards and the chips' track, since a laptop panel flattens anything subtler.
    pub hover: Hsla,
    /// A selected chip, tab or row, and one being pressed: further still from its ground.
    pub selected: Hsla,
    pub ink: Hsla,
    pub ink2: Hsla,
    pub muted: Hsla,
    pub faint: Hsla,
    pub rule: Hsla,
    pub rule2: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub code: Hsla,
    pub output: Hsla,
    pub shadow: Hsla,
    pub scrim: Hsla,
    pub selection: Hsla,
    /// Only on a passed mark.
    pub pass: Hsla,
    pub syntax: Syntax,
    pub room: Room,
}

/// Code colours.
#[derive(Debug, Clone, Copy)]
pub struct Syntax {
    pub keyword: Hsla,
    pub string: Hsla,
    pub kind: Hsla,
    pub number: Hsla,
    pub comment: Hsla,
    pub error: Hsla,
    pub help: Hsla,
}

/// The exam room: an ink ground in both themes, the question on a card.
#[derive(Debug, Clone, Copy)]
pub struct Room {
    pub ground: Hsla,
    pub band: Hsla,
    pub band_ink: Hsla,
    pub band_muted: Hsla,
    /// Text, fields and rules on the ground.
    pub ground_ink: Hsla,
    pub ground_muted: Hsla,
    pub ground_field: Hsla,
    pub ground_rule: Hsla,
    pub card: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub rule: Hsla,
    pub code: Hsla,
    /// The send button, and the soft fill behind code on the card.
    pub action: Hsla,
    pub action_ink: Hsla,
    pub soft: Hsla,
}

impl Palette {
    pub fn get(cx: &App) -> Palette {
        if gpui_kit::component::ActiveTheme::theme(cx).mode.is_dark() {
            Palette::DARK
        } else {
            Palette::LIGHT
        }
    }

    pub fn is_dark(cx: &App) -> bool {
        gpui_kit::component::ActiveTheme::theme(cx).mode.is_dark()
    }

    const LIGHT: Palette = Palette {
        paper: hex(0xF7F4EE),
        column: hex(0xEFEBE3),
        raised: hex(0xFFFFFF),
        sunk: hex(0xEDE8DF),
        hover: hex(0xDDD6CA),
        selected: hex(0xD3CABB),
        ink: hex(0x23201C),
        ink2: hex(0x4A453E),
        muted: hex(0x6F685D),
        faint: hex(0xA59D90),
        rule: hex(0xE0D9CD),
        rule2: hex(0xCFC6B8),
        accent: hex(0xB4561C),
        accent_soft: hex(0xF6E6D8),
        code: hex(0xF0EBE2),
        output: hex(0xE9E3D8),
        shadow: hex_alpha(0x281E0F14),
        scrim: hex_alpha(0x23201C52),
        selection: hex(0xE8C9A8),
        pass: hex(0x3D7650),
        syntax: Syntax {
            keyword: hex(0x2C5C8F),
            string: hex(0x5B7A27),
            kind: hex(0x8F5B17),
            number: hex(0xA14B2A),
            comment: hex(0x8C8578),
            error: hex(0xA83A26),
            help: hex(0x2C6E62),
        },
        room: Room {
            ground: hex(0x1C2640),
            band: hex(0x141B2E),
            band_ink: hex(0xE4E9F3),
            band_muted: hex(0x9DA9C2),
            ground_ink: hex(0xE6EAF3),
            ground_muted: hex(0xA3AEC6),
            ground_field: hex(0x26304C),
            ground_rule: hex(0x36415F),
            card: hex(0xFBF9F4),
            ink: hex(0x18223A),
            muted: hex(0x5A6377),
            rule: hex(0xD8D3C8),
            code: hex(0xF1EDE5),
            action: hex(0x22305A),
            action_ink: hex(0xFFFFFF),
            soft: hex(0xE4E8F2),
        },
    };

    const DARK: Palette = Palette {
        paper: hex(0x1B1A18),
        column: hex(0x161513),
        raised: hex(0x242320),
        sunk: hex(0x302E29),
        hover: hex(0x403D37),
        selected: hex(0x504C45),
        ink: hex(0xECE6DB),
        ink2: hex(0xCCC4B7),
        muted: hex(0xA0988B),
        faint: hex(0x6C665D),
        rule: hex(0x2F2D29),
        rule2: hex(0x403D37),
        accent: hex(0xE8995B),
        accent_soft: hex(0x3A2A1E),
        code: hex(0x131210),
        output: hex(0x0E0D0C),
        shadow: hex_alpha(0x00000059),
        scrim: hex_alpha(0x00000080),
        selection: hex(0x6A4A30),
        pass: hex(0x8CC29C),
        syntax: Syntax {
            keyword: hex(0x8FB4E3),
            string: hex(0xA9C47A),
            kind: hex(0xE2B373),
            number: hex(0xE69C78),
            comment: hex(0x7D776D),
            error: hex(0xEE8673),
            help: hex(0x7CC4B4),
        },
        room: Room {
            ground: hex(0x0C1120),
            band: hex(0x080C17),
            band_ink: hex(0xDCE3F2),
            band_muted: hex(0x8D9ABA),
            ground_ink: hex(0xDCE3F2),
            ground_muted: hex(0x8F9BB8),
            ground_field: hex(0x121A2E),
            ground_rule: hex(0x26304C),
            card: hex(0x162039),
            ink: hex(0xE2E8F4),
            muted: hex(0x9AA5BF),
            rule: hex(0x2C3756),
            code: hex(0x0F1629),
            action: hex(0xA9BEEA),
            action_ink: hex(0x0C1120),
            soft: hex(0x24315A),
        },
    };
}

const fn hex(value: u32) -> Hsla {
    rgb_const(value, 0xFF)
}

const fn hex_alpha(value: u32) -> Hsla {
    rgb_const(value >> 8, value & 0xFF)
}

// GPUI's `rgb` is not const; this keeps the palette a table of constants.
const fn rgb_const(value: u32, alpha: u32) -> Hsla {
    let r = ((value >> 16) & 0xFF) as f32 / 255.;
    let g = ((value >> 8) & 0xFF) as f32 / 255.;
    let b = (value & 0xFF) as f32 / 255.;
    let a = alpha as f32 / 255.;
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.;
    if max == min {
        return Hsla { h: 0., s: 0., l, a };
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2. - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6. } else { 0. }
    } else if max == g {
        (b - r) / d + 2.
    } else {
        (r - g) / d + 4.
    };
    Hsla { h: h / 6., s, l, a }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{rgb, rgba};

    #[test]
    fn the_constant_palette_matches_gpuis_colour_conversion() {
        for value in [0xF7F4EE, 0xB4561C, 0x1B1A18, 0xE8995B, 0x8FB4E3, 0xFFFFFF] {
            let ours = hex(value);
            let gpuis: Hsla = rgb(value).into();
            for (a, b) in [(ours.h, gpuis.h), (ours.s, gpuis.s), (ours.l, gpuis.l)] {
                assert!((a - b).abs() < 1e-4, "{value:06X}: {ours:?} vs {gpuis:?}");
            }
        }
        let translucent: Hsla = rgba(0x23201C52).into();
        assert!((hex_alpha(0x23201C52).a - translucent.a).abs() < 1e-4);
    }

    /// CIELAB lightness, 0 to 100.
    fn lightness(colour: Hsla) -> f32 {
        let rgb = colour.to_rgb();
        let linear = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let y = 0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b);
        let f = if y > 0.008856 {
            y.cbrt()
        } else {
            7.787 * y + 16. / 116.
        };
        116. * f - 16.
    }

    #[test]
    fn hover_and_selected_fills_stand_plainly_apart_from_every_ground() {
        for (name, p) in [("light", Palette::LIGHT), ("dark", Palette::DARK)] {
            for (fill, what) in [(p.hover, "hover"), (p.selected, "selected")] {
                for (ground, on) in [
                    (p.paper, "paper"),
                    (p.column, "column"),
                    (p.raised, "raised"),
                    (p.sunk, "the chips' track"),
                ] {
                    let apart = (lightness(fill) - lightness(ground)).abs();
                    assert!(
                        apart >= 6.,
                        "{name}: {what} is {apart:.1} from {on}, under 6 points"
                    );
                }
            }
        }
    }

    #[test]
    fn the_choice_reads_back_from_its_word() {
        for choice in [Choice::System, Choice::Light, Choice::Dark] {
            assert_eq!(
                Choice::from_word(&format!("{}\n", choice.word())),
                Some(choice)
            );
        }
        assert_eq!(Choice::from_word("sepia"), None);
    }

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
}
