//! The app's colours and type. gpui-kit's components read its theme; the app's own
//! elements read the palette.

use std::borrow::Cow;

use anyhow::{Context as _, Result};
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::{App, Hsla, Window, WindowAppearance};

use crate::settings;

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
        settings::read("theme")
            .and_then(|word| Choice::from_word(&word))
            .unwrap_or(Choice::System)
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

/// Applies `choice` and keeps it for the next run, written away from the window.
pub fn choose(choice: Choice, window: &mut Window, cx: &mut App) {
    let ticket = settings::ticket("theme");
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = settings::write("theme", choice.word(), ticket) {
                eprintln!("the theme will not be remembered: {error:#}");
            }
        })
        .detach();
    apply(choice, window, cx);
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

/// The ground a piece of prose or code sits on: the theme's own, or the exam room's
/// dark ground, which stays dark in both themes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ground {
    Page,
    Room,
}

impl Ground {
    pub const fn is_dark(self, theme_dark: bool) -> bool {
        match self {
            Ground::Page => theme_dark,
            Ground::Room => true,
        }
    }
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
    /// Behind every picture a session sends and every picture opened larger: light in both
    /// themes, so a drawing of dark lines on nothing stays readable.
    pub plate: Hsla,
    pub selection: Hsla,
    /// Only on a passed mark.
    pub pass: Hsla,
    pub callouts: Callouts,
    pub syntax: Syntax,
    pub room: Room,
}

/// Callout boxes in prose: note, tip and warning.
#[derive(Debug, Clone, Copy)]
pub struct Callouts {
    pub note: Hsla,
    pub tip: Hsla,
    pub warning: Hsla,
}

impl Callouts {
    /// How strongly a callout tints its ground.
    pub const fn tint(dark_ground: bool) -> f32 {
        if dark_ground { 0.12 } else { 0.08 }
    }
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
    /// Answer input fill on the card, visibly distinct from `card`.
    pub field: Hsla,
    pub ink: Hsla,
    pub muted: Hsla,
    pub rule: Hsla,
    pub code: Hsla,
    /// The send button, and the soft fill behind code on the card.
    pub action: Hsla,
    pub action_ink: Hsla,
    pub soft: Hsla,
    /// For notices on the room's dark ground.
    pub accent: Hsla,
    pub accent_soft: Hsla,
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

    /// The palette for a light or dark ground, regardless of the window's theme.
    pub const fn for_ground(dark: bool) -> Palette {
        if dark { Palette::DARK } else { Palette::LIGHT }
    }

    /// The syntax colours readable on `ground`.
    pub const fn syntax_on(self, ground: Ground) -> Syntax {
        match ground {
            Ground::Page => self.syntax,
            Ground::Room => Palette::DARK.syntax,
        }
    }

    /// The text selection fill readable on `ground`.
    pub const fn selection_on(self, ground: Ground) -> Hsla {
        match ground {
            Ground::Page => self.selection,
            Ground::Room => Palette::DARK.selection,
        }
    }

    /// The accent colour readable on `ground`.
    pub const fn accent_on(self, ground: Ground) -> Hsla {
        match ground {
            Ground::Page => self.accent,
            Ground::Room => self.room.accent,
        }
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
        muted: hex(0x6B6459),
        faint: hex(0xA59D90),
        rule: hex(0xE0D9CD),
        rule2: hex(0xCFC6B8),
        accent: hex(0x9A4512),
        accent_soft: hex(0xF6E6D8),
        code: hex(0xF0EBE2),
        output: hex(0xE9E3D8),
        shadow: hex_alpha(0x281E0F14),
        scrim: hex_alpha(0x23201C52),
        plate: hex(0xFFFFFF),
        selection: hex(0xE8C9A8),
        pass: hex(0x3D7650),
        callouts: Callouts {
            note: hex(0x2C5C8F),
            tip: hex(0x2F6341),
            warning: hex(0x94590F),
        },
        syntax: Syntax {
            keyword: hex(0x2C5C8F),
            string: hex(0x4B681C),
            kind: hex(0x8D5916),
            number: hex(0xA14B2A),
            comment: hex(0x6B6459),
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
            field: hex(0xF1EDE5),
            ink: hex(0x18223A),
            muted: hex(0x5A6377),
            rule: hex(0xD8D3C8),
            code: hex(0xF1EDE5),
            action: hex(0x22305A),
            action_ink: hex(0xFFFFFF),
            soft: hex(0xE4E8F2),
            accent: hex(0xF0A468),
            accent_soft: hex(0x322B35),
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
        plate: hex(0xEFEBE3),
        selection: hex(0x6A4A30),
        pass: hex(0x8CC29C),
        callouts: Callouts {
            note: hex(0x8FB4E3),
            tip: hex(0x8CC29C),
            warning: hex(0xE2B373),
        },
        syntax: Syntax {
            keyword: hex(0x8FB4E3),
            string: hex(0xA9C47A),
            kind: hex(0xE2B373),
            number: hex(0xE69C78),
            comment: hex(0xA0988B),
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
            field: hex(0x0F1629),
            ink: hex(0xE2E8F4),
            muted: hex(0x9AA5BF),
            rule: hex(0x2C3756),
            code: hex(0x0F1629),
            action: hex(0xA9BEEA),
            action_ink: hex(0x0C1120),
            soft: hex(0x24315A),
            accent: hex(0xE8995B),
            accent_soft: hex(0x2A242D),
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

    /// Relative luminance (WCAG 2.1), 0 to 1.
    fn luminance(colour: Hsla) -> f32 {
        let rgb = colour.to_rgb();
        let linear = |c: f32| {
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(rgb.r) + 0.7152 * linear(rgb.g) + 0.0722 * linear(rgb.b)
    }

    /// WCAG 2.1 contrast ratio of two opaque colours, 1 to 21.
    fn contrast(a: Hsla, b: Hsla) -> f32 {
        let (hi, lo) = match (luminance(a), luminance(b)) {
            (x, y) if x >= y => (x, y),
            (x, y) => (y, x),
        };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Alpha-blends a translucent colour over an opaque ground.
    fn over(top: Hsla, ground: Hsla) -> Hsla {
        let a = top.a;
        let t = top.to_rgb();
        let g = ground.to_rgb();
        gpui_kit::Rgba {
            r: t.r * a + g.r * (1. - a),
            g: t.g * a + g.g * (1. - a),
            b: t.b * a + g.b * (1. - a),
            a: 1.,
        }
        .into()
    }

    /// CIELAB lightness, 0 to 100.
    fn lightness(colour: Hsla) -> f32 {
        let y = luminance(colour);
        let f = if y > 0.008856 {
            y.cbrt()
        } else {
            7.787 * y + 16. / 116.
        };
        116. * f - 16.
    }

    #[test]
    fn contrast_ratio_matches_wcag_anchors() {
        assert!((contrast(hex(0xFFFFFF), hex(0x000000)) - 21.).abs() < 0.01);
        assert!((contrast(hex(0x767676), hex(0xFFFFFF)) - 4.54).abs() < 0.02);
        assert!((contrast(hex(0xFFFFFF), hex(0xFFFFFF)) - 1.).abs() < 0.001);
    }

    #[test]
    fn every_text_and_ground_pair_meets_wcag_aa_contrast() {
        let mut failures = Vec::new();
        let mut check = |theme: &str, pair: &str, fg: Hsla, bg: Hsla| {
            let ratio = contrast(fg, bg);
            if ratio < 4.5 {
                failures.push(format!("{theme}: {pair} is {ratio:.2}:1 (under 4.5:1)"));
            }
        };

        for (theme, p, dark) in [
            ("light", Palette::LIGHT, false),
            ("dark", Palette::DARK, true),
        ] {
            for (ground, on) in [
                (p.paper, "paper"),
                (p.column, "column"),
                (p.raised, "raised"),
                (p.sunk, "sunk"),
            ] {
                check(theme, &format!("ink on {on}"), p.ink, ground);
                check(theme, &format!("ink2 on {on}"), p.ink2, ground);
                check(theme, &format!("muted on {on}"), p.muted, ground);
            }
            check(theme, "ink on hover", p.ink, p.hover);
            check(theme, "ink2 on hover", p.ink2, p.hover);
            check(theme, "ink on selected", p.ink, p.selected);
            check(theme, "ink2 on selected", p.ink2, p.selected);
            check(theme, "ink on accent_soft", p.ink, p.accent_soft);
            check(theme, "ink on selection", p.ink, p.selection);
            check(theme, "paper on ink", p.paper, p.ink);
            check(theme, "pass on raised", p.pass, p.raised);
            check(theme, "raised on pass", p.raised, p.pass);

            for (ground, on) in [
                (p.paper, "paper"),
                (p.column, "column"),
                (p.raised, "raised"),
                (p.sunk, "sunk"),
                (p.accent_soft, "accent_soft"),
                (p.room.card, "room.card"),
            ] {
                check(theme, &format!("accent on {on}"), p.accent, ground);
            }

            check(theme, "ink on code", p.ink, p.code);
            check(theme, "ink2 on output", p.ink2, p.output);
            check(theme, "muted on code", p.muted, p.code);
            check(theme, "muted on output", p.muted, p.output);

            let syntax_tokens = |syntax: Syntax| {
                [
                    ("keyword", syntax.keyword),
                    ("string", syntax.string),
                    ("kind", syntax.kind),
                    ("number", syntax.number),
                    ("comment", syntax.comment),
                    ("error", syntax.error),
                    ("help", syntax.help),
                ]
            };
            for (token, colour) in syntax_tokens(p.syntax) {
                for (ground, on) in [
                    (p.code, "code"),
                    (p.output, "output"),
                    (p.room.code, "room.code"),
                ] {
                    check(theme, &format!("syntax.{token} on {on}"), colour, ground);
                }
            }
            for (token, colour) in syntax_tokens(p.syntax_on(Ground::Room)) {
                check(
                    theme,
                    &format!("room syntax.{token} on room.ground_field"),
                    colour,
                    p.room.ground_field,
                );
            }

            let callouts = [
                ("note", p.callouts.note),
                ("tip", p.callouts.tip),
                ("warning", p.callouts.warning),
            ];
            let tint = Callouts::tint(dark);
            for (kind, heading) in callouts {
                let on_paper = over(heading.opacity(tint), p.paper);
                check(
                    theme,
                    &format!("{kind} heading on paper"),
                    heading,
                    on_paper,
                );
                check(theme, &format!("ink in {kind} on paper"), p.ink, on_paper);
                check(
                    theme,
                    &format!("accent link in {kind} on paper"),
                    p.accent,
                    on_paper,
                );

                let on_card = over(heading.opacity(tint), p.room.card);
                check(
                    theme,
                    &format!("{kind} heading on room.card"),
                    heading,
                    on_card,
                );
                check(
                    theme,
                    &format!("room.ink in {kind} on room.card"),
                    p.room.ink,
                    on_card,
                );
                check(
                    theme,
                    &format!("accent link in {kind} on room.card"),
                    p.accent,
                    on_card,
                );
            }

            let room = p.room;
            check(
                theme,
                "room.band_ink on room.band",
                room.band_ink,
                room.band,
            );
            check(
                theme,
                "room.band_muted on room.band",
                room.band_muted,
                room.band,
            );
            check(
                theme,
                "room.ground_ink on room.ground",
                room.ground_ink,
                room.ground,
            );
            check(
                theme,
                "room.ground_muted on room.ground",
                room.ground_muted,
                room.ground,
            );
            check(
                theme,
                "room.ground_ink on room.ground_field",
                room.ground_ink,
                room.ground_field,
            );
            check(
                theme,
                "room.ground_muted on room.ground_field",
                room.ground_muted,
                room.ground_field,
            );
            check(
                theme,
                "room.ground_ink on room.selection",
                room.ground_ink,
                p.selection_on(Ground::Room),
            );
            check(
                theme,
                "room.accent on room.ground",
                room.accent,
                room.ground,
            );
            check(
                theme,
                "room.accent on room.accent_soft",
                room.accent,
                room.accent_soft,
            );
            check(theme, "room.ink on room.card", room.ink, room.card);
            check(theme, "room.muted on room.card", room.muted, room.card);
            check(theme, "room.ink on room.soft", room.ink, room.soft);
            check(theme, "room.muted on room.soft", room.muted, room.soft);
            check(theme, "room.ink on room.code", room.ink, room.code);
            check(theme, "room.muted on room.code", room.muted, room.code);
            check(theme, "room.ink on room.field", room.ink, room.field);
            check(theme, "room.muted on room.field", room.muted, room.field);
            check(
                theme,
                "room.ground_muted on room.ground_field",
                room.ground_muted,
                room.ground_field,
            );
            check(
                theme,
                "room.ground_ink on dark selection",
                room.ground_ink,
                Palette::DARK.selection,
            );
            check(
                theme,
                "room.ground_ink on room.accent_soft",
                room.ground_ink,
                room.accent_soft,
            );
            check(
                theme,
                "room.action_ink on room.action",
                room.action_ink,
                room.action,
            );
            assert_ne!(
                room.field, room.card,
                "{theme}: exam room answer box fill must differ from its card"
            );

            let dark_callouts = [
                ("note", Palette::DARK.callouts.note),
                ("tip", Palette::DARK.callouts.tip),
                ("warning", Palette::DARK.callouts.warning),
            ];
            let dark_tint = Callouts::tint(true);
            for (kind, heading) in dark_callouts {
                let on_ground = over(heading.opacity(dark_tint), room.ground);
                check(
                    theme,
                    &format!("{kind} heading on room.ground"),
                    heading,
                    on_ground,
                );
                check(
                    theme,
                    &format!("room.ground_ink in {kind} on room.ground"),
                    room.ground_ink,
                    on_ground,
                );
                check(
                    theme,
                    &format!("room.accent link in {kind} on room.ground"),
                    room.accent,
                    on_ground,
                );
            }
        }

        drop(check);
        for (theme, p) in [("light", Palette::LIGHT), ("dark", Palette::DARK)] {
            let room = p.room;
            for (what, fg, bg) in [
                ("scrollbar thumb on paper", p.muted, p.paper),
                ("scrollbar thumb on column", p.muted, p.column),
                (
                    "room scrollbar thumb on ground",
                    room.ground_muted,
                    room.ground,
                ),
                ("opening chevron on paper", p.muted, p.paper),
                ("opening chevron on column", p.muted, p.column),
            ] {
                let ratio = contrast(fg, bg);
                if ratio < 3.0 {
                    failures.push(format!("{theme}: {what} is {ratio:.2}:1 (need >= 3.0)"));
                }
            }
        }

        assert!(
            failures.is_empty(),
            "contrast failures:\n{}",
            failures.join("\n")
        );
    }

    #[test]
    fn ground_is_dark_for_the_exam_room_in_both_themes() {
        assert!(!Ground::Page.is_dark(false));
        assert!(Ground::Page.is_dark(true));
        assert!(Ground::Room.is_dark(false));
        assert!(Ground::Room.is_dark(true));
        assert_eq!(
            Palette::LIGHT.selection_on(Ground::Room),
            Palette::DARK.selection
        );
        assert_eq!(
            Palette::LIGHT.syntax_on(Ground::Room).keyword,
            Palette::DARK.syntax.keyword
        );
    }

    #[test]
    fn empty_level_bars_stay_visible_on_a_selected_row() {
        for (name, p) in [("light", Palette::LIGHT), ("dark", Palette::DARK)] {
            let ratio = contrast(p.paper, p.selected);
            assert!(
                ratio >= 1.4,
                "{name}: empty bar fill on selected is {ratio:.2}:1"
            );
        }
    }

    fn hex_string(colour: Hsla) -> String {
        let rgb = colour.to_rgb();
        format!(
            "#{:02X}{:02X}{:02X}",
            (rgb.r * 255.).round() as u8,
            (rgb.g * 255.).round() as u8,
            (rgb.b * 255.).round() as u8,
        )
    }

    #[test]
    fn theme_json_matches_the_palette() {
        let doc: serde_json::Value =
            serde_json::from_str(include_str!("theme.json")).expect("valid theme.json");
        let themes = doc["themes"].as_array().expect("themes array");
        for (name, p) in [
            ("Opsimath Light", Palette::LIGHT),
            ("Opsimath Dark", Palette::DARK),
        ] {
            let colors = themes
                .iter()
                .find(|t| t["name"].as_str() == Some(name))
                .unwrap_or_else(|| panic!("missing {name}"))["colors"]
                .as_object()
                .expect("colors object");
            for (key, expected) in [
                ("background", p.paper),
                ("foreground", p.ink),
                ("muted.background", p.sunk),
                ("muted.foreground", p.muted),
                ("border", p.rule),
                ("input.border", p.rule2),
                ("ring", p.accent),
                ("link.foreground", p.accent),
                ("link.hover.foreground", p.accent),
                ("link.active.foreground", p.accent),
                ("selection.background", p.selection),
                ("primary.background", p.accent),
                ("primary.hover.background", p.accent),
                ("primary.active.background", p.accent),
                ("secondary.background", p.column),
                ("secondary.foreground", p.ink),
                ("accent.background", p.accent_soft),
                ("accent.foreground", p.ink),
                ("popover.background", p.raised),
                ("popover.foreground", p.ink),
                ("scrollbar.thumb.background", p.muted),
            ] {
                assert_eq!(
                    colors.get(key).and_then(|v| v.as_str()),
                    Some(hex_string(expected).as_str()),
                    "{name}: {key} in theme.json drifted from Palette"
                );
            }
        }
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
}
