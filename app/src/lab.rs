//! Draws the lab drawer: the task with the lab folder and the check, the last check and
//! what the checker printed, the reading, and the worked example.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::day;
use crate::markdown::{self, Block, Part};
use crate::model::{self, CheckWords, LabCard};
use crate::theme::{Ground, MONO, SANS};
use crate::thread::{self, CopyButton, Figure, Frame, OUTPUT_SIZE, OnClick, Voice, figure_head};
use crate::views::Source;

/// Opens a reading's link.
pub type OnLink = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// The drawer's padding on each side.
const INSET: f32 = 20.;
/// The tallest the checker's output stands before it scrolls.
const OUTPUT_HEIGHT: f32 = 260.;

/// The drawer's contents, worked out once for each read of the lab rather than on every
/// frame: the checker's output alone may be 64 KiB.
pub struct Prepared {
    pub card: LabCard,
    output: Option<Output>,
    /// The worked example's label and blocks.
    example: Option<(String, Vec<Block>)>,
}

/// What the checker printed, ready to draw: fenced for the code view, which keeps the
/// text it is handed again without reading it again; as Copy puts it on the clipboard;
/// and how wide its longest line sets.
struct Output {
    fenced: SharedString,
    copied: SharedString,
    width: f32,
}

pub fn prepare(mut card: LabCard) -> Prepared {
    let output = card.last.as_mut().and_then(|last| {
        let part = Part {
            label: String::new(),
            code: std::mem::take(&mut last.output),
        };
        (!part.code.is_empty()).then(|| Output {
            fenced: thread::fenced(&part),
            copied: markdown::copied_text(&part).to_string().into(),
            width: thread::part_width(&part, true),
        })
    });
    let example = card.example.take().map(|(title, body)| {
        let label = match title {
            Some(title) => format!("Worked example · {title}"),
            None => "Worked example".to_string(),
        };
        (label, markdown::figures(&body))
    });
    Prepared {
        card,
        output,
        example,
    }
}

pub struct Drawer<'a> {
    /// None until `opsi lab` has answered.
    pub prepared: Option<&'a Prepared>,
    /// Why the latest read of `opsi lab` failed; what shows is from the read before.
    pub error: Option<&'a str>,
    pub readings: &'a [Source],
    pub checking: bool,
    pub stopping: bool,
    /// The lesson whose check runs now, when it is another lesson's: one check runs at a
    /// time.
    pub elsewhere: Option<&'a str>,
    /// What opsi said of the check the learner ran last: why it did not finish, or its
    /// notes and warnings.
    pub check_said: &'a [String],
    pub width: f32,
    /// Over the thread, with a Close button, rather than beside it.
    pub sheet: bool,
    /// The drawer's scroll, for PageDown and PageUp.
    pub drawer_scroll: ScrollHandle,
    /// The output's scroll, which opens at its end, where test runners sum up.
    pub output_scroll: ScrollHandle,
    pub output_scroll_bottom: Rc<Cell<bool>>,
    pub close_focus: FocusHandle,
    pub check_focus: FocusHandle,
    pub stop_focus: FocusHandle,
    pub output_focus: FocusHandle,
    pub on_folder: OnClick,
    pub on_check: OnClick,
    pub on_stop: OnClick,
    pub on_link: OnLink,
    pub on_close: OnClick,
}

pub fn drawer(d: Drawer, frame: &Frame) -> Div {
    let p = frame.palette;
    let inner = px(d.width - 2. * INSET);
    let head = h_flex()
        .justify_between()
        .items_center()
        .child(day::label("Lab", p).mb_0())
        .when(d.sheet, |el| {
            el.child(
                controls::with_focus(
                    controls::with_shortcut(
                        controls::quiet_button("lab-close", "Close", p),
                        "Close",
                        model::KEY_CLOSE,
                    ),
                    &d.close_focus,
                    false,
                )
                .on_click(d.on_close),
            )
        });
    let frame_shell = |scroll: ScrollHandle, content: Div| {
        div()
            .w(px(d.width))
            .h_full()
            .flex_none()
            .bg(p.column)
            .border_l_1()
            .border_color(p.rule)
            .font_family(SANS)
            .text_size(px(14.))
            .line_height(relative(1.45))
            .text_color(p.ink)
            .child(controls::scroll_y("lab-drawer", scroll, content))
    };
    let mut col = v_flex()
        .w_full()
        .px(px(INSET))
        .pt(px(18.))
        .pb(px(24.))
        .gap(px(10.))
        .child(head);

    let Some(prepared) = d.prepared else {
        let words = match d.error {
            Some(error) => format!("The lab could not be read: {error}"),
            None => "Reading the lab…".to_string(),
        };
        return frame_shell(
            d.drawer_scroll,
            col.child(div().text_size(px(13.)).text_color(p.muted).child(words)),
        );
    };
    if let Some(error) = d.error {
        col = col.child(div().text_size(px(13.)).text_color(p.ink2).child(format!(
            "The lab could not be read again: {error}. This is from before."
        )));
    }
    let card = &prepared.card;

    let buttons = h_flex()
        .flex_wrap()
        .gap(px(6.))
        .when(card.folder, |el| {
            el.child(
                controls::quiet_button("lab-folder", "Open the lab folder", p)
                    .on_click(d.on_folder),
            )
        })
        .when(
            card.can_check && !d.checking && d.elsewhere.is_none(),
            |el| {
                el.child(
                    controls::with_focus(
                        controls::quiet_button("lab-check", "Run the check", p),
                        &d.check_focus,
                        false,
                    )
                    .on_click(d.on_check),
                )
            },
        )
        .when_some(d.elsewhere.filter(|_| card.can_check), |el, title| {
            el.child(controls::quiet_button_state(
                "lab-busy",
                &format!("Checking “{title}”…"),
                false,
                true,
                p,
            ))
        })
        .when(d.checking, |el| {
            let label = if d.stopping {
                "Stopping the check…"
            } else {
                "Running the check…"
            };
            el.child(controls::quiet_button_state(
                "lab-busy", label, false, true, p,
            ))
            .when(!d.stopping, |el| {
                el.child(
                    controls::with_focus(
                        controls::quiet_button("lab-stop", "Stop", p),
                        &d.stop_focus,
                        false,
                    )
                    .on_click(d.on_stop),
                )
            })
        });
    let task = task_box(card, true, frame)
        .child(buttons)
        .children(d.check_said.iter().map(|line| {
            div()
                .text_size(px(13.))
                .text_color(p.ink2)
                .child(line.clone())
        }))
        .child(last_check(
            card.last.as_ref(),
            prepared.output.as_ref(),
            px(d.width - 2. * INSET - 34.),
            d.output_scroll,
            d.output_scroll_bottom,
            d.output_focus,
            frame,
        ));
    col = col.child(task);

    if !d.readings.is_empty() {
        col = col.child(day::label("Reading", p).mt(px(14.)).mb_0());
        for (index, source) in d.readings.iter().enumerate() {
            col = col.child(reading(index, source, d.on_link.clone(), frame));
        }
    }

    if let Some((label, blocks)) = &prepared.example {
        col = col.child(day::label(label, p).mt(px(14.)).mb_0());
        col = col.child(example(blocks, inner, frame));
    }
    frame_shell(d.drawer_scroll, col)
}

/// The task, under its heading when `titled`, or why there is none yet, in the box the
/// drawer adds its buttons and the last check to.
pub fn task_box(card: &LabCard, titled: bool, frame: &Frame) -> Div {
    let p = frame.palette;
    let task_voice = Voice {
        family: SANS,
        size: 14.,
        line: 1.5,
        ink: p.ink2,
        code: p.sunk,
        ground: Ground::Page,
    };
    v_flex()
        .p(px(16.))
        .gap(px(10.))
        .rounded(px(10.))
        .border_1()
        .border_color(p.rule)
        .bg(p.raised)
        .when(titled, |el| {
            el.child(
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(card.title.clone()),
            )
        })
        .when_some(card.task.clone(), |el, task| {
            el.child(thread::prose("lab-task", task, task_voice, frame))
        })
        .when_some(card.missing.clone(), |el, missing| {
            el.child(div().text_size(px(13.)).text_color(p.muted).child(missing))
        })
}

/// The last check: passed or not, when, how it was recorded, and what the checker
/// printed.
fn last_check(
    last: Option<&CheckWords>,
    output: Option<&Output>,
    inner: Pixels,
    scroll: ScrollHandle,
    scroll_bottom: Rc<Cell<bool>>,
    output_focus: FocusHandle,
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
                .text_color(if last.recorded { p.muted } else { p.ink2 })
                .child(last.how),
        )
        .when_some(output, |el, output| {
            el.child(div().mt(px(6.)).child(output_figure(
                output,
                inner,
                scroll,
                scroll_bottom,
                output_focus,
                frame,
            )))
        })
}

/// What the checker printed, under its Output header and Copy button.
fn output_figure(
    output: &Output,
    inner: Pixels,
    scroll: ScrollHandle,
    scroll_bottom: Rc<Cell<bool>>,
    output_focus: FocusHandle,
    frame: &Frame,
) -> Div {
    let p = frame.palette;
    let scroll_keys = scroll.clone();
    let header = figure_head(
        "Output",
        p.rule,
        p.muted,
        CopyButton {
            id: "lab-output-copy".into(),
            text: output.copied.clone(),
            ground: p.output,
            ink: p.ink,
            hover: p.hover,
            on: Ground::Page,
        },
    );
    let clipped = output.width > f32::from(inner);
    let pane = controls::focusable_region(
        div().id("lab-output-pane").relative(),
        &output_focus,
        false,
        p.accent,
        px(0.),
    )
    .on_key_down(move |event: &KeyDownEvent, window, cx| {
        if controls::scroll_area_by_key(&scroll_keys, event, window) {
            cx.stop_propagation();
        }
    })
    .child(controls::scroll_to_bottom(
        scroll.clone(),
        scroll_bottom,
        div()
            .id("lab-output")
            .track_scroll(&scroll)
            .max_h(px(OUTPUT_HEIGHT))
            .overflow_scroll()
            .child(
                div()
                    .flex_none()
                    .w(px(output.width - 2.))
                    .min_w(relative(1.))
                    .px(px(14.))
                    .py(px(10.))
                    .whitespace_nowrap()
                    .font_family(MONO)
                    .font_features(FontFeatures::disable_ligatures())
                    .text_size(px(OUTPUT_SIZE))
                    .line_height(relative(1.5))
                    .text_color(p.ink2)
                    .child(thread::fenced_view(
                        "lab-output-code",
                        output.fenced.clone(),
                        "",
                        p.ink2,
                        OUTPUT_SIZE,
                        frame,
                    )),
            ),
    ))
    .when(clipped, |el| {
        el.child(
            div()
                .absolute()
                .top_0()
                .right_0()
                .bottom_0()
                .w(px(48.))
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(p.output.opacity(0.), 0.),
                    linear_color_stop(p.output, 1.),
                )),
        )
    });
    v_flex()
        .w(inner)
        .rounded(px(9.))
        .border_1()
        .border_color(p.rule)
        .bg(p.output)
        .overflow_hidden()
        .child(header)
        .child(pane)
}

/// One reading: its words, its site, and an arrow for a link, which opens on a click.
pub fn reading(index: usize, source: &Source, on_link: OnLink, frame: &Frame) -> Stateful<Div> {
    let p = frame.palette;
    let site = source.url.as_deref().and_then(model::site);
    let url = source.url.clone().filter(|url| model::web_link(url));
    let el = h_flex()
        .id(("lab-reading", index))
        .px(px(14.))
        .py(px(10.))
        .gap(px(10.))
        .items_center()
        .rounded(px(9.))
        .border_1()
        .border_color(p.rule)
        .bg(p.raised)
        .text_color(p.muted)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child(source.text.clone()),
                )
                .when_some(site, |el, site| {
                    el.child(div().text_size(px(12.5)).child(site.to_string()))
                }),
        );
    match url {
        Some(url) => {
            let tip = url.clone();
            controls::focusable(
                el.role(Role::Link)
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover).text_color(p.ink2))
                    .active(|el| el.bg(p.selected).text_color(p.ink2))
                    .tooltip(move |window, cx| thread::web_tooltip(&tip, window, cx))
                    .child(div().flex_none().child("↗")),
                false,
                p.accent,
            )
            .on_click(move |_, window, cx| on_link(&url, window, cx))
        }
        None => el,
    }
}

/// The worked example: its prose and its code, set to the drawer's width.
fn example(blocks: &[Block], inner: Pixels, frame: &Frame) -> Div {
    let p = frame.palette;
    let voice = Voice {
        family: SANS,
        size: 14.,
        line: 1.5,
        ink: p.ink2,
        code: p.sunk,
        ground: Ground::Page,
    };
    let look = Figure {
        code: p.raised,
        output: p.output,
        ink: p.ink,
        output_ink: p.ink2,
        rule: p.rule,
        label: p.muted,
        ground: Ground::Page,
        narrowest: inner,
        widest: inner,
    };
    let mut col = v_flex().gap(px(10.));
    for (index, block) in blocks.iter().enumerate() {
        let id = format!("lab-example-{index}");
        col = col.child(match block {
            Block::Prose(text) => thread::prose(&id, text.clone(), voice, frame),
            Block::Code(parts) => thread::code_figure(&id, parts, look, frame),
            Block::Hint(words) => thread::hint(&id, words, voice, look, frame),
            Block::Math(formula) => thread::formula_figure(&id, formula, voice, look, frame),
            Block::File { .. } => div().into_any_element(),
        });
    }
    col
}
