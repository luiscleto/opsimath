//! The app's colours and type. gpui-kit's components read its theme; the app's own
//! elements read the palette.

use std::borrow::Cow;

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
    pub chip_on: Hsla,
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
        chip_on: hex(0xFFFFFF),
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
    };

    const DARK: Palette = Palette {
        paper: hex(0x1B1A18),
        column: hex(0x161513),
        raised: hex(0x242320),
        sunk: hex(0x302E29),
        chip_on: hex(0x46433C),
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
}
