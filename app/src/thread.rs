//! Draws the thread's rows: what sessions said, the learner's words, code figures, the
//! quiet working row and the "Where you left off" card.

use chrono::{DateTime, Local};
use gpui_kit::component::text::{TextView, TextViewStyle};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::model::{DayStep, LeftOff, Row};
use crate::theme::{MONO, Palette, SANS, SERIF};
use crate::views::{Kind, Message, Role, Time};

/// The prose column, about 70 characters, and how far a code figure may run.
pub const MEASURE: f32 = 640.;
pub const WIDE: f32 = 940.;

/// What a row needs besides itself.
#[derive(Clone)]
pub struct Frame {
    pub palette: Palette,
    pub dark: bool,
    pub measure: Pixels,
    pub wide: Pixels,
    pub now: DateTime<Local>,
    /// The row before this one starts no new speaker block.
    pub continues: bool,
}

pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// The "Where you left off" card's state beside its row.
pub struct Card<'a> {
    pub card: &'a LeftOff,
    pub starting: bool,
    pub error: Option<&'a str>,
    pub on_start: OnClick,
}

pub fn row(row: &Row, frame: &Frame, card: Option<Card>) -> AnyElement {
    let body = match (row, card) {
        (Row::Message(message), _) if message.kind == Kind::Poke => poke(message, frame),
        (Row::Message(message), _) if message.kind.by_learner() => learner(message, frame),
        (Row::Message(message), _) => session(message, frame),
        (Row::Handoff(role), _) => handoff(*role, frame),
        (Row::Writing(role), _) => writing(*role, frame),
        (Row::LeftOff(_), Some(card)) => left_off(card, frame),
        (Row::LeftOff(_), None) => div().into_any_element(),
    };
    h_flex()
        .w_full()
        .justify_center()
        .child(body)
        .into_any_element()
}

pub fn clock(ts: Time, now: DateTime<Local>) -> String {
    let local = ts.with_timezone(&Local);
    if local.date_naive() == now.date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%a %-d %b, %H:%M").to_string()
    }
}

fn who(name: &str, ts: Time, frame: &Frame) -> Div {
    let p = frame.palette;
    h_flex()
        .gap(px(8.))
        .items_baseline()
        .font_family(SANS)
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink2)
        .child(name.to_string())
        .child(
            div()
                .text_size(px(12.5))
                .font_weight(FontWeight::NORMAL)
                .text_color(p.muted)
                .child(clock(ts, frame.now)),
        )
}

fn session(message: &Message, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let open = message.is_open_question();
    let mut header = who(message.role.label(), message.ts, frame);
    if open {
        header = header.child(
            h_flex()
                .ml(px(6.))
                .gap(px(7.))
                .items_center()
                .text_size(px(12.))
                .text_color(p.accent)
                .child(div().size(px(7.)).rounded_full().bg(p.accent))
                .child("Waiting for your answer"),
        );
    }
    let show_header = !frame.continues || open;
    let mut column = v_flex().w(frame.measure).items_center();
    let mut text = v_flex()
        .w(frame.measure)
        .when(show_header, |el| el.child(header.mb(px(9.))));
    for (index, block) in blocks(&message.text).into_iter().enumerate() {
        let id = format!("{}-{index}", message.id);
        match block {
            Block::Prose(prose) => {
                text = text.child(prose_view(&id, prose, frame, Voice::Session));
            }
            Block::Code(parts) => {
                column = column.child(std::mem::replace(&mut text, v_flex().w(frame.measure)));
                column = column.child(figure(&id, &parts, frame));
            }
        }
    }
    column = column.child(text);
    let column = if open {
        column
            .border_l(px(3.))
            .border_color(p.accent)
            .pl(px(18.))
            .py(px(2.))
            .ml(px(-21.))
            .mt(px(22.))
    } else {
        column.mt(px(if show_header { 20. } else { 12. }))
    };
    column.into_any_element()
}

fn learner(message: &Message, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let note = match message.delivered {
        Some(false) => Some(format!(
            "Not delivered: {}",
            message.reason.as_deref().unwrap_or("opsi gave no reason")
        )),
        None => Some("Could not confirm that it arrived.".to_string()),
        Some(true) => None,
    };
    v_flex()
        .w(frame.measure)
        .pl(px(88.))
        .mt(px(14.))
        .child(
            div()
                .w_full()
                .px(px(16.))
                .py(px(13.))
                .rounded(px(12.))
                .bg(p.sunk)
                .when(message.delivered == Some(false), |el| el.opacity(0.7))
                .child(prose_view(
                    &message.id,
                    plain_as_markdown(&message.text),
                    frame,
                    Voice::Learner,
                )),
        )
        .when_some(note, |el, note| {
            el.child(
                div()
                    .mt(px(6.))
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(note),
            )
        })
        .into_any_element()
}

fn poke(message: &Message, frame: &Frame) -> AnyElement {
    let missed = if message.delivered == Some(false) {
        " · not delivered"
    } else {
        ""
    };
    div()
        .w(frame.measure)
        .mt(px(16.))
        .text_center()
        .text_size(px(12.5))
        .text_color(frame.palette.muted)
        .child(format!(
            "You asked the {} how it is going · {}{missed}",
            message.role.name(),
            clock(message.ts, frame.now)
        ))
        .into_any_element()
}

fn handoff(role: Role, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let line = || div().flex_1().h(px(1.)).bg(p.rule2);
    h_flex()
        .w(frame.measure)
        .mt(px(26.))
        .mb(px(8.))
        .gap(px(14.))
        .items_center()
        .text_size(px(13.))
        .text_color(p.muted)
        .child(line())
        .child(
            h_flex()
                .gap(px(4.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink2)
                        .child(format!("The {}", role.name())),
                )
                .child("takes it from here"),
        )
        .child(line())
        .into_any_element()
}

fn writing(role: Role, frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let dot = |opacity: f32| {
        div()
            .size(px(5.))
            .rounded_full()
            .bg(p.muted)
            .opacity(opacity)
    };
    h_flex()
        .w(frame.measure)
        .mt(px(22.))
        .gap(px(10.))
        .items_center()
        .text_size(px(13.))
        .text_color(p.muted)
        .child(
            h_flex()
                .gap(px(4.))
                .child(dot(0.45))
                .child(dot(0.7))
                .child(dot(0.95)),
        )
        .child(format!("The {} is writing", role.name()))
        .into_any_element()
}

fn left_off(card: Card, frame: &Frame) -> AnyElement {
    let Card {
        card,
        starting,
        error,
        on_start,
    } = card;
    let p = frame.palette;
    let title = if card.notes.is_empty() {
        "Next"
    } else {
        "Where you left off"
    };
    let notes = card.notes.iter().enumerate().map(|(index, note)| {
        h_flex()
            .items_start()
            .gap(px(11.))
            .child(
                div()
                    .mt(px(10.))
                    .ml(px(2.))
                    .size(px(5.))
                    .flex_none()
                    .rounded_full()
                    .bg(p.faint),
            )
            .child(div().flex_1().min_w_0().child(prose_view(
                &format!("note-{index}"),
                note.clone(),
                frame,
                Voice::Card,
            )))
    });
    let button = card.next.as_ref().map(|next| {
        let label = if starting {
            "Starting…".to_string()
        } else {
            start_words(next).0
        };
        div()
            .id("start-next")
            .px(px(18.))
            .py(px(12.))
            .rounded(px(9.))
            .bg(p.ink)
            .text_color(p.paper)
            .text_size(px(15.))
            .line_height(px(18.))
            .font_weight(FontWeight::MEDIUM)
            .when(!starting, |el| el.cursor_pointer().on_click(on_start))
            .when(starting, |el| el.opacity(0.6))
            .child(label)
    });
    let shadow = vec![BoxShadow {
        color: p.shadow,
        offset: point(px(0.), px(8.)),
        blur_radius: px(24.),
        spread_radius: px(0.),
        inset: false,
    }];
    v_flex()
        .w(frame.measure)
        .mt(px(16.))
        .px(px(22.))
        .py(px(20.))
        .rounded(px(14.))
        .border_1()
        .border_color(p.rule)
        .bg(p.raised)
        .shadow(shadow)
        .font_family(SANS)
        .child(
            h_flex()
                .justify_between()
                .items_baseline()
                .gap(px(12.))
                .child(
                    div()
                        .text_size(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.ink)
                        .child(title),
                )
                .when_some(card.subject.clone(), |el, subject| {
                    el.child(div().text_size(px(13.)).text_color(p.muted).child(subject))
                }),
        )
        .when(!card.notes.is_empty(), |el| {
            el.child(v_flex().mt(px(12.)).gap(px(4.)).children(notes))
        })
        .when_some(card.next.as_ref(), |el, next| {
            el.child(
                h_flex()
                    .mt(px(18.))
                    .gap(px(14.))
                    .items_center()
                    .children(button)
                    .child(
                        div()
                            .text_size(px(13.5))
                            .text_color(p.muted)
                            .child(start_words(next).1),
                    ),
            )
        })
        .when_some(error, |el, error| {
            el.child(
                div()
                    .mt(px(10.))
                    .text_size(px(13.))
                    .text_color(p.ink2)
                    .child(format!("Could not start it: {error}")),
            )
        })
        .into_any_element()
}

/// The Start button's words and the line beside it. A lesson's title is too long for a
/// button, so it moves beside it.
fn start_words(next: &DayStep) -> (String, String) {
    let lesson = next
        .start
        .as_ref()
        .and_then(|args| args.first())
        .is_some_and(|role| role == "tutor");
    if lesson {
        (
            "Start lesson".to_string(),
            format!("{} · {}", next.title, next.detail),
        )
    } else {
        (
            format!("Start {}", lower_first(&next.title)),
            next.detail.clone(),
        )
    }
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if chars.clone().next().is_some_and(char::is_lowercase) => {
            first.to_lowercase().chain(chars).collect()
        }
        Some(first) => std::iter::once(first).chain(chars).collect(),
        None => String::new(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Voice {
    /// A session: the serif at reading size.
    Session,
    Learner,
    Card,
}

fn prose_view(id: &str, text: String, frame: &Frame, voice: Voice) -> AnyElement {
    let p = frame.palette;
    let inline = StyleRefinement::default()
        .bg(if voice == Voice::Learner {
            p.raised
        } else {
            p.sunk
        })
        .rounded(px(4.))
        .px(px(5.))
        .font_family(MONO)
        .text_size(rems(0.84))
        .font_features(FontFeatures::disable_ligatures());
    let mut style = TextViewStyle::default().paragraph_gap(rems(0.7));
    style.is_dark = frame.dark;
    let (family, size, line) = match voice {
        Voice::Session => (SERIF, 17.5, 1.55),
        Voice::Learner => (SANS, 15.5, 1.55),
        Voice::Card => (SANS, 15., 1.6),
    };
    div()
        .w_full()
        .font_family(family)
        .text_size(px(size))
        .line_height(relative(line))
        .text_color(if voice == Voice::Card { p.ink2 } else { p.ink })
        .child(
            TextView::markdown(SharedString::from(id.to_string()), text)
                .selectable(true)
                .style(style)
                .inline_code_style(inline),
        )
        .into_any_element()
}

/// One code block of a figure: its info string and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub label: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Prose(String),
    /// Code blocks with nothing between them share one figure, such as code and the
    /// compiler's answer to it.
    Code(Vec<Part>),
}

pub fn blocks(body: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut prose = String::new();
    let mut code: Option<Part> = None;
    for line in body.lines() {
        let fence = line.trim_start().strip_prefix("```");
        match (&mut code, fence) {
            (None, Some(label)) => {
                if !prose.trim().is_empty() {
                    out.push(Block::Prose(prose.trim_matches('\n').to_string()));
                }
                prose.clear();
                code = Some(Part {
                    label: label.trim().to_string(),
                    code: String::new(),
                });
            }
            (Some(_), Some(_)) => {
                if let Some(mut part) = code.take() {
                    part.code.pop();
                    match out.last_mut() {
                        Some(Block::Code(parts)) => parts.push(part),
                        _ => out.push(Block::Code(vec![part])),
                    }
                }
            }
            (Some(part), None) => {
                part.code.push_str(line);
                part.code.push('\n');
            }
            (None, None) => {
                prose.push_str(line);
                prose.push('\n');
            }
        }
    }
    if let Some(mut part) = code {
        part.code.pop();
        out.push(Block::Code(vec![part]));
    }
    if !prose.trim().is_empty() {
        out.push(Block::Prose(prose.trim_matches('\n').to_string()));
    }
    out
}

fn figure(id: &str, parts: &[Part], frame: &Frame) -> AnyElement {
    let p = frame.palette;
    let sections = parts.iter().enumerate().map(|(index, part)| {
        let output = index > 0;
        let background = if output { p.output } else { p.code };
        let label = match part.label.as_str() {
            "" | "text" | "txt" | "plain" => None,
            label => Some(label.to_string()),
        };
        div()
            .relative()
            .w_full()
            .bg(background)
            .when(output, |el| el.border_t_1().border_color(p.rule))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-scroll-{index}")))
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex_none()
                            .px(px(16.))
                            .py(px(12.))
                            .whitespace_nowrap()
                            .font_family(MONO)
                            .font_features(FontFeatures::disable_ligatures())
                            .text_size(px(if output { 12.5 } else { 13. }))
                            .line_height(relative(1.5))
                            .text_color(if output { p.ink2 } else { p.ink })
                            .child(code_view(&format!("{id}-code-{index}"), part)),
                    ),
            )
            .when_some(label, |el, label| {
                el.child(
                    div()
                        .absolute()
                        .top(px(6.))
                        .right(px(8.))
                        .px(px(6.))
                        .py(px(3.))
                        .rounded(px(4.))
                        .bg(background)
                        .font_family(SANS)
                        .text_size(px(11.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.muted)
                        .child(label),
                )
            })
    });
    h_flex()
        .w(frame.wide)
        .justify_center()
        .my(px(12.))
        .child(
            v_flex()
                .min_w(frame.measure)
                .max_w(frame.wide)
                .rounded(px(9.))
                .border_1()
                .border_color(p.rule)
                .overflow_hidden()
                .children(sections),
        )
        .into_any_element()
}

fn code_view(id: &str, part: &Part) -> TextView {
    // The figure draws the label; a language here would make the view draw a second.
    let mut block = StyleRefinement::default();
    block.text.white_space = Some(WhiteSpace::Nowrap);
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
    let fence = "`".repeat(longest_backtick_run(&part.code).max(2) + 1);
    TextView::markdown(
        SharedString::from(id.to_string()),
        format!("{fence}\n{}\n{fence}", part.code),
    )
    .selectable(true)
    .style(TextViewStyle::default().code_block(block))
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// The learner's words, shown exactly as typed: every character Markdown could read as
/// markup is escaped, and each line break is kept.
pub fn plain_as_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (index, line) in text.lines().enumerate() {
        if index > 0 {
            out.push_str("\\\n");
        }
        for c in line.chars() {
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{Block, Part, blocks, plain_as_markdown};

    #[test]
    fn code_and_its_output_share_one_figure() {
        let body =
            "Look:\n\n```rust\nfn main() {}\n```\n\n```text\nerror[E0308]\n```\n\nThen this.";
        let found = blocks(body);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0], Block::Prose("Look:".into()));
        let Block::Code(parts) = &found[1] else {
            panic!("{found:?}")
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].label, "rust");
        assert_eq!(parts[0].code, "fn main() {}");
        assert_eq!(parts[1].code, "error[E0308]");
        assert_eq!(found[2], Block::Prose("Then this.".into()));
    }

    #[test]
    fn prose_between_code_blocks_splits_the_figures() {
        let body = "```\na\n```\nand\n```\nb\n```";
        let found = blocks(body);
        assert!(matches!(
            &found[..],
            [Block::Code(_), Block::Prose(_), Block::Code(_)]
        ));
    }

    #[test]
    fn an_unclosed_fence_still_shows_its_code() {
        assert_eq!(
            blocks("```rust\nlet x = 1;"),
            [Block::Code(vec![Part {
                label: "rust".into(),
                code: "let x = 1;".into()
            }])]
        );
    }

    #[test]
    fn the_learners_words_escape_every_markup_character() {
        assert_eq!(
            plain_as_markdown("*a* `b`\n# c"),
            "\\*a\\* \\`b\\`\\\n\\# c"
        );
    }
}
