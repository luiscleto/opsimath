//! Draws the thread's rows: chapter heads, what sessions said, the learner's words, code
//! figures, the quiet working row, the next step after a chapter's end and the results
//! card; and the notice of a session waiting on its own terminal, wherever it shows. This
//! file holds what every row needs and picks the module that draws each kind of row.

mod asides;
mod blocked;
mod cards;
mod chapters;
mod figures;
mod formulas;
mod messages;
mod prose;

pub use self::asides::hint;
pub use self::blocked::{NoteLook, Terminals, blocked_mark, blocked_note, blocked_row};
pub use self::cards::exam_card;
pub use self::chapters::{EARLIER, writing_dots};
pub use self::figures::{
    CopyButton, FIGURE, Figure, OUTPUT_SIZE, code_figure, fenced, fenced_view, part_width,
};
pub use self::formulas::{end_frame_once_drawn as end_formula_frame, formula_figure};
pub use self::prose::{Voice, open_web, prose, typed, web_tooltip};
pub use crate::controls::quiet_button;

use std::collections::HashMap;
use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::files::Shelf;
use crate::model::Row;
use crate::subjects::OnKey;
use crate::theme::Palette;
use crate::views::{Kind, Time};

use self::blocked::blocked_line;
use self::cards::{next_row, results_card};
use self::chapters::{date_line, divider, earlier, ended, folded, struck, writing};
use self::messages::{learner, on_the_way, poke, session};

/// The prose column, about 70 characters, and how far a code figure may run.
pub const MEASURE: f32 = 640.;
pub const WIDE: f32 = 940.;

/// Shared focus handles for buttons rendered inside the virtualized thread list so the
/// pane and the list rows track the exact same `FocusHandle`. Handles are dropped as soon
/// as their row is gone so focus is never left on an unmounted control.
#[derive(Default)]
struct ThreadFocus {
    blocked: HashMap<(WindowId, String), FocusHandle>,
    blocked_auto: HashMap<WindowId, (String, Time)>,
    exam: HashMap<WindowId, FocusHandle>,
    exam_auto: HashMap<WindowId, (String, Time, bool)>,
}

impl Global for ThreadFocus {}

pub fn blocked_focus(session_id: &str, window: &Window, cx: &mut App) -> FocusHandle {
    let key = (window.window_handle().window_id(), session_id.to_string());
    if let Some(handle) = cx
        .try_global::<ThreadFocus>()
        .and_then(|all| all.blocked.get(&key))
        .cloned()
    {
        return handle;
    }
    let handle = controls::tab_handle(cx);
    cx.default_global::<ThreadFocus>()
        .blocked
        .insert(key, handle.clone());
    handle
}

pub fn blocked_auto(window: &Window, cx: &App) -> Option<(String, Time)> {
    let key = window.window_handle().window_id();
    cx.try_global::<ThreadFocus>()
        .and_then(|all| all.blocked_auto.get(&key))
        .cloned()
}

pub fn set_blocked_auto(window: &Window, value: Option<(String, Time)>, cx: &mut App) {
    let key = window.window_handle().window_id();
    let all = cx.default_global::<ThreadFocus>();
    match value {
        Some(run) => {
            all.blocked_auto.insert(key, run);
        }
        None => {
            all.blocked_auto.remove(&key);
        }
    }
}

/// Drops any blocked-terminal focus handles for `window` other than `keep`. Returns
/// whether one of the dropped handles currently held focus.
pub fn prune_blocked_focus(window: &Window, keep: Option<&str>, cx: &mut App) -> bool {
    let wid = window.window_handle().window_id();
    let Some(all) = cx.try_global::<ThreadFocus>() else {
        return false;
    };
    let stale: Vec<String> = all
        .blocked
        .keys()
        .filter(|(w, id)| *w == wid && Some(id.as_str()) != keep)
        .map(|(_, id)| id.clone())
        .collect();
    if stale.is_empty() && keep.is_some() {
        return false;
    }
    let all = cx.default_global::<ThreadFocus>();
    if keep.is_none() {
        all.blocked_auto.remove(&wid);
    }
    let mut was_focused = false;
    for id in stale {
        if let Some(handle) = all.blocked.remove(&(wid, id))
            && handle.is_focused(window)
        {
            was_focused = true;
        }
    }
    was_focused
}

pub fn exam_focus(window: &Window, cx: &mut App) -> FocusHandle {
    let key = window.window_handle().window_id();
    if let Some(handle) = cx
        .try_global::<ThreadFocus>()
        .and_then(|all| all.exam.get(&key))
        .cloned()
    {
        return handle;
    }
    let handle = controls::tab_handle(cx);
    cx.default_global::<ThreadFocus>()
        .exam
        .insert(key, handle.clone());
    handle
}

pub fn exam_auto(window: &Window, cx: &App) -> Option<(String, Time, bool)> {
    let key = window.window_handle().window_id();
    cx.try_global::<ThreadFocus>()
        .and_then(|all| all.exam_auto.get(&key))
        .cloned()
}

pub fn set_exam_auto(window: &Window, value: Option<(String, Time, bool)>, cx: &mut App) {
    let key = window.window_handle().window_id();
    let all = cx.default_global::<ThreadFocus>();
    match value {
        Some(state) => {
            all.exam_auto.insert(key, state);
        }
        None => {
            all.exam_auto.remove(&key);
        }
    }
}

/// Drops the open-exam card's focus handle and auto-focus state for `window`. Returns
/// whether the dropped handle currently held focus.
pub fn drop_exam_focus(window: &Window, cx: &mut App) -> bool {
    let wid = window.window_handle().window_id();
    if cx.try_global::<ThreadFocus>().is_none() {
        return false;
    }
    let all = cx.default_global::<ThreadFocus>();
    all.exam_auto.remove(&wid);
    all.exam
        .remove(&wid)
        .is_some_and(|handle| handle.is_focused(window))
}

/// An outer 2 px accent focus ring for opaque filled buttons so keyboard and programmatic
/// focus stand out clearly against the dark fill in light mode too.
pub fn filled_focus_ring(el: Stateful<Div>, accent: Hsla) -> Stateful<Div> {
    el.focus(move |style| {
        style.shadow(vec![BoxShadow {
            color: accent,
            offset: point(px(0.), px(0.)),
            blur_radius: px(0.),
            spread_radius: px(2.),
            inset: false,
        }])
    })
}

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
    /// Where a message's files are, and how to open them; none where none show.
    pub files: Option<Shelf>,
}

pub type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Puts an appeal's first words in the box.
pub type OnAppeal = Rc<dyn Fn(&str, &mut Window, &mut App) + 'static>;

/// What a card with a Start button needs beside its row.
pub struct Card {
    pub starting: bool,
    pub on_start: OnClick,
    pub on_appeal: OnAppeal,
}

/// Per-row context that changes how a row draws without changing `Frame`.
#[derive(Clone, Copy, Default)]
pub struct RowLook {
    /// Hide the duplicate delivery note under a failed send while the box notice shows it.
    pub quiet_note: bool,
    /// Hide the waiting-question accent while a blocked notice owns the accent.
    pub quiet_question: bool,
}

/// Draws one row. `on_toggle` opens or folds a chapter by its key.
pub fn row(
    row: &Row,
    frame: &Frame,
    look: RowLook,
    card: Option<Card>,
    on_toggle: &OnKey,
) -> AnyElement {
    let body = match (row, card) {
        (Row::Message(message), _) if message.kind == Kind::Poke => poke(message, frame),
        (Row::Message(message), _) if message.kind.by_learner() => {
            learner(message, look.quiet_note, frame)
        }
        (Row::Message(message), _) => session(message, look.quiet_question, frame),
        (Row::Date(day), _) => date_line(*day, frame),
        (Row::Earlier(day), _) => earlier(*day, frame, on_toggle),
        (Row::Chapter(head), _) if head.current => divider(head, frame),
        (Row::Chapter(head), _) => folded(head, frame, on_toggle),
        (Row::Struck(head), _) => struck(head, frame, on_toggle),
        (Row::Ended(text), _) => ended(text, frame),
        (Row::Writing(role), _) => writing(*role, frame),
        (Row::OnTheWay { text, files }, _) => on_the_way(text, files, frame),
        (Row::Next(next), Some(card)) => next_row(next, card, frame),
        (Row::Results(results), Some(card)) => results_card(results, &card.on_appeal, frame),
        (Row::Next(_) | Row::Results(_), None) => div().into_any_element(),
        // The window draws it, with what showing its terminal came to.
        (
            Row::Blocked {
                blocked,
                full: false,
            },
            _,
        ) => blocked_line(blocked, frame),
        (Row::Blocked { full: true, .. } | Row::Exam { .. }, _) => div().into_any_element(),
    };
    let dim = matches!(row, Row::Message(message) if message.struck);
    h_flex()
        .w_full()
        .justify_center()
        .when(dim, |el| el.opacity(0.55))
        .child(body)
        .into_any_element()
}
