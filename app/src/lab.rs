//! Draws the lab drawer: the task with the lab folder and the check, the last check and
//! what the checker printed, the reading, and the worked example.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::day;
use crate::model::{self, CheckWords, LabCard};
use crate::theme::{MONO, Palette, SANS};
use crate::thread::{
    self, Block, CopyButton, FIGURE, Figure, Frame, OUTPUT_SIZE, OnClick, Part, Voice,
};
use crate::views::Source;

/// Opens a reading's link.
pub type OnLink = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// The drawer's padding on each side.
const INSET: f32 = 20.;
/// The tallest the checker's output stands before it scrolls.
const OUTPUT_HEIGHT: f32 = 260.;

pub struct Drawer<'a> {
    /// None until `opsi lab` has answered.
    pub card: Option<LabCard>,
    /// Why `opsi lab` could not be read.
    pub error: Option<&'a str>,
    pub readings: &'a [Source],
    pub checking: bool,
    pub stopping: bool,
    /// Why the last check the learner ran did not finish, in opsi's words.
    pub check_error: Option<String>,
    pub width: f32,
    /// Over the thread, with a Close button, rather than beside it.
    pub sheet: bool,
    /// The output's scroll, which opens at its end, where test runners sum up.
    pub output_scroll: ScrollHandle,
    pub on_folder: OnClick,
    pub on_check: OnClick,
    pub on_stop: OnClick,
    pub on_link: OnLink,
    pub on_close: OnClick,
}

pub fn drawer(d: Drawer, frame: &Frame) -> Stateful<Div> {
    let p = frame.palette;
    let inner = px(d.width - 2. * INSET);
    let head = h_flex()
        .justify_between()
        .items_center()
        .child(day::label("Lab", p).mb_0())
        .when(d.sheet, |el| {
            el.child(thread::quiet_button("lab-close", "Close", p).on_click(d.on_close))
        });
    let mut col = v_flex()
        .id("lab-drawer")
        .w(px(d.width))
        .h_full()
        .flex_none()
        .overflow_y_scroll()
        .bg(p.column)
        .border_l_1()
        .border_color(p.rule)
        .px(px(INSET))
        .pt(px(18.))
        .pb(px(24.))
        .gap(px(10.))
        .font_family(SANS)
        .text_size(px(14.))
        .line_height(relative(1.45))
        .text_color(p.ink)
        .child(head);

    let Some(card) = d.card else {
        let words = match d.error {
            Some(error) => format!("The lab could not be read: {error}"),
            None => "Reading the lab…".to_string(),
        };
        return col.child(div().text_size(px(13.)).text_color(p.muted).child(words));
    };

    let buttons = h_flex()
        .flex_wrap()
        .gap(px(6.))
        .when(card.folder, |el| {
            el.child(
                thread::quiet_button("lab-folder", "Open the lab folder", p).on_click(d.on_folder),
            )
        })
        .when(card.can_check && !d.checking, |el| {
            el.child(thread::quiet_button("lab-check", "Run the check", p).on_click(d.on_check))
        })
        .when(d.checking, |el| {
            let label = if d.stopping {
                "Stopping the check…"
            } else {
                "Running the check…"
            };
            el.child(busy(label, p)).when(!d.stopping, |el| {
                el.child(thread::quiet_button("lab-stop", "Stop", p).on_click(d.on_stop))
            })
        });
    let task_voice = Voice {
        family: SANS,
        size: 14.,
        line: 1.5,
        ink: p.ink2,
        code: p.sunk,
    };
    let task = v_flex()
        .p(px(16.))
        .gap(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(p.rule)
        .bg(p.raised)
        .child(
            div()
                .text_size(px(15.))
                .line_height(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(card.title.clone()),
        )
        .when_some(card.task.clone(), |el, task| {
            el.child(thread::prose("lab-task", task, task_voice, frame))
        })
        .when_some(card.missing, |el, missing| {
            el.child(div().text_size(px(13.)).text_color(p.muted).child(missing))
        })
        .child(buttons)
        .when_some(d.check_error, |el, error| {
            el.child(div().text_size(px(13.)).text_color(p.ink2).child(error))
        })
        .child(last_check(
            card.last.as_ref(),
            px(d.width - 2. * INSET - 34.),
            d.output_scroll,
            frame,
        ));
    col = col.child(task);

    if !d.readings.is_empty() {
        col = col.child(day::label("Reading", p).mt(px(14.)).mb_0());
        for (index, source) in d.readings.iter().enumerate() {
            col = col.child(reading(index, source, d.on_link.clone(), frame));
        }
    }

    if let Some((title, body)) = card.example {
        let label = match title {
            Some(title) => format!("Worked example · {title}"),
            None => "Worked example".to_string(),
        };
        col = col.child(day::label(&label, p).mt(px(14.)).mb_0());
        col = col.child(example(&body, inner, frame));
    }
    col
}

/// A button's place while what it started runs: its words, and no click.
fn busy(label: &'static str, p: Palette) -> Div {
    div()
        .flex_none()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.rule)
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.muted)
        .child(label)
}

/// The last check: passed or not, when, how it was recorded, and what the checker
/// printed.
fn last_check(
    last: Option<&CheckWords>,
    inner: Pixels,
    scroll: ScrollHandle,
    frame: &Frame,
) -> Div {
    let p = frame.palette;
    let block = v_flex()
        .mt(px(4.))
        .pt(px(12.))
        .gap(px(4.))
        .border_t_1()
        .border_color(p.rule);
    let Some(last) = last else {
        return block.child(
            div()
                .text_size(px(13.))
                .text_color(p.muted)
                .child("Not checked yet."),
        );
    };
    block
        .child(
            h_flex()
                .justify_between()
                .items_baseline()
                .gap(px(8.))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(last.passed, |el| el.text_color(p.pass))
                        .child(last.verdict),
                )
                .child(
                    div()
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(last.when.clone()),
                ),
        )
        .child(
            div()
                .text_size(px(12.5))
                .text_color(p.muted)
                .child(last.how),
        )
        .when(!last.output.is_empty(), |el| {
            el.child(
                div()
                    .mt(px(6.))
                    .child(output(&last.output, inner, scroll, frame)),
            )
        })
}

/// What the checker printed, in a figure that scrolls both ways and keeps its Copy
/// button in the corner.
fn output(text: &str, inner: Pixels, scroll: ScrollHandle, frame: &Frame) -> Div {
    let p = frame.palette;
    let part = Part {
        label: String::new(),
        code: text.to_string(),
    };
    div()
        .group(FIGURE)
        .relative()
        .w(inner)
        .rounded(px(9.))
        .border_1()
        .border_color(p.rule)
        .bg(p.output)
        .overflow_hidden()
        .child(
            div()
                .id("lab-output")
                .track_scroll(&scroll)
                .max_h(px(OUTPUT_HEIGHT))
                .overflow_scroll()
                .child(
                    div()
                        .flex_none()
                        .w(px(thread::part_width(&part, true) - 2.))
                        .min_w(relative(1.))
                        .px(px(14.))
                        .py(px(10.))
                        .whitespace_nowrap()
                        .font_family(MONO)
                        .font_features(FontFeatures::disable_ligatures())
                        .text_size(px(OUTPUT_SIZE))
                        .line_height(relative(1.5))
                        .text_color(p.ink2)
                        .child(thread::code_view(
                            "lab-output-code",
                            &part,
                            p.ink2,
                            OUTPUT_SIZE,
                            frame,
                        )),
                ),
        )
        .child(
            div()
                .absolute()
                .top(px(6.))
                .right(px(8.))
                .font_family(SANS)
                .text_size(px(11.5))
                .line_height(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .child(CopyButton {
                    id: "lab-output-copy".into(),
                    text: thread::copied_text(&part).to_string(),
                    ground: p.output,
                    ink: p.ink,
                    hover: p.rule,
                }),
        )
}

/// One reading: its words, its site, and an arrow for a link, which opens on a click.
fn reading(index: usize, source: &Source, on_link: OnLink, frame: &Frame) -> Stateful<Div> {
    let p = frame.palette;
    let site = source.url.as_deref().and_then(model::site);
    let url = source.url.clone();
    h_flex()
        .id(("lab-reading", index))
        .px(px(14.))
        .py(px(10.))
        .gap(px(10.))
        .items_center()
        .rounded(px(9.))
        .border_1()
        .border_color(p.rule)
        .bg(p.raised)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(source.text.clone()),
                )
                .when_some(site, |el, site| {
                    el.child(
                        div()
                            .text_size(px(12.5))
                            .text_color(p.muted)
                            .child(site.to_string()),
                    )
                }),
        )
        .when_some(url, |el, url| {
            el.cursor_pointer()
                .hover(|el| el.bg(p.hover))
                .on_click(move |_, window, cx| on_link(&url, window, cx))
                .child(div().flex_none().text_color(p.muted).child("↗"))
        })
}

/// The worked example: its prose and its code, set to the drawer's width.
fn example(body: &str, inner: Pixels, frame: &Frame) -> Div {
    let p = frame.palette;
    let voice = Voice {
        family: SANS,
        size: 14.,
        line: 1.5,
        ink: p.ink2,
        code: p.sunk,
    };
    let look = Figure {
        code: p.raised,
        output: p.output,
        ink: p.ink,
        output_ink: p.ink2,
        rule: p.rule,
        label: p.muted,
        narrowest: inner,
        widest: inner,
    };
    let mut col = v_flex().gap(px(10.));
    for (index, block) in thread::blocks(body).into_iter().enumerate() {
        let id = format!("lab-example-{index}");
        col = col.child(match block {
            Block::Prose(text) => thread::prose(&id, text, voice, frame),
            Block::Code(parts) => thread::code_figure(&id, &parts, look, frame),
        });
    }
    col
}
