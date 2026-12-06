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
    CopyButton, Figure, OUTPUT_SIZE, code_figure, fenced, fenced_view, figure_head, part_width,
};
pub use self::formulas::{end_frame_once_drawn as end_formula_frame, formula_figure};
pub use self::prose::{Voice, open_web, prose, typed, web_tooltip};

use std::rc::Rc;

use chrono::{DateTime, Local};
use gpui_kit::component::h_flex;
use gpui_kit::*;

use crate::controls::OnKey;
use crate::files::Shelf;
use crate::model::Row;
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

impl Frame {
    /// A frame outside the thread's continuing speaker stream.
    pub fn plain(
        palette: Palette,
        dark: bool,
        measure: Pixels,
        wide: Pixels,
        now: DateTime<Local>,
        files: Option<Shelf>,
    ) -> Frame {
        Frame {
            palette,
            dark,
            measure,
            wide,
            now,
            continues: false,
            files,
        }
    }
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
    let is_struck = matches!(row, Row::Message(message) if message.struck);
    let struck_frame = is_struck.then(|| {
        let mut muted = frame.clone();
        muted.palette.ink = frame.palette.muted;
        muted.palette.ink2 = frame.palette.muted;
        muted
    });
    let row_frame = struck_frame.as_ref().unwrap_or(frame);
    let body = match (row, card) {
        (Row::Message(message), _) if message.kind == Kind::Poke => poke(message, row_frame),
        (Row::Message(message), _) if message.kind.by_learner() => {
            learner(message, look.quiet_note, row_frame)
        }
        (Row::Message(message), _) => session(message, look.quiet_question, row_frame),
        (Row::Date(day), _) => date_line(*day, row_frame),
        (Row::Earlier(day), _) => earlier(*day, row_frame, on_toggle),
        (Row::Chapter(head), _) if head.current => divider(head, row_frame),
        (Row::Chapter(head), _) => folded(head, row_frame, on_toggle),
        (Row::Struck(head), _) => struck(head, row_frame, on_toggle),
        (Row::Ended(text), _) => ended(text, row_frame),
        (Row::Writing(role), _) => writing(*role, row_frame),
        (Row::OnTheWay { text, files }, _) => on_the_way(text, files, row_frame),
        (Row::Next(next), Some(card)) => next_row(next, card, row_frame),
        (Row::Results(results), Some(card)) => results_card(results, &card.on_appeal, row_frame),
        (Row::Next(_) | Row::Results(_), None) => div().into_any_element(),
        // The window draws it, with what showing its terminal came to.
        (
            Row::Blocked {
                blocked,
                full: false,
            },
            _,
        ) => blocked_line(blocked, row_frame),
        (Row::Blocked { full: true, .. } | Row::Exam { .. }, _) => div().into_any_element(),
    };
    h_flex()
        .w_full()
        .justify_center()
        .child(body)
        .into_any_element()
}
