//! Formulas in what a session wrote: which dollars in its prose mark one, which marks of a
//! picture it must read as text, and a formula's LaTeX typeset by RaTeX into a picture
//! with its baseline. No GPUI here.

use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_render::{RenderOptions, render_to_png};
use ratex_types::color::Color;
use ratex_types::display_item::DisplayList;
use ratex_types::math_style::MathStyle;

use crate::picture::MOST_PIXELS;

/// The room a formula on its own line keeps above it for the Copy button at its box's top
/// right, `button` wide and tall: none when the formula, centred in the box, ends left of
/// the button.
pub fn room_above(formula_width: f32, box_width: f32, button: (f32, f32)) -> f32 {
    let right_edge = (box_width + formula_width) / 2.;
    if right_edge > box_width - button.0 {
        button.1
    } else {
        0.
    }
}

/// The formula a span of `text` from `start` to `end` that the Markdown reader took as math
/// in a sentence draws, when it is one: pandoc's rule and GitHub's together. One dollar
/// opens and closes it, or two when a dollar is inside it, as `$\text{cost } \$5$` needs to
/// reach the reader whole. The opening dollar follows no letter, digit or backslash, and a
/// character other than a space follows it; the closing dollar follows a character other
/// than a space, and no letter or digit follows it; nothing inside is a backtick; and RaTeX
/// parses it.
pub fn formula_at(text: &str, start: usize, end: usize) -> Option<&str> {
    let source = text.get(start..end)?;
    let run = source.bytes().take_while(|b| *b == b'$').count();
    if !(1..=2).contains(&run) || source.len() <= 2 * run || !source.ends_with(&"$".repeat(run)) {
        return None;
    }
    let inner = &source[run..source.len() - run];
    if run == 2 && !inner.contains('$') {
        return None;
    }
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    let first = inner.chars().next()?;
    let last = inner.chars().next_back()?;
    let fits = !before.is_some_and(|c| c.is_alphanumeric() || c == '\\')
        && !after.is_some_and(char::is_alphanumeric)
        && !first.is_whitespace()
        && !last.is_whitespace()
        && !inner.contains('`');
    (fits && lay_out(inner, false).is_some()).then_some(inner)
}

/// A formula laid out, its size in em: how wide, how far it rises above its baseline and
/// how far it falls below.
#[derive(Debug, Clone)]
pub struct Laid {
    list: DisplayList,
    pub width: f32,
    pub height: f32,
    pub depth: f32,
}

/// Lays a formula out, in display style on its own line or text style in a sentence. None
/// when it does not parse or would be too large to draw.
pub fn lay_out(formula: &str, display: bool) -> Option<Laid> {
    let nodes = ratex_parser::parse(formula).ok()?;
    let options = LayoutOptions {
        style: if display {
            MathStyle::Display
        } else {
            MathStyle::Text
        },
        ..LayoutOptions::default()
    };
    let root = layout(&nodes, &options);
    validate_layout(&root).ok()?;
    let list = to_display_list(&root);
    Some(Laid {
        width: list.width as f32,
        height: list.height as f32,
        depth: list.depth as f32,
        list,
    })
}

/// Space left around a formula's picture, in logical pixels, so no edge of a glyph is cut.
pub const PAD: f32 = 1.;

/// A formula drawn: a PNG of its glyphs in the ink on nothing, and its size and baseline in
/// logical pixels.
#[derive(Debug, Clone)]
pub struct Typeset {
    pub png: Vec<u8>,
    pub width: f32,
    pub height: f32,
    /// From the picture's top to the formula's baseline.
    pub baseline: f32,
}

/// Draws a laid out formula at `size` pixels to the em, in `ink` as red, green, blue and
/// alpha from 0 to 1, with `scale` device pixels to each logical one. None when it does
/// not `fit`: one texture may not hold it.
pub fn typeset(laid: &Laid, size: f32, ink: [f32; 4], scale: f32) -> Option<Typeset> {
    if !fits(laid, size, scale) {
        return None;
    }
    let [r, g, b, a] = ink;
    let mut list = laid.list.clone();
    for item in &mut list.items {
        recolour(item, Color { r, g, b, a });
    }
    let options = RenderOptions {
        font_size: size,
        padding: PAD,
        background_color: Color { r, g, b, a: 0. },
        device_pixel_ratio: scale,
        ..RenderOptions::default()
    };
    let png = render_to_png(&list, &options).ok()?;
    let pixels = |em: f32| (em * size * scale + 2. * PAD * scale).ceil() / scale;
    Some(Typeset {
        png,
        width: pixels(laid.width),
        height: pixels(laid.height + laid.depth),
        baseline: PAD + laid.height * size,
    })
}

/// Whether a laid out formula drawn at `size` pixels to the em, with `scale` device pixels
/// to each logical one, is at most `MOST_PIXELS` device pixels on a side, counted as RaTeX
/// counts them.
pub fn fits(laid: &Laid, size: f32, scale: f32) -> bool {
    let device = |em: f64| (em as f32 * (size * scale) + 2. * (PAD * scale)).ceil();
    let tallest = laid.list.height + laid.list.depth;
    device(laid.list.width).max(device(tallest)) <= MOST_PIXELS as f32
}

/// How large a formula on its own line sets so that it fits `room`: its own size if it
/// fits, otherwise the largest of a few steps down from it that fits, but never below
/// `FLOOR` of it. Past that it scrolls. Each size is a picture of its own, so a window
/// resized through many widths makes only a few.
pub fn fitted_size(width_em: f32, size: f32, room: f32) -> f32 {
    let natural = width_em * size + 2. * PAD;
    if natural <= room {
        return size;
    }
    let share = (room - 2. * PAD) / (width_em * size);
    let stepped = (share * SIZE_STEPS).floor() / SIZE_STEPS;
    size * stepped.max(FLOOR)
}

/// How many steps a formula's size takes from none of it to all of it.
const SIZE_STEPS: f32 = 16.;

/// The smallest a formula on its own line shrinks to, as a share of its size: about the
/// size of a code figure's text beside the reading size.
pub const FLOOR: f32 = 0.75;

// Glyphs keep the colour a formula gives them with `\color`; everything laid out in the
// default black takes the ink.
fn recolour(item: &mut ratex_types::display_item::DisplayItem, ink: Color) {
    use ratex_types::display_item::DisplayItem;
    let color = match item {
        DisplayItem::GlyphPath { color, .. }
        | DisplayItem::Line { color, .. }
        | DisplayItem::Rect { color, .. }
        | DisplayItem::Path { color, .. } => color,
    };
    if *color == Color::BLACK {
        *color = ink;
    }
}

#[cfg(test)]
mod tests {
    use super::{FLOOR, PAD, fitted_size, formula_at, lay_out, typeset};

    fn whole(text: &str) -> Option<&str> {
        formula_at(text, 0, text.len())
    }

    #[test]
    fn a_formula_in_a_sentence_follows_pandocs_rule_and_githubs() {
        assert_eq!(whole("$V = IR$"), Some("V = IR"));
        assert_eq!(whole("$x$"), Some("x"));
        assert_eq!(whole("$$\\text{cost } \\$5$$"), Some("\\text{cost } \\$5"));
        for text in [
            "$$x$$",
            "$ x$",
            "$x $",
            "$$",
            "x",
            "$a`b$",
            "$\\frac{1}{$",
            "$$$x$$$",
        ] {
            assert_eq!(whole(text), None, "{text:?}");
        }
        let around = "a$x$ $x$a 1$x$ $x$1 \\$x$ ($x$)";
        let at = |needle: &str, from: usize| around[from..].find(needle).map(|at| from + at);
        let spans: Vec<Option<&str>> = [0, 5, 10, 15, 20, 26]
            .into_iter()
            .map(|from| {
                let start = at("$", from).unwrap();
                let end = at("$", start + 1).unwrap() + 1;
                formula_at(around, start, end)
            })
            .collect();
        assert_eq!(
            spans,
            [None, None, None, None, None, Some("x")],
            "no letter, digit or backslash just outside"
        );
    }

    #[test]
    fn a_formula_that_does_not_parse_lays_out_as_nothing() {
        assert!(lay_out("\\frac{1}{", true).is_none());
        assert!(lay_out("\\foo{x}", false).is_none());
        assert!(lay_out("\\frac{a}{b}", true).is_some());
    }

    #[test]
    fn a_sum_on_its_own_line_sets_its_limits_above_and_below() {
        let display = lay_out("\\sum_{i=1}^{n} i", true).unwrap();
        let inline = lay_out("\\sum_{i=1}^{n} i", false).unwrap();
        assert!(display.height + display.depth > inline.height + inline.depth);
        assert!(
            display.width < inline.width,
            "limits stack instead of trailing"
        );
    }

    #[test]
    fn a_typeset_formula_has_its_size_and_its_baseline_inside_it() {
        let laid = lay_out("\\theta_t", false).unwrap();
        let ink = [0.1, 0.1, 0.1, 1.];
        let one = typeset(&laid, 20., ink, 1.).unwrap();
        let two = typeset(&laid, 20., ink, 2.).unwrap();
        assert_eq!(&one.png[1..4], b"PNG");
        assert!(one.baseline > PAD && one.baseline < one.height);
        assert!((one.width - two.width).abs() <= 1.);
        assert_eq!(one.baseline, two.baseline);
        assert!(two.png.len() > one.png.len(), "twice the pixels");
    }

    #[test]
    fn a_formula_too_large_for_one_texture_is_not_drawn() {
        let ink = [0., 0., 0., 1.];
        for formula in [
            "\\rule{1000em}{1em}",
            "\\hspace{5000em}x",
            "\\raisebox{5000em}{x}",
        ] {
            let laid = lay_out(formula, true).expect("it parses");
            assert!(typeset(&laid, 20., ink, 2.).is_none(), "{formula}");
        }
        let wide = lay_out("\\rule{100em}{1em}", true).unwrap();
        assert!(typeset(&wide, 20., ink, 1.).is_some(), "2,000 pixels fit");
        assert!(
            typeset(&wide, 20., ink, 2.1).is_none(),
            "the same formula at more device pixels does not"
        );
    }

    #[test]
    fn no_formula_picture_is_over_the_limit_at_any_scale() {
        let ink = [0., 0., 0., 1.];
        let side = |png: &[u8], at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        let mut drawn = 0;
        for scale in [1., 1.2, 1.25, 1.3, 1.5, 1.75, 2., 2.25, 2.5, 3.] {
            for size in [17.5, 20.125, 15.5 * 1.15] {
                let fit = (4096. / (size * scale) - 2. / size) as f64;
                for step in -3..=3 {
                    let em = fit + f64::from(step) * 0.0001;
                    let laid = lay_out(&format!("\\rule{{{em}em}}{{1em}}"), true).unwrap();
                    if let Some(typeset) = typeset(&laid, size, ink, scale) {
                        drawn += 1;
                        let (width, height) = (side(&typeset.png, 16), side(&typeset.png, 20));
                        assert!(
                            width <= 4096 && height <= 4096,
                            "{em}em at {size} px and {scale}x is {width} x {height}"
                        );
                    }
                }
            }
        }
        assert!(drawn > 0, "those just under the limit are drawn");
        let laid = lay_out("\\rule{179.9296875em}{1em}", true).unwrap();
        assert!(typeset(&laid, 17.5, ink, 1.3).is_none_or(|t| side(&t.png, 16) <= 4096));
    }

    #[test]
    fn a_formula_takes_few_sizes_while_its_room_changes() {
        let sizes: std::collections::BTreeSet<u32> = (100..2000)
            .map(|room| fitted_size(30., 20., room as f32).to_bits())
            .collect();
        assert!(sizes.len() <= 5, "{} sizes", sizes.len());
        for room in 100..2000 {
            let fitted = fitted_size(30., 20., room as f32);
            assert!(
                fitted == 20. * FLOOR || 30. * fitted + 2. * PAD <= room as f32,
                "it fits {room}"
            );
        }
    }

    #[test]
    fn a_wide_formula_shrinks_to_fit_but_not_below_the_floor() {
        assert_eq!(fitted_size(10., 20., 400.), 20.);
        let fitted = fitted_size(25., 20., 400.);
        assert!(fitted < 20. && fitted * 25. + 2. * PAD <= 400.01);
        assert_eq!(fitted_size(100., 20., 400.), 20. * FLOOR);
    }

    #[test]
    fn a_formula_keeps_room_above_only_where_the_copy_button_would_cover_it() {
        let button = (52., 24.);
        assert_eq!(super::room_above(300., 640., button), 0.);
        assert_eq!(
            super::room_above(536., 640., button),
            0.,
            "it ends where the button starts"
        );
        assert_eq!(super::room_above(560., 640., button), 24.);
        assert_eq!(
            super::room_above(640., 640., button),
            24.,
            "as wide as the column"
        );
    }
}
