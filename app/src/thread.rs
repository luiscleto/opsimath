//! Draws the thread's rows: chapter heads, what sessions said, the learner's words, code
//! figures, the quiet working row, the next step after a chapter's end and the results
//! card; and the notice of a session waiting on its own terminal, wherever it shows. This
//! file holds what every row needs, the plain button the whole app draws, and picks the
//! module that draws each kind of row.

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
pub use self::chapters::{EARLIER, writing_dots};
pub use self::figures::{
    CopyButton, FIGURE, Figure, OUTPUT_SIZE, code_figure, fenced, fenced_view, part_width,
};
pub use self::formulas::{end_frame_once_drawn as end_formula_frame, formula_figure};
pub use self::prose::{Voice, open_web, prose, typed, web_tooltip};

use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::files::Shelf;
use crate::model::Row;
use crate::subjects::OnKey;
use crate::theme::Palette;
use crate::views::Kind;

use self::blocked::blocked_line;
use self::cards::{next_row, results_card};
use self::chapters::{date_line, divider, earlier, ended, folded, struck, writing};
use self::messages::{learner, on_the_way, poke, session};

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

/// A plain bordered button, such as "Appeal this result".
pub fn quiet_button(id: impl Into<ElementId>, label: &str, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(12.))
        .py(px(8.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.rule2)
        .bg(p.raised)
        .text_size(px(13.))
        .line_height(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.ink)
        .cursor_pointer()
        .hover(|el| el.bg(p.hover))
        .active(|el| el.bg(p.selected))
        .child(label.to_string())
}

/// Draws one row. `on_toggle` opens or folds a chapter by its key.
pub fn row(row: &Row, frame: &Frame, card: Option<Card>, on_toggle: &OnKey) -> AnyElement {
    let body = match (row, card) {
        (Row::Message(message), _) if message.kind == Kind::Poke => poke(message, frame),
        (Row::Message(message), _) if message.kind.by_learner() => learner(message, frame),
        (Row::Message(message), _) => session(message, frame),
        (Row::Date(day), _) => date_line(*day, frame),
        (Row::Earlier(day), _) => earlier(*day, frame, on_toggle),
        (Row::Chapter(head), _) if head.current => divider(head, frame),
        (Row::Chapter(head), _) => folded(head, frame, on_toggle),
        (Row::Struck(head), _) => struck(head, frame, on_toggle),
        (Row::Ended(text), _) => ended(text, frame),
        (Row::Writing(role), _) => writing(*role, frame),
        (Row::OnTheWay { text, files }, _) => on_the_way(text, files, frame),
        (Row::Next(next), Some(card)) => next_row(next, card, frame),
        (Row::Results(results), Some(card)) => results_card(results, card, frame),
        (Row::Next(_) | Row::Results(_), None) => div().into_any_element(),
        // The window draws it, with what showing its terminal came to.
        (
            Row::Blocked {
                blocked,
                full: false,
            },
            _,
        ) => blocked_line(blocked, frame),
        (Row::Blocked { full: true, .. }, _) => div().into_any_element(),
    };
    let dim = matches!(row, Row::Message(message) if message.struck);
    h_flex()
        .w_full()
        .justify_center()
        .when(dim, |el| el.opacity(0.55))
        .child(body)
        .into_any_element()
}
