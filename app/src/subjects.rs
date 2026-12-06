//! Draws the Subjects sheet: one subject's lessons by part, and the open lesson's level,
//! recall, reading and the evidence behind its level.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::home;
use crate::model::{self, Lesson, LessonDetail, NoLessons, Part};
use crate::theme::{Palette, SANS};
use crate::thread::{self, Frame, OnClick};
use crate::views::{MapTopic, Source};

/// Runs with a key: a subject's name, a lesson's `topic/node` or a link.
pub type OnKey = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// Steps backward (`-1`) or forward (`1`) through tabs or lessons.
pub type OnStep = Rc<dyn Fn(isize, &mut Window, &mut App) + 'static>;

/// Below this sheet width, Subjects shows one column at a time (list or lesson).
pub const ONE_COLUMN_BELOW: f32 = 900.;

pub fn single_column(sheet_width: f32) -> bool {
    sheet_width < ONE_COLUMN_BELOW
}

pub struct Sheet<'a> {
    pub topics: &'a [MapTopic],
    pub topic: &'a str,
    pub parts: Vec<Part>,
    /// The subject has no lessons: one pane in place of the list and the lesson.
    pub no_lessons: Option<NoLessons>,
    pub on_ask_dean: OnClick,
    pub on_resume: OnClick,
    pub resuming: bool,
    /// Why resuming it failed, in opsi's words.
    pub resume_error: Option<String>,
    pub open: Option<&'a str>,
    /// Whether the sheet is narrow enough to show list and detail one at a time.
    pub one_column: bool,
    /// In one-column mode, show the open lesson detail instead of the lesson list.
    pub showing_detail: bool,
    /// Scroll the active subject tab and selected lesson into view on this frame.
    pub reveal_open: bool,
    pub detail: Option<LessonDetail>,
    pub reading: &'a [Source],
    /// What the records say while there are none to list: still being read, could not
    /// be read, or none yet.
    pub no_records: String,
    pub tabs_scroll: ScrollHandle,
    pub list_scroll: ScrollHandle,
    pub detail_scroll: ScrollHandle,
    pub back_focus: FocusHandle,
    pub detail_focus: FocusHandle,
    pub tab_handles: &'a HashMap<String, FocusHandle>,
    pub lesson_handles: &'a HashMap<String, FocusHandle>,
    pub on_topic: OnKey,
    pub on_step_topic: OnStep,
    pub on_lesson: OnKey,
    pub on_step_lesson: OnStep,
    pub on_back: OnClick,
    pub on_link: OnKey,
    pub on_close: OnClick,
    pub hold: crate::hold::Control,
}

pub fn draw(sheet: Sheet, frame: &Frame) -> Div {
    let p = frame.palette;
    let Sheet {
        topics,
        topic,
        parts,
        no_lessons,
        on_ask_dean,
        on_resume,
        resuming,
        resume_error,
        open,
        one_column,
        showing_detail,
        reveal_open,
        detail,
        reading,
        no_records,
        tabs_scroll,
        list_scroll,
        detail_scroll,
        back_focus,
        detail_focus,
        tab_handles,
        lesson_handles,
        on_topic,
        on_step_topic,
        on_lesson,
        on_step_lesson,
        on_back,
        on_link,
        on_close,
        hold,
    } = sheet;
    let tabs_row = h_flex()
        .id("subject-tabs")
        .role(Role::TabList)
        .flex_1()
        .min_w_0()
        .overflow_x_scroll()
        .gap(px(4.))
        .children(topics.iter().map(|t| {
            let on = t.name == topic;
            let name = t.name.clone();
            let on_topic = on_topic.clone();
            let on_step_topic = on_step_topic.clone();
            let tab = div()
                .id(SharedString::from(format!("subject-{}", t.name)))
                .role(Role::Tab)
                .aria_selected(on)
                .flex_none()
                .max_w(px(240.))
                .truncate()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(7.))
                .text_size(px(14.))
                .line_height(px(14.))
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if on { p.ink } else { p.muted })
                .when(on, |el| el.bg(p.selected))
                .when(!on, |el| {
                    el.cursor_pointer()
                        .hover(|el| el.bg(p.hover).text_color(p.ink))
                        .active(|el| el.bg(p.selected).text_color(p.ink))
                })
                .child(t.title.clone())
                .when(on && reveal_open, |el| {
                    el.child(controls::reveal_in_scroll())
                });
            let tab = match tab_handles.get(&t.name) {
                Some(handle) => controls::focusable_roving(tab, handle, on, p.accent),
                None => controls::focusable(tab, false, p.accent),
            };
            tab.on_key_down(move |event: &KeyDownEvent, window, cx| {
                if event.keystroke.modifiers.modified() {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "left" => {
                        cx.stop_propagation();
                        on_step_topic(-1, window, cx);
                    }
                    "right" => {
                        cx.stop_propagation();
                        on_step_topic(1, window, cx);
                    }
                    _ => {}
                }
            })
            .when(!on, |el| {
                el.on_click(move |_, window, cx| on_topic(&name, window, cx))
            })
        }));
    let tabs = controls::scroll_x_with(tabs_scroll, tabs_row);
    let close = controls::with_shortcut(
        controls::quiet_button("close-subjects", "Close", p),
        "Close",
        model::KEY_CLOSE,
    )
    .on_click(on_close);
    let head_actions = h_flex().flex_none().items_center().gap(px(8.)).child(close);
    let head = h_flex()
        .gap(px(12.))
        .items_center()
        .px(px(24.))
        .pt(px(16.))
        .pb(px(14.))
        .border_b_1()
        .border_color(p.rule)
        .child(tabs)
        .child(head_actions);
    let sheet_scroll = if one_column && showing_detail {
        detail_scroll.clone()
    } else {
        list_scroll.clone()
    };
    let sheet = v_flex()
        .size_full()
        .rounded_t(px(14.))
        .bg(p.paper)
        .font_family(SANS)
        .text_color(p.ink)
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., 0.28),
            offset: point(px(0.), px(20.)),
            blur_radius: px(60.),
            spread_radius: px(0.),
            inset: false,
        }])
        .on_key_down(move |event: &KeyDownEvent, window, cx| {
            if controls::scroll_by_key(&sheet_scroll, event, window) {
                cx.stop_propagation();
            }
        })
        .child(head)
        .child(crate::hold::head_bar(hold, p));
    if let Some(empty) = no_lessons {
        let pane = Empty {
            empty,
            on_ask_dean,
            on_resume,
            resuming,
            resume_error,
        };
        return sheet.child(empty_pane(pane, frame));
    }
    let first_lesson_key = parts
        .iter()
        .flat_map(|part| part.lessons.iter())
        .next()
        .map(|lesson| lesson.key.as_str());
    let tab_target = open
        .filter(|key| {
            parts
                .iter()
                .flat_map(|part| part.lessons.iter())
                .any(|lesson| lesson.key == *key)
        })
        .or(first_lesson_key);
    let body = if one_column {
        if showing_detail && let Some(detail) = detail {
            let detail_keys = detail_scroll.clone();
            let content = v_flex()
                .id("lesson")
                .size_full()
                .overflow_y_scroll()
                .px(px(24.))
                .py(px(18.))
                .child(
                    h_flex().mb(px(14.)).child(
                        controls::with_focus(
                            controls::quiet_button("subjects-back", "← All lessons", p),
                            &back_focus,
                            false,
                        )
                        .on_click(on_back),
                    ),
                )
                .child(lesson_detail(detail, reading, &no_records, &on_link, p));
            div()
                .id("lesson-pane")
                .flex_1()
                .min_h_0()
                .w_full()
                .track_focus(&detail_focus)
                .focus_visible(move |s| s.shadow(controls::focus_ring(p.accent)))
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if controls::scroll_area_by_key(&detail_keys, event, window) {
                        cx.stop_propagation();
                    }
                })
                .child(controls::scroll_y_with(detail_scroll, content))
                .into_any_element()
        } else {
            let list_keys = list_scroll.clone();
            controls::scroll_y_with(
                list_scroll,
                lesson_list(
                    &parts,
                    open,
                    tab_target,
                    reveal_open,
                    lesson_handles,
                    &on_lesson,
                    &on_step_lesson,
                    p,
                )
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if controls::scroll_by_key(&list_keys, event, window) {
                        cx.stop_propagation();
                    }
                })
                .flex_1()
                .min_h_0()
                .w_full()
                .px(px(14.))
                .pt(px(8.))
                .pb(px(18.)),
            )
            .into_any_element()
        }
    } else {
        let list_keys = list_scroll.clone();
        let list = controls::scroll_y_with(
            list_scroll,
            lesson_list(
                &parts,
                open,
                tab_target,
                reveal_open,
                lesson_handles,
                &on_lesson,
                &on_step_lesson,
                p,
            )
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if controls::scroll_by_key(&list_keys, event, window) {
                    cx.stop_propagation();
                }
            })
            .w(relative(0.46))
            .min_w(px(360.))
            .max_w(px(470.))
            .flex_none()
            .h_full()
            .pl(px(14.))
            .pr(px(10.))
            .pt(px(8.))
            .pb(px(16.))
            .border_r_1()
            .border_color(p.rule),
        );
        let detail_keys = detail_scroll.clone();
        let right_content = v_flex()
            .id("lesson")
            .size_full()
            .overflow_y_scroll()
            .px(px(28.))
            .py(px(22.))
            .child(match detail {
                Some(detail) => {
                    lesson_detail(detail, reading, &no_records, &on_link, p).into_any_element()
                }
                None => div()
                    .text_size(px(14.))
                    .text_color(p.muted)
                    .child("Open a lesson to see its level and what it rests on.")
                    .into_any_element(),
            });
        let right = div()
            .id("lesson-pane")
            .flex_1()
            .min_w_0()
            .h_full()
            .track_focus(&detail_focus)
            .focus_visible(move |s| s.shadow(controls::focus_ring(p.accent)))
            .on_key_down(move |event: &KeyDownEvent, window, cx| {
                if controls::scroll_area_by_key(&detail_keys, event, window) {
                    cx.stop_propagation();
                }
            })
            .child(controls::scroll_y_with(detail_scroll, right_content));
        h_flex()
            .flex_1()
            .min_h_0()
            .items_start()
            .child(list)
            .child(right)
            .into_any_element()
    };
    sheet.child(body)
}

#[allow(clippy::too_many_arguments)]
fn lesson_list(
    parts: &[Part],
    open: Option<&str>,
    tab_target: Option<&str>,
    reveal_open: bool,
    lesson_handles: &HashMap<String, FocusHandle>,
    on_lesson: &OnKey,
    on_step_lesson: &OnStep,
    p: Palette,
) -> Stateful<Div> {
    v_flex()
        .id("lessons")
        .overflow_y_scroll()
        .children(parts.iter().map(|part| {
            v_flex()
                .child(
                    div()
                        .mt(px(16.))
                        .mb(px(6.))
                        .px(px(10.))
                        .text_size(px(12.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.muted)
                        .child(part.title.clone()),
                )
                .children(part.lessons.iter().map(|lesson| {
                    let is_open = open == Some(lesson.key.as_str());
                    let is_tab_stop = tab_target == Some(lesson.key.as_str());
                    row(
                        lesson,
                        is_open,
                        is_tab_stop,
                        is_open && reveal_open,
                        lesson_handles.get(&lesson.key),
                        on_lesson,
                        on_step_lesson,
                        p,
                    )
                }))
        }))
}

/// What the pane of a subject with no lessons shows and does.
struct Empty {
    empty: NoLessons,
    on_ask_dean: OnClick,
    on_resume: OnClick,
    resuming: bool,
    resume_error: Option<String>,
}

/// The one pane of a subject with no lessons: that it has none, the note from its last
/// session, asking the dean to plan it, and its hold with Resume when it is put off.
fn empty_pane(pane: Empty, frame: &Frame) -> Stateful<Div> {
    let p = frame.palette;
    let Empty {
        empty,
        on_ask_dean,
        on_resume,
        resuming,
        resume_error,
    } = pane;
    let note = empty.note.map(|note| {
        let from = note.from.clone().map(|from| {
            let mut chars = from.chars();
            chars
                .next()
                .map(|first| first.to_uppercase().chain(chars).collect::<String>())
                .unwrap_or_default()
        });
        v_flex()
            .mt(px(20.))
            .child(
                div()
                    .text_size(px(12.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .child("Where you left off"),
            )
            .when_some(from, |el, from| {
                el.child(
                    div()
                        .mt(px(2.))
                        .text_size(px(13.))
                        .text_color(p.muted)
                        .child(from),
                )
            })
            .child(div().mt(px(8.)).child(home::note_lines(&note, frame)))
    });
    let action = |text: &str, button: Stateful<Div>| {
        h_flex()
            .mt(px(14.))
            .gap(px(14.))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.))
                    .line_height(relative(1.45))
                    .text_color(p.ink2)
                    .child(text.to_string()),
            )
            .child(button)
    };
    v_flex()
        .id("no-lessons")
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .px(px(28.))
        .py(px(22.))
        .child(
            v_flex()
                .max_w(px(640.))
                .child(
                    div()
                        .text_size(px(20.))
                        .line_height(relative(1.25))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("No lessons yet."),
                )
                .children(note)
                .child(div().mt(px(20.)).h(px(1.)).bg(p.rule))
                .child(action(
                    "The dean plans a subject's lessons. Ask the dean to plan this one.",
                    controls::quiet_button("ask-dean-to-plan", "Ask the dean", p)
                        .on_click(on_ask_dean),
                ))
                .when_some(empty.held, |el, held| {
                    el.child(action(
                        &held,
                        controls::quiet_button_state(
                            "resume-subject",
                            if resuming { "Resuming…" } else { "Resume" },
                            false,
                            resuming,
                            p,
                        )
                        .when(!resuming, |el| el.on_click(on_resume)),
                    ))
                })
                .when_some(resume_error, |el, error| {
                    el.child(
                        div()
                            .mt(px(8.))
                            .text_size(px(13.))
                            .text_color(p.ink2)
                            .child(format!("Could not resume it: {error}")),
                    )
                }),
        )
}

fn pips(level: u8, fading: bool, open: bool, group: SharedString, p: Palette) -> Div {
    h_flex()
        .w(px(58.))
        .flex_none()
        .gap(px(3.))
        .children((1..=5).map(|step| {
            let filled = step <= level;
            let group = group.clone();
            div()
                .flex_1()
                .h(px(6.))
                .rounded(px(2.))
                .map(|el| match (filled, fading) {
                    (true, true) => el.border(px(1.5)).border_color(p.ink2),
                    (true, false) => el.bg(p.ink2),
                    (false, _) if open => el.bg(p.paper),
                    (false, _) => el.bg(p.rule2).group_hover(group, |el| el.bg(p.paper)),
                })
        }))
}

#[allow(clippy::too_many_arguments)]
fn row(
    lesson: &Lesson,
    open: bool,
    tab_stop: bool,
    reveal: bool,
    handle: Option<&FocusHandle>,
    on_lesson: &OnKey,
    on_step_lesson: &OnStep,
    p: Palette,
) -> Stateful<Div> {
    let key = lesson.key.clone();
    let on_lesson = on_lesson.clone();
    let on_step_lesson = on_step_lesson.clone();
    let row_id = SharedString::from(format!("lesson-{}", lesson.key));
    let inline_waits = lesson.waits_inline();
    let waits_below = !lesson.waits.is_empty() && !inline_waits;
    let el = v_flex()
        .id(row_id.clone())
        .group(row_id.clone())
        .role(Role::Button)
        .aria_selected(open)
        .w_full()
        .px(px(10.))
        .py(px(8.))
        .rounded(px(8.))
        .text_size(px(14.))
        .text_color(if open { p.ink2 } else { p.muted })
        .cursor_pointer()
        .when(open, |el| el.bg(p.selected))
        .when(!open, |el| el.hover(|el| el.bg(p.hover).text_color(p.ink2)))
        .active(|el| el.bg(p.selected).text_color(p.ink2))
        .child(
            h_flex()
                .w_full()
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(relative(1.3))
                        .text_color(p.ink)
                        .child(lesson.title.clone()),
                )
                .child(div().flex_none().mt(px(6.)).child(pips(
                    lesson.level,
                    lesson.fading,
                    open,
                    row_id.clone(),
                    p,
                ))),
        )
        .child(
            h_flex()
                .w_full()
                .mt(px(3.))
                .items_baseline()
                .justify_between()
                .gap(px(10.))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.5))
                        .when(lesson.fading, |el| el.italic())
                        .child(lesson.standing.clone()),
                )
                .when(inline_waits, |el| {
                    el.child(
                        div()
                            .flex_none()
                            .text_size(px(12.5))
                            .when(lesson.now, |el| {
                                el.text_color(p.ink).font_weight(FontWeight::MEDIUM)
                            })
                            .child(lesson.waits.clone()),
                    )
                }),
        )
        .when(waits_below, |el| {
            el.child(
                div()
                    .mt(px(2.))
                    .text_size(px(12.5))
                    .line_height(relative(1.35))
                    .when(lesson.now, |el| {
                        el.text_color(p.ink).font_weight(FontWeight::MEDIUM)
                    })
                    .child(lesson.waits.clone()),
            )
        })
        .when(reveal, |el| el.child(controls::reveal_in_scroll()));
    let el = match handle {
        Some(handle) => controls::focusable_roving(el, handle, tab_stop, p.accent),
        None => controls::focusable(el, false, p.accent),
    };
    el.on_key_down(move |event: &KeyDownEvent, window, cx| {
        if event.keystroke.modifiers.modified() {
            return;
        }
        match event.keystroke.key.as_str() {
            "up" => {
                cx.stop_propagation();
                on_step_lesson(-1, window, cx);
            }
            "down" => {
                cx.stop_propagation();
                on_step_lesson(1, window, cx);
            }
            _ => {}
        }
    })
    .on_click(move |_, window, cx| on_lesson(&key, window, cx))
}

fn lesson_detail(
    detail: LessonDetail,
    reading: &[Source],
    no_records: &str,
    on_link: &OnKey,
    p: Palette,
) -> Div {
    let links: Vec<Stateful<Div>> = reading
        .iter()
        .enumerate()
        .filter_map(|(index, source)| {
            let url = source.url.clone().filter(|url| model::web_link(url))?;
            let on_link = on_link.clone();
            let tip = url.clone();
            Some(
                controls::external_link(("reading", index), &source.text, false, p)
                    .max_w_full()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(7.))
                    .border_1()
                    .border_color(p.rule2)
                    .bg(p.raised)
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(12.5))
                    .tooltip(move |window, cx| thread::web_tooltip(&tip, window, cx))
                    .on_click(move |_, window, cx| on_link(&url, window, cx)),
            )
        })
        .collect();
    let ladder = h_flex()
        .items_start()
        .gap(px(4.))
        .mt(px(18.))
        .mb(px(6.))
        .children((1..=5).map(|step| {
            let filled = step <= detail.level;
            div()
                .flex_1()
                .min_w_0()
                .pt(px(6.))
                .border_t(px(4.))
                .border_color(if filled { p.ink2 } else { p.rule2 })
                .text_size(px(11.5))
                .line_height(relative(1.25))
                .text_color(if filled { p.ink } else { p.muted })
                .when(step == detail.level, |el| {
                    el.font_weight(FontWeight::SEMIBOLD)
                })
                .child(model::level_words(step))
        }));
    let evidence = detail.evidence.iter().map(|line| {
        h_flex()
            .items_start()
            .gap(px(12.))
            .py(px(8.))
            .border_b_1()
            .border_color(p.rule)
            .text_size(px(13.5))
            .line_height(relative(1.4))
            .child(
                div()
                    .w(px(78.))
                    .flex_none()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(line.date.clone()),
            )
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_color(if line.counted { p.ink } else { p.muted })
                            .child(line.what.clone()),
                    )
                    .when(!line.how.is_empty(), |el| {
                        el.child(
                            div()
                                .mt(px(1.))
                                .text_size(px(12.5))
                                .text_color(p.muted)
                                .child(line.how.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .text_color(if line.counted { p.ink2 } else { p.muted })
                    .child(line.level.clone()),
            )
    });
    v_flex()
        .child(
            div()
                .text_size(px(20.))
                .line_height(relative(1.25))
                .font_weight(FontWeight::SEMIBOLD)
                .child(detail.title.clone()),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(px(14.))
                .text_color(p.muted)
                .child(detail.summary.clone()),
        )
        .children(
            [detail.requires.clone(), detail.target.clone()]
                .into_iter()
                .flatten()
                .map(|line| {
                    div()
                        .mt(px(4.))
                        .text_size(px(14.))
                        .text_color(p.ink2)
                        .child(line)
                }),
        )
        .when(!links.is_empty(), |el| {
            el.child(h_flex().flex_wrap().gap(px(8.)).mt(px(12.)).children(links))
        })
        .child(ladder)
        .child(
            div()
                .mt(px(16.))
                .mb(px(8.))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .child("Where the level comes from"),
        )
        .child(
            v_flex()
                .border_t_1()
                .border_color(p.rule)
                .children(evidence)
                .when(detail.evidence.is_empty(), |el| {
                    el.child(
                        div()
                            .py(px(8.))
                            .text_size(px(13.5))
                            .text_color(p.muted)
                            .child(no_records.to_string()),
                    )
                }),
        )
}

#[cfg(test)]
mod tests {
    use super::{ONE_COLUMN_BELOW, single_column};

    #[test]
    fn single_column_switches_strictly_below_nine_hundred() {
        assert!(single_column(ONE_COLUMN_BELOW - 1.));
        assert!(!single_column(ONE_COLUMN_BELOW));
        assert!(single_column(872.));
        assert!(!single_column(1252.));
    }
}
