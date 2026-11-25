//! Formulas in what a session wrote: which dollars in its prose mark one, and a formula's
//! LaTeX typeset by RaTeX into a picture with its baseline. No GPUI here.

use ratex_layout::{LayoutOptions, layout, to_display_list, validate_layout};
use ratex_render::{RenderOptions, render_to_png};
use ratex_types::color::Color;
use ratex_types::display_item::DisplayList;
use ratex_types::math_style::MathStyle;

/// Prose with every dollar that marks no formula escaped, so the Markdown reader pairs only
/// the dollars of real ones. A formula in a sentence is `$…$` as pandoc reads it: no space
/// just inside either dollar, no digit or dollar right after the closing one, no blank line
/// or `\$` inside. Code spans, autolinks, code fenced inside a list or quote, and escaped
/// characters stay as written. So does a formula on lines of its own between lines that
/// are `$$`, as in a callout or a hint; one between `$$` and `$$` on a line alone is set
/// out on three such lines, the form the Markdown reader takes as a formula on its own.
pub fn escape_stray_dollars(text: &str) -> String {
    let kept = kept_lines(text);
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len() + 8);
    let mut at = 0;
    while at < text.len() {
        if let Some(lines) = kept.iter().find(|lines| lines.range.contains(&at)) {
            out.push_str(
                lines
                    .written
                    .as_deref()
                    .unwrap_or(&text[lines.range.clone()]),
            );
            at = lines.range.end;
            continue;
        }
        let kept = match bytes[at] {
            b'\\' if bytes.get(at + 1).is_some_and(u8::is_ascii_punctuation) => Some(at + 2),
            b'`' => Some(code_span_end(text, at)),
            b'<' => autolink_end(text, at),
            b'$' => {
                let run = run_length(bytes, at, b'$');
                let end = if run == 1 {
                    formula_end(text, at)
                } else {
                    None
                };
                if end.is_none() {
                    for _ in 0..run {
                        out.push_str("\\$");
                    }
                    at += run;
                    continue;
                }
                end
            }
            _ => None,
        };
        let end = kept.unwrap_or_else(|| next_char(text, at));
        out.push_str(&text[at..end]);
        at = end;
    }
    out
}

/// The formula an inline math span draws, given with its dollars: one that one dollar
/// opens and closes, with no space just inside them, and that parses.
pub fn drawn_inline(source: &str) -> Option<&str> {
    inline_formula(source).filter(|formula| lay_out(formula, false).is_some())
}

/// The formula of an inline math span, given with its dollars, when one dollar opens and
/// closes it and no space is just inside them.
fn inline_formula(source: &str) -> Option<&str> {
    let inner = source.strip_prefix('$')?.strip_suffix('$')?;
    let first = inner.chars().next()?;
    let last = inner.chars().last()?;
    (first != '$' && !first.is_whitespace() && last != '$' && !last.is_whitespace())
        .then_some(inner)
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
/// alpha from 0 to 1, with `scale` device pixels to each logical one.
pub fn typeset(laid: &Laid, size: f32, ink: [f32; 4], scale: f32) -> Option<Typeset> {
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

/// How large a formula on its own line sets so that it fits `room`: its own size if it
/// fits, otherwise smaller, but never below `FLOOR` of it. Past that it scrolls.
pub fn fitted_size(width_em: f32, size: f32, room: f32) -> f32 {
    let natural = width_em * size + 2. * PAD;
    if natural <= room {
        return size;
    }
    (size * (room - 2. * PAD) / (width_em * size)).max(size * FLOOR)
}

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

/// Lines of prose the dollar pass leaves to the Markdown reader, and what to give it in
/// their place, when not the lines as written.
struct Kept {
    range: std::ops::Range<usize>,
    written: Option<String>,
}

/// Code fenced within prose, as in a list item or a quote, fences included; a formula
/// between lines that are `$$`, those lines included; and a line that is `$$`, a formula
/// and `$$`, set out on three lines. A line is read without the spaces, tabs and `>` that
/// open it.
fn kept_lines(text: &str) -> Vec<Kept> {
    let mut lines = Vec::new();
    let mut start = 0;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_start_matches([' ', '\t', '>']).trim_end();
        lines.push((start, line, bare));
        start += line.len();
    }
    let mut out = Vec::new();
    let mut fence: Option<(usize, u8, usize)> = None;
    let mut formula: Option<usize> = None;
    for (index, &(start, line, bare)) in lines.iter().enumerate() {
        let end = start + line.len();
        if let Some(from) = formula {
            if bare == "$$" {
                out.push(Kept {
                    range: from..end,
                    written: None,
                });
                formula = None;
            }
            continue;
        }
        let mark = bare.bytes().next().filter(|c| *c == b'`' || *c == b'~');
        let run = mark.map_or(0, |mark| run_length(bare.as_bytes(), 0, mark));
        match (fence, mark) {
            (Some((from, open, count)), Some(mark))
                if mark == open && run >= count && bare[run..].trim().is_empty() =>
            {
                out.push(Kept {
                    range: from..end,
                    written: None,
                });
                fence = None;
            }
            (Some(_), _) => {}
            (None, Some(mark)) if run >= 3 && !(mark == b'`' && bare[run..].contains('`')) => {
                fence = Some((start, mark, run));
            }
            (None, _) if bare == "$$" => {
                if lines[index + 1..]
                    .iter()
                    .any(|(_, _, later)| *later == "$$")
                {
                    formula = Some(start);
                }
            }
            (None, _) => {
                if let Some(inner) = one_line_formula(bare) {
                    let words = line.trim_start_matches([' ', '\t', '>']);
                    let prefix = &line[..line.len() - words.len()];
                    let ending = &line[line.trim_end_matches(['\n', '\r']).len()..];
                    out.push(Kept {
                        range: start..end,
                        written: Some(format!("{prefix}$$\n{prefix}{inner}\n{prefix}$${ending}")),
                    });
                }
            }
        }
    }
    if let Some((from, _, _)) = fence {
        out.push(Kept {
            range: from..text.len(),
            written: None,
        });
    }
    out
}

/// The formula of a line that is `$$`, the formula and `$$`, with nothing else on it.
fn one_line_formula(bare: &str) -> Option<&str> {
    let inner = bare.strip_prefix("$$")?.strip_suffix("$$")?.trim();
    (!inner.is_empty() && !inner.contains("$$")).then_some(inner)
}

fn run_length(bytes: &[u8], at: usize, of: u8) -> usize {
    bytes[at..].iter().take_while(|byte| **byte == of).count()
}

fn next_char(text: &str, at: usize) -> usize {
    text[at..]
        .chars()
        .next()
        .map_or(text.len(), |c| at + c.len_utf8())
}

/// Where a code span that opens at `at` ends: after the next run of exactly as many
/// backticks, or after its own run when none closes it.
fn code_span_end(text: &str, at: usize) -> usize {
    let bytes = text.as_bytes();
    let run = run_length(bytes, at, b'`');
    let mut look = at + run;
    while look < text.len() {
        if bytes[look] == b'`' {
            let close = run_length(bytes, look, b'`');
            if close == run {
                return look + close;
            }
            look += close;
        } else {
            look += 1;
        }
    }
    at + run
}

/// Where an autolink such as `<https://example.com/$x>` that opens at `at` ends.
fn autolink_end(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at + 1..];
    let close = rest.find(['>', '<', ' ', '\n'])?;
    let inner = &rest[..close];
    let scheme = inner.split_once(':')?.0;
    let named = scheme.len() >= 2
        && scheme.starts_with(|c: char| c.is_ascii_alphabetic())
        && scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
    (rest[close..].starts_with('>') && named).then_some(at + 1 + close + 1)
}

/// Where the formula that a dollar at `at` opens ends, after its closing dollar, when the
/// two mark one.
fn formula_end(text: &str, at: usize) -> Option<usize> {
    let rest = &text[at + 1..];
    if rest.starts_with(char::is_whitespace) || rest.is_empty() {
        return None;
    }
    let mut previous = '$';
    let mut chars = rest.char_indices();
    while let Some((index, c)) = chars.next() {
        match c {
            '\\' => {
                if chars.next().is_some_and(|(_, next)| next == '$') {
                    return None;
                }
                previous = '\\';
                continue;
            }
            '\n' if rest[index + 1..]
                .split('\n')
                .next()
                .is_some_and(|line| line.trim().is_empty()) =>
            {
                return None;
            }
            '$' => {
                let after = rest[index + 1..].chars().next();
                let closes = index > 0
                    && !previous.is_whitespace()
                    && !after.is_some_and(|c| c.is_ascii_digit() || c == '$');
                return closes.then_some(at + 1 + index + 1);
            }
            _ => {}
        }
        previous = c;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        FLOOR, PAD, drawn_inline, escape_stray_dollars, fitted_size, inline_formula, lay_out,
        typeset,
    };

    #[test]
    fn dollars_around_a_formula_stay_and_the_text_is_unchanged() {
        for text in [
            "A resistor of $R$ ohms and $C$ farads.",
            "The loss is $L = \\sum_i (y_i - \\hat y_i)^2$ over the batch.",
            "Ohm: $V = IR$, so $\\theta_t$ follows.",
            "Over two lines: $a +\nb$ here.",
        ] {
            assert_eq!(escape_stray_dollars(text), text, "{text:?}");
        }
    }

    #[test]
    fn money_and_shell_variables_have_their_dollars_escaped() {
        let cases = [
            (
                "It costs $5 and the cable $10.",
                "It costs \\$5 and the cable \\$10.",
            ),
            (
                "Price: $3.50, or $4 with tax.",
                "Price: \\$3.50, or \\$4 with tax.",
            ),
            (
                "Set $PATH and $HOME before.",
                "Set \\$PATH and \\$HOME before.",
            ),
            ("echo $HOME; echo $PATH", "echo \\$HOME; echo \\$PATH"),
            ("$x$5", "\\$x\\$5"),
            ("a $ b $ c", "a \\$ b \\$ c"),
            ("$a\n\nb$", "\\$a\n\nb\\$"),
        ];
        for (text, escaped) in cases {
            assert_eq!(escape_stray_dollars(text), escaped, "{text:?}");
        }
    }

    #[test]
    fn a_stray_dollar_before_a_formula_does_not_swallow_it() {
        assert_eq!(
            escape_stray_dollars("It costs $5, and $V = IR$ holds."),
            "It costs \\$5, and $V = IR$ holds."
        );
        assert_eq!(
            escape_stray_dollars("format!(\"${}\", x); and $x$."),
            "format!(\"\\${}\", x); and $x$."
        );
    }

    #[test]
    fn two_dollars_in_a_sentence_stay_as_written() {
        assert_eq!(
            escape_stray_dollars("Use $$E = mc^2$$ inline."),
            "Use \\$\\$E = mc^2\\$\\$ inline."
        );
    }

    #[test]
    fn code_escapes_and_links_keep_their_dollars() {
        for text in [
            "Run `echo $HOME` first.",
            "Run ``a ` $b`` first.",
            "Escaped \\$5 and \\$10.",
            "See <https://example.com/$x> now.",
            "- Run:\n\n  ```sh\n  echo $HOME\n  ```",
            "> ~~~\n> cost $5\n> ~~~",
        ] {
            assert_eq!(escape_stray_dollars(text), text, "{text:?}");
        }
        assert_eq!(
            escape_stray_dollars("An `unclosed $x"),
            "An `unclosed \\$x",
            "a backtick that closes nothing opens no code"
        );
    }

    #[test]
    fn a_formula_on_its_own_lines_in_a_callout_or_a_hint_stays_for_the_view() {
        for text in [
            "> [!tip]\n> $$\n> \\frac{a}{b}\n> $$\n> so $x$.",
            "Try this:\n\n$$\n\\sum_i x_i\n$$\n\nthen sum.",
            "- A step\n\n  $$\n  x^2\n  $$",
        ] {
            assert_eq!(escape_stray_dollars(text), text, "{text:?}");
        }
        assert_eq!(
            escape_stray_dollars("> $$\n> costs $5\n> more"),
            "> \\$\\$\n> costs \\$5\n> more",
            "two dollars that nothing closes are text"
        );
    }

    #[test]
    fn a_formula_between_two_dollars_on_one_line_becomes_a_block_for_the_view() {
        assert_eq!(
            escape_stray_dollars("> [!note]\n> $$ E = mc^2 $$\n> Then."),
            "> [!note]\n> $$\n> E = mc^2\n> $$\n> Then."
        );
        assert_eq!(escape_stray_dollars("$$x$$"), "$$\nx\n$$");
        assert_eq!(
            escape_stray_dollars("Use $$x$$ here."),
            "Use \\$\\$x\\$\\$ here.",
            "only a line that is the formula alone"
        );
    }

    #[test]
    fn an_escaped_dollar_inside_a_formula_leaves_it_as_written() {
        assert_eq!(escape_stray_dollars("$a\\$b$"), "\\$a\\$b\\$");
    }

    #[test]
    fn an_inline_span_is_a_formula_with_one_dollar_each_side_and_no_space_inside() {
        assert_eq!(inline_formula("$V = IR$"), Some("V = IR"));
        assert_eq!(inline_formula("$x$"), Some("x"));
        for source in ["$$x$$", "$ x$", "$x $", "$$", "x"] {
            assert_eq!(inline_formula(source), None, "{source:?}");
        }
    }

    #[test]
    fn a_span_that_does_not_parse_draws_nothing_and_stays_its_text() {
        assert_eq!(drawn_inline("$\\theta_t$"), Some("\\theta_t"));
        assert_eq!(drawn_inline("$\\frac{1}{$"), None);
        assert_eq!(drawn_inline("$\\foo{x}$"), None);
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
    fn a_wide_formula_shrinks_to_fit_but_not_below_the_floor() {
        assert_eq!(fitted_size(10., 20., 400.), 20.);
        let fitted = fitted_size(25., 20., 400.);
        assert!(fitted < 20. && fitted * 25. + 2. * PAD <= 400.01);
        assert_eq!(fitted_size(100., 20., 400.), 20. * FLOOR);
    }
}
