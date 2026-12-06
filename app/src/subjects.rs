//! Draws the Subjects sheet: one subject's lessons by part, and the open lesson's level,
//! recall, reading and the evidence behind its level.

use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::home;
use crate::model::{self, Lesson, LessonDetail, NoLessons, Part};
use crate::theme::{Palette, SANS};
use crate::thread::{self, Frame, OnClick, quiet_button};
use crate::views::{MapTopic, Source};

/// Runs with a key: a subject's name, a lesson's `topic/node` or a link.
pub type OnKey = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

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
    pub detail: Option<LessonDetail>,
    pub reading: &'a [Source],
    /// What the records say while there are none to list: still being read, could not
    /// be read, or none yet.
    pub no_records: String,
    pub on_topic: OnKey,
    pub on_lesson: OnKey,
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
        detail,
        reading,
        no_records,
        on_topic,
        on_lesson,
        on_link,
        on_close,
        hold,
    } = sheet;
    let tabs = h_flex()
        .flex_1()
        .min_w_0()
        .gap(px(4.))
        .children(topics.iter().map(|t| {
            let on = t.name == topic;
            let name = t.name.clone();
            let on_topic = on_topic.clone();
            div()
                .id(SharedString::from(format!("subject-{}", t.name)))
                .min_w_0()
                .truncate()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(7.))
                .text_size(px(14.))
                .line_height(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if on { p.ink } else { p.muted })
                .when(on, |el| el.bg(p.selected))
                .when(!on, |el| {
                    el.cursor_pointer()
                        .hover(|el| el.bg(p.hover).text_color(p.ink))
                        .active(|el| el.bg(p.selected).text_color(p.ink))
                        .on_click(move |_, window, cx| on_topic(&name, window, cx))
                })
                .child(t.title.clone())
        }));
    let head = h_flex()
        .gap(px(12.))
        .items_center()
        .px(px(26.))
        .pt(px(18.))
        .pb(px(14.))
        .border_b_1()
        .border_color(p.rule)
        .child(tabs)
        .child(
            div()
                .id("close-subjects")
                .flex_none()
                .size(px(30.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .border_1()
                .border_color(p.rule2)
                .text_size(px(16.))
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover).text_color(p.ink))
                .active(|el| el.bg(p.selected).text_color(p.ink))
                .on_click(on_close)
                .child("×"),
        );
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
    let list =
        v_flex()
            .id("lessons")
            .w(relative(0.5))
            .min_w(px(380.))
            .max_w(px(470.))
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .pl(px(26.))
            .pr(px(18.))
            .pt(px(10.))
            .pb(px(16.))
            .border_r_1()
            .border_color(p.rule)
            .children(parts.iter().map(|part| {
                v_flex()
                    .child(
                        div()
                            .mt(px(16.))
                            .mb(px(6.))
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.muted)
                            .child(part.title.clone()),
                    )
                    .children(part.lessons.iter().map(|lesson| {
                        row(lesson, open == Some(lesson.key.as_str()), &on_lesson, p)
                    }))
            }));
    let right = v_flex()
        .id("lesson")
        .flex_1()
        .min_w_0()
        .h_full()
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
    sheet.child(
        h_flex()
            .flex_1()
            .min_h_0()
            .items_start()
            .child(list)
            .child(right),
    )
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
                    quiet_button("ask-dean-to-plan", "Ask the dean", p).on_click(on_ask_dean),
                ))
                .when_some(empty.held, |el, held| {
                    el.child(action(
                        &held,
                        quiet_button(
                            "resume-subject",
                            if resuming { "Resuming…" } else { "Resume" },
                            p,
                        )
                        .on_click(on_resume),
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

fn pips(level: u8, fading: bool, open: bool, p: Palette) -> Div {
    h_flex()
        .w(px(58.))
        .flex_none()
        .gap(px(3.))
        .children((1..=5).map(|step| {
            let filled = step <= level;
            div()
                .flex_1()
                .h(px(6.))
                .rounded(px(2.))
                .map(|el| match (filled, fading) {
                    (true, true) => el.border(px(1.5)).border_color(p.ink2),
                    (true, false) => el.bg(p.ink2),
                    (false, _) => el.bg(if open { p.paper } else { p.rule2 }),
                })
        }))
}

fn row(lesson: &Lesson, open: bool, on_lesson: &OnKey, p: Palette) -> Stateful<Div> {
    let key = lesson.key.clone();
    let on_lesson = on_lesson.clone();
    h_flex()
        .id(SharedString::from(format!("lesson-{}", lesson.key)))
        .gap(px(10.))
        .items_center()
        .px(px(10.))
        .py(px(8.))
        .mx(px(-10.))
        .rounded(px(8.))
        .text_size(px(14.))
        .text_color(if open { p.ink2 } else { p.muted })
        .cursor_pointer()
        .when(open, |el| el.bg(p.selected))
        .when(!open, |el| el.hover(|el| el.bg(p.hover).text_color(p.ink2)))
        .active(|el| el.bg(p.selected).text_color(p.ink2))
        .on_click(move |_, window, cx| on_lesson(&key, window, cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .line_height(relative(1.3))
                        .text_color(p.ink)
                        .child(lesson.title.clone()),
                )
                .child(
                    div()
                        .mt(px(2.))
                        .min_w_0()
                        .truncate()
                        .text_size(px(12.5))
                        .when(lesson.fading, |el| el.italic())
                        .child(lesson.standing.clone()),
                ),
        )
        .child(pips(lesson.level, lesson.fading, open, p))
        .child(
            div()
                .w(px(112.))
                .flex_none()
                .text_right()
                .text_size(px(12.5))
                .when(lesson.now, |el| {
                    el.text_color(p.ink).font_weight(FontWeight::MEDIUM)
                })
                .child(lesson.waits.clone()),
        )
}

fn lesson_detail(
    detail: LessonDetail,
    reading: &[Source],
    no_records: &str,
    on_link: &OnKey,
    p: Palette,
) -> Div {
    let links = reading.iter().enumerate().filter_map(|(index, source)| {
        let url = source.url.clone().filter(|url| model::web_link(url))?;
        let on_link = on_link.clone();
        let tip = url.clone();
        Some(
            quiet_button(("reading", index), &format!("{} ↗", source.text), p)
                .max_w(px(320.))
                .truncate()
                .font_weight(FontWeight::NORMAL)
                .text_size(px(12.5))
                .text_color(p.ink2)
                .tooltip(move |window, cx| thread::web_tooltip(&tip, window, cx))
                .on_click(move |_, window, cx| on_link(&url, window, cx)),
        )
    });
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
        .child(h_flex().flex_wrap().gap(px(8.)).mt(px(12.)).children(links))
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
