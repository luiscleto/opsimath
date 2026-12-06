//! Draws a lesson's reading from Home: the underlined link beside a lesson step's detail,
//! and the reading panel (in-flow beside the plan at two columns, or a sheet over the
//! page below two columns) with the lesson's lab task and reading under its title.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::day;
use crate::lab::{self, OnLink};
use crate::model::{self, LabCard};
use crate::theme::{Palette, SANS};
use crate::thread::{Frame, OnClick};
use crate::views::Source;

/// Opens or closes a lesson's sheet by its `topic/node`, with where the mouse was pressed
/// for a click, and none for a key.
pub type OnPress = Rc<dyn Fn(&str, Option<Point<Pixels>>, &mut Window, &mut App) + 'static>;

/// The links of the day's lesson steps.
#[derive(Clone)]
pub struct Links {
    /// Each link's words by its lesson; a lesson with nothing to read has none.
    pub words: Rc<HashMap<String, &'static str>>,
    /// The lesson whose sheet is open.
    pub open: Option<String>,
    pub on_press: OnPress,
}

impl Links {
    /// The link of `lesson`, when it has something to read.
    pub fn link(&self, lesson: &str, p: Palette) -> Option<Link> {
        let words = *self.words.get(lesson)?;
        Some(Link {
            lesson: lesson.to_string(),
            words,
            open: self.open.as_deref() == Some(lesson),
            on_press: self.on_press.clone(),
            palette: p,
        })
    }
}

/// An inline underlined link that takes Tab focus, activates on Enter and Space, and
/// keeps focus where it was on pointer press.
#[derive(IntoElement)]
pub struct Link {
    lesson: String,
    words: &'static str,
    open: bool,
    on_press: OnPress,
    palette: Palette,
}

impl RenderOnce for Link {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = SharedString::from(format!("reading-{}", self.lesson));
        let focus = window
            .use_keyed_state(SharedString::from(format!("{id}-focus")), cx, |_, cx| {
                controls::tab_handle(cx)
            })
            .read(cx)
            .clone();
        let p = self.palette;
        let lesson = self.lesson;
        let on_press = self.on_press;
        controls::text_link(id, self.words, false, p)
            .role(Role::Button)
            .aria_label(self.words)
            .aria_expanded(self.open)
            .track_focus(&focus)
            .flex_none()
            .when(self.open, |el| el.bg(p.selected).text_color(p.ink))
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                let at = match event {
                    ClickEvent::Mouse(click) => Some(click.down.position),
                    _ => None,
                };
                on_press(&lesson, at, window, cx)
            })
    }
}

pub struct Sheet<'a> {
    pub title: &'a str,
    /// The lab's task, for a lesson with a lab.
    pub lab: Option<LabCard>,
    pub readings: &'a [Source],
    /// A read of the lesson's sources or lab failed.
    pub unread: bool,
    /// Fixed width when covering the page as an overlay sheet; none when standing in the
    /// flow as Home's right column.
    pub width: Option<f32>,
    pub on_link: OnLink,
    pub on_close: OnClick,
}

/// The sheet: the lesson's title, its lab's task, and its reading, each link with its
/// site, and a quiet line when part of it could not be read.
pub fn sheet(sheet: Sheet, frame: &Frame) -> Stateful<Div> {
    let p = frame.palette;
    let close = controls::with_shortcut(
        controls::quiet_button("reading-close", "Close", p),
        "Close",
        model::KEY_CLOSE,
    )
    .on_click(sheet.on_close);
    let head = h_flex()
        .justify_between()
        .items_start()
        .gap(px(12.))
        .child(
            div()
                .min_w_0()
                .pt(px(4.))
                .text_size(px(17.))
                .line_height(relative(1.3))
                .font_weight(FontWeight::SEMIBOLD)
                .child(sheet.title.to_string()),
        )
        .child(close);
    let mut inner = v_flex()
        .w_full()
        .px(px(20.))
        .pt(px(18.))
        .pb(px(22.))
        .gap(px(10.))
        .font_family(SANS)
        .text_size(px(14.))
        .line_height(relative(1.45))
        .text_color(p.ink)
        .child(head);
    if sheet.unread {
        inner = inner.child(
            div()
                .text_size(px(13.))
                .text_color(p.muted)
                .child("Part of this lesson could not be read."),
        );
    }
    if let Some(card) = &sheet.lab {
        inner = inner
            .child(day::label("Lab", p).mt(px(8.)).mb_0())
            .child(lab::task_box(card, card.title != sheet.title, frame));
    }
    if !sheet.readings.is_empty() {
        inner = inner.child(day::label("Reading", p).mt(px(8.)).mb_0());
        for (index, source) in sheet.readings.iter().enumerate() {
            let card = lab::reading(index, source, sheet.on_link.clone(), frame);
            let card = if source.url.as_deref().is_some_and(model::web_link) {
                controls::focusable(card.role(Role::Link), false, p.accent)
            } else {
                card
            };
            inner = inner.child(card);
        }
    }
    match sheet.width {
        Some(width) => div()
            .id("reading-sheet")
            .w(px(width))
            .h_full()
            .flex_none()
            .bg(p.column)
            .border_l_1()
            .border_color(p.rule)
            .shadow(vec![BoxShadow {
                color: p.shadow,
                offset: point(px(-8.), px(0.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            }])
            .child(day::vertical_scroll("reading-sheet-scroll", inner, p)),
        None => div()
            .id("reading-sheet")
            .w_full()
            .rounded(px(12.))
            .border_1()
            .border_color(p.rule)
            .bg(p.column)
            .child(inner),
    }
}
