//! Code figures: code and its output in one box, as wide as their lines allow, with Copy
//! and syntax colours.

use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::text::CodeBlock;
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::markdown::{Part, copied_text, longest_backtick_run};
use crate::syntax::{self, Token};
use crate::theme::{Ground, MONO, SANS, Syntax};

use super::Frame;

/// A figure's code sizes and colours. The question card in the exam room has its own.
#[derive(Clone, Copy)]
pub struct Figure {
    pub code: Hsla,
    pub output: Hsla,
    pub ink: Hsla,
    pub output_ink: Hsla,
    pub rule: Hsla,
    pub label: Hsla,
    pub ground: Ground,
    /// From the column's width to how far a figure may run.
    pub narrowest: Pixels,
    pub widest: Pixels,
}

impl Figure {
    pub fn thread(frame: &Frame) -> Figure {
        let p = frame.palette;
        Figure {
            code: p.code,
            output: p.output,
            ink: p.ink,
            output_ink: p.ink2,
            rule: p.rule,
            label: p.muted,
            ground: Ground::Page,
            narrowest: frame.measure,
            widest: frame.wide,
        }
    }
}

const CODE_SIZE: f32 = 13.;

pub const OUTPUT_SIZE: f32 = 12.5;

/// The figure's padding and border on each side.
const FIGURE_INSET: f32 = 17.;

pub(super) fn figure(id: &str, parts: &[Part], frame: &Frame) -> AnyElement {
    h_flex()
        .w(frame.wide)
        .justify_center()
        .my(px(12.))
        .child(code_figure(id, parts, Figure::thread(frame), frame))
        .into_any_element()
}

/// Code and its output in one box, as wide as its longest line between the narrowest and
/// the widest. Past the widest, each part scrolls sideways and fades at its right edge.
pub fn code_figure(id: &str, parts: &[Part], look: Figure, frame: &Frame) -> AnyElement {
    let natural = parts
        .iter()
        .enumerate()
        .map(|(index, part)| part_width(part, index > 0).max(head_width(part, index > 0)))
        .fold(0., f32::max);
    let width = px(natural).max(look.narrowest).min(look.widest);
    let sections = parts.iter().enumerate().map(|(index, part)| {
        let output = index > 0;
        let background = if output { look.output } else { look.code };
        let label = match part.label.as_str() {
            "" | "text" | "txt" | "plain" => None,
            label => Some(label.to_string()),
        };
        let clipped = px(part_width(part, output)) > look.widest;
        div()
            .relative()
            .w_full()
            .bg(background)
            .when(output, |el| el.border_t_1().border_color(look.rule))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-scroll-{index}")))
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex_none()
                            .w(px(part_width(part, output) - 2.))
                            .min_w(relative(1.))
                            .px(px(16.))
                            .py(px(12.))
                            .whitespace_nowrap()
                            .font_family(MONO)
                            .font_features(FontFeatures::disable_ligatures())
                            .text_size(px(if output { OUTPUT_SIZE } else { CODE_SIZE }))
                            .line_height(relative(1.5))
                            .text_color(if output { look.output_ink } else { look.ink })
                            .child(code_view(
                                &format!("{id}-code-{index}"),
                                part,
                                if output { look.output_ink } else { look.ink },
                                if output { OUTPUT_SIZE } else { CODE_SIZE },
                                look.ground,
                                frame,
                            )),
                    ),
            )
            .when(clipped, |el| {
                el.child(div().absolute().top_0().right_0().bottom_0().w(px(48.)).bg(
                    linear_gradient(
                        90.,
                        linear_color_stop(background.opacity(0.), 0.),
                        linear_color_stop(background, 1.),
                    ),
                ))
            })
            .child(
                h_flex()
                    .absolute()
                    .top(px(6.))
                    .right(px(8.))
                    .font_family(SANS)
                    .text_size(px(11.5))
                    .line_height(px(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(look.label)
                    .when_some(label, |el, label| {
                        el.child(
                            div()
                                .px(px(6.))
                                .py(px(3.))
                                .rounded(px(4.))
                                .bg(background)
                                .child(label),
                        )
                    })
                    .child(CopyButton {
                        id: SharedString::from(format!("{id}-copy-{index}")),
                        text: copied_text(part).to_string().into(),
                        ground: background,
                        ink: look.ink,
                        hover: look.rule,
                    }),
            )
    });
    v_flex()
        .group(FIGURE)
        .w(width)
        .flex_none()
        .rounded(px(9.))
        .border_1()
        .border_color(look.rule)
        .overflow_hidden()
        .children(sections)
        .into_any_element()
}

/// The group a figure's parts hover as, so each part's Copy shows while any is hovered.
pub const FIGURE: &str = "code-figure";

/// How long "Copied" stays after a copy.
const COPIED_FOR: Duration = Duration::from_millis(1500);

/// A figure part's Copy button. It shows while the figure is hovered or the button has
/// the keyboard's focus, and says "Copied" for a moment after it copies.
#[derive(IntoElement)]
pub struct CopyButton {
    pub id: SharedString,
    pub text: SharedString,
    pub ground: Hsla,
    pub ink: Hsla,
    pub hover: Hsla,
}

/// What a Copy button keeps between frames.
struct CopyState {
    focus: FocusHandle,
    copied: Option<Instant>,
}

impl RenderOnce for CopyButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state(self.id.clone(), cx, |_, cx| CopyState {
            focus: cx.focus_handle().tab_stop(true),
            copied: None,
        });
        let focus = state.read(cx).focus.clone();
        let copied = state
            .read(cx)
            .copied
            .is_some_and(|at| at.elapsed() < COPIED_FOR);
        let copy = Rc::new(move |cx: &mut App| {
            cx.write_to_clipboard(ClipboardItem::new_string(self.text.to_string()));
            state.update(cx, |state, cx| {
                state.copied = Some(Instant::now());
                cx.notify();
            });
            let later = state.downgrade();
            cx.spawn(async move |cx| {
                cx.background_executor().timer(COPIED_FOR).await;
                let _ = later.update(cx, |_, cx| cx.notify());
            })
            .detach();
        });
        let on_click = copy.clone();
        div()
            .id(self.id)
            .track_focus(&focus)
            .w(px(COPY_WIDTH))
            .text_center()
            .px(px(6.))
            .py(px(3.))
            .rounded(px(4.))
            .bg(self.ground)
            .cursor_pointer()
            .opacity(if copied { 1. } else { 0. })
            .group_hover(FIGURE, |style| style.opacity(1.))
            .focus_visible(|style| style.opacity(1.).bg(self.hover))
            .hover(|style| style.bg(self.hover).text_color(self.ink))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, _, cx| on_click(cx))
            .on_key_down(move |event, _, cx| {
                if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    copy(cx);
                }
            })
            .child(if copied { "Copied" } else { "Copy" })
    }
}

/// The label and Copy button in a part's top right corner, with their gaps, so a figure
/// can be wide enough that its first line ends before them. The label is set at 11.5 px,
/// about 0.55 em a character, and the button fits "Copied".
pub(super) const COPY_WIDTH: f32 = 52.;

fn corner_width(part: &Part) -> f32 {
    let label = match part.label.as_str() {
        "" | "text" | "txt" | "plain" => 0.,
        label => label.chars().count() as f32 * 11.5 * 0.55 + 12.,
    };
    8. + label + COPY_WIDTH + 12.
}

/// How wide a part must be for its first line to end before the corner's label and button.
fn head_width(part: &Part, output: bool) -> f32 {
    let size = if output { OUTPUT_SIZE } else { CODE_SIZE };
    let first = part.code.lines().next().map_or(0, |line| {
        line.chars()
            .map(|c| if c == '\t' { 4 } else { 1 })
            .sum::<usize>()
    });
    first as f32 * size * 0.6 + FIGURE_INSET + corner_width(part)
}

/// How wide a part's longest line sets in the mono face, whose every character is 0.6 em
/// wide, with the figure's padding and border.
pub fn part_width(part: &Part, output: bool) -> f32 {
    let size = if output { OUTPUT_SIZE } else { CODE_SIZE };
    let longest = part
        .code
        .lines()
        .map(|line| {
            line.chars()
                .map(|c| if c == '\t' { 4 } else { 1 })
                .sum::<usize>()
        })
        .max()
        .unwrap_or(0);
    longest as f32 * size * 0.6 + 2. * FIGURE_INSET
}

fn code_view(
    id: &str,
    part: &Part,
    ink: Hsla,
    size: f32,
    ground: Ground,
    frame: &Frame,
) -> TextView {
    fenced_view_on(id, fenced(part), &part.label, ink, size, ground, frame)
}

/// A part's code as one Markdown code block, fenced longer than any run of backticks in it.
pub fn fenced(part: &Part) -> SharedString {
    let fence = "`".repeat(longest_backtick_run(&part.code).max(2) + 1);
    format!("{fence}\n{}\n{fence}", part.code).into()
}

/// A code block already fenced, which a caller can keep and hand over each frame: a view
/// given the same text again does not read it again.
pub fn fenced_view(
    id: &str,
    fenced: SharedString,
    label: &str,
    ink: Hsla,
    size: f32,
    frame: &Frame,
) -> TextView {
    fenced_view_on(id, fenced, label, ink, size, Ground::Page, frame)
}

fn fenced_view_on(
    id: &str,
    fenced: SharedString,
    label: &str,
    ink: Hsla,
    size: f32,
    ground: Ground,
    frame: &Frame,
) -> TextView {
    // The figure draws the label; a language in the fence would make the view draw a second.
    let mut block = StyleRefinement::default();
    block.text.white_space = Some(WhiteSpace::Nowrap);
    // The view sets code in a size of its own; the figure's width is worked out from this.
    block.text.font_size = Some(px(size).into());
    block.text.line_height = Some(relative(1.5));
    block.padding.left = Some(px(0.).into());
    block.padding.right = Some(px(0.).into());
    block.padding.top = Some(px(0.).into());
    block.padding.bottom = Some(px(0.).into());
    block.border_widths.left = Some(px(0.).into());
    block.border_widths.right = Some(px(0.).into());
    block.border_widths.top = Some(px(0.).into());
    block.border_widths.bottom = Some(px(0.).into());
    block.background = Some(transparent_black().into());
    block.text.font_features = Some(FontFeatures::disable_ligatures());
    let dark = ground.is_dark(frame.dark);
    let style = TextViewStyle::default()
        .with_foreground(ink)
        .with_selection(frame.palette.selection_on(ground))
        .with_code_block(block)
        .with_dark(dark);
    TextView::markdown(SharedString::from(id.to_string()), fenced)
        .selectable(true)
        .style(style)
        .shared_code_block_highlighter(highlighter(label, dark, frame.palette.syntax_on(ground)))
}

/// `style` with code blocks set as a figure sets its code, for code inside prose such as a
/// hint's.
pub fn code_in_prose(style: TextViewStyle) -> TextViewStyle {
    let mut block = StyleRefinement::default();
    block.text.font_family = Some(MONO.into());
    block.text.font_features = Some(FontFeatures::disable_ligatures());
    block.text.font_size = Some(px(CODE_SIZE).into());
    block.text.line_height = Some(relative(1.5));
    style.with_code_block(block)
}

type Highlighter = Arc<dyn Fn(&CodeBlock) -> Vec<(Range<usize>, HighlightStyle)> + Send + Sync>;

thread_local! {
    static HIGHLIGHTERS: RefCell<HashMap<(String, bool), Highlighter>> = RefCell::new(HashMap::new());
    static PROSE_HIGHLIGHTERS: RefCell<HashMap<bool, Highlighter>> = RefCell::new(HashMap::new());
}

/// Colours for every code block in prose, by the language its fence names. One for each
/// theme, kept for the life of the app, as a figure's is.
pub fn prose_highlighter(dark: bool, colours: Syntax) -> Highlighter {
    PROSE_HIGHLIGHTERS.with(|all| {
        all.borrow_mut()
            .entry(dark)
            .or_insert_with(|| {
                Arc::new(move |block: &CodeBlock| {
                    let label = block.lang().unwrap_or_default();
                    highlights(&label, &block.code(), colours)
                })
            })
            .clone()
    })
}

// A code view resets its selection whenever its highlighter is a different one, which a
// closure made each frame always is; a drag across the code then selects nothing. So
// each language and theme keeps one highlighter for the life of the app.
fn highlighter(label: &str, dark: bool, colours: Syntax) -> Highlighter {
    HIGHLIGHTERS.with(|all| {
        all.borrow_mut()
            .entry((label.to_string(), dark))
            .or_insert_with(|| {
                let label = label.to_string();
                Arc::new(move |block: &CodeBlock| highlights(&label, &block.code(), colours))
            })
            .clone()
    })
}

fn highlights(label: &str, code: &str, colours: Syntax) -> Vec<(Range<usize>, HighlightStyle)> {
    syntax::tokens(label, code)
        .into_iter()
        .map(|(range, token)| {
            let (color, weight, italic) = match token {
                Token::Keyword => (colours.keyword, None, false),
                Token::Type => (colours.kind, None, false),
                Token::String => (colours.string, None, false),
                Token::Number => (colours.number, None, false),
                Token::Comment => (colours.comment, None, true),
                Token::Error => (colours.error, Some(FontWeight::SEMIBOLD), false),
                Token::Warning => (colours.kind, Some(FontWeight::SEMIBOLD), false),
                Token::Help => (colours.help, Some(FontWeight::SEMIBOLD), false),
                Token::Gutter => (colours.comment, None, false),
                Token::Command => (colours.keyword, Some(FontWeight::MEDIUM), false),
                Token::Flag => (colours.kind, None, false),
                Token::Variable => (colours.help, None, false),
            };
            let style = HighlightStyle {
                color: Some(color),
                font_weight: weight,
                font_style: italic.then_some(FontStyle::Italic),
                ..Default::default()
            };
            (range, style)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{head_width, highlighter, part_width, prose_highlighter};
    use crate::markdown::Part;
    use crate::theme::Syntax;
    use gpui_kit::hsla;

    #[test]
    fn a_figure_keeps_one_highlighter_per_language_and_theme() {
        let grey = hsla(0., 0., 0.5, 1.);
        let colours = Syntax {
            keyword: grey,
            string: grey,
            kind: grey,
            number: grey,
            comment: grey,
            error: grey,
            help: grey,
        };
        let first = highlighter("bash", false, colours);
        assert!(
            std::sync::Arc::ptr_eq(&first, &highlighter("bash", false, colours)),
            "a new one each frame would drop a selection being dragged"
        );
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &highlighter("bash", true, colours)
        ));
        assert!(!std::sync::Arc::ptr_eq(
            &first,
            &highlighter("rust", false, colours)
        ));
    }

    #[test]
    fn code_in_prose_keeps_one_highlighter_per_theme() {
        let grey = hsla(0., 0., 0.5, 1.);
        let colours = Syntax {
            keyword: grey,
            string: grey,
            kind: grey,
            number: grey,
            comment: grey,
            error: grey,
            help: grey,
        };
        let light = prose_highlighter(false, colours);
        assert!(
            std::sync::Arc::ptr_eq(&light, &prose_highlighter(false, colours)),
            "a new one each frame would drop a selection being dragged"
        );
        assert!(!std::sync::Arc::ptr_eq(
            &light,
            &prose_highlighter(true, colours)
        ));
    }

    #[test]
    fn a_tab_in_the_first_line_counts_its_width_beside_the_copy_button() {
        let tabbed = Part {
            label: "make".into(),
            code: "\tcc -o x x.c".into(),
        };
        let spaced = Part {
            label: "make".into(),
            code: "    cc -o x x.c".into(),
        };
        assert_eq!(head_width(&tabbed, false), head_width(&spaced, false));
        assert_eq!(part_width(&tabbed, false), part_width(&spaced, false));
    }
}
