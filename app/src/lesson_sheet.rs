//! Draws a lesson's reading from Home: the quiet link that ends a lesson step's detail
//! line, and the sheet it opens with the lesson's lab task and reading under its title.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::day;
use crate::lab::{self, OnLink};
use crate::model::LabCard;
use crate::theme::{Palette, SANS};
use crate::thread::{self, Frame, OnClick};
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

/// A link that reads as part of its line: no outline and no icon. It takes the keyboard's
/// focus with Tab, and Enter or Space opens it.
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
                cx.focus_handle().tab_stop(true)
            })
            .read(cx)
            .clone();
        let p = self.palette;
        let lesson = self.lesson;
        let on_press = self.on_press;
        div()
            .id(id)
            .role(Role::Button)
            .aria_label(self.words)
            .aria_expanded(self.open)
            .track_focus(&focus)
            .flex_none()
            .rounded(px(3.))
            .text_color(if self.open { p.ink } else { p.ink2 })
            .cursor_pointer()
            .hover(|el| el.text_color(p.ink).underline())
            .focus_visible(move |el| el.text_color(p.accent).underline())
            // A click leaves the keyboard's focus where it was, in the box to the dean.
            .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
            .on_click(move |event, window, cx| {
                cx.stop_propagation();
                let at = match event {
                    ClickEvent::Mouse(click) => Some(click.down.position),
                    _ => None,
                };
                on_press(&lesson, at, window, cx)
            })
            .child(self.words)
    }
}

pub struct Sheet<'a> {
    pub title: &'a str,
    /// The lab's task, for a lesson with a lab.
    pub lab: Option<LabCard>,
    pub readings: &'a [Source],
    /// A read of the lesson's sources or lab failed.
    pub unread: bool,
    pub width: f32,
    pub on_link: OnLink,
    pub on_close: OnClick,
}

/// The sheet: the lesson's title, its lab's task, and its reading, each link with its
/// site, and a quiet line when part of it could not be read.
pub fn sheet(sheet: Sheet, frame: &Frame) -> Stateful<Div> {
    let p = frame.palette;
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
        .child(thread::quiet_button("reading-close", "Close", p).on_click(sheet.on_close));
    let mut col = v_flex()
        .id("reading-sheet")
        .w(px(sheet.width))
        .h_full()
        .flex_none()
        .overflow_y_scroll()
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
        .px(px(20.))
        .pt(px(18.))
        .pb(px(24.))
        .gap(px(10.))
        .font_family(SANS)
        .text_size(px(14.))
        .line_height(relative(1.45))
        .text_color(p.ink)
        .child(head);
    if sheet.unread {
        col = col.child(
            div()
                .text_size(px(13.))
                .text_color(p.muted)
                .child("Part of this lesson could not be read."),
        );
    }
    if let Some(card) = &sheet.lab {
        col = col
            .child(day::label("Lab", p).mt(px(8.)).mb_0())
            .child(lab::task_box(card, card.title != sheet.title, frame));
    }
    if !sheet.readings.is_empty() {
        col = col.child(day::label("Reading", p).mt(px(8.)).mb_0());
        for (index, source) in sheet.readings.iter().enumerate() {
            col = col.child(lab::reading(index, source, sheet.on_link.clone(), frame));
        }
    }
    col
}
