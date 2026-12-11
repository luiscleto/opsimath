//! What the window shows, worked out from opsi's views. No GPUI here, so all of it is
//! tested directly. Each module below holds one part, with its tests beside it; this file
//! names what the rest of the app takes from them, and the views they all read.

mod alerts;
mod aside;
mod chapters;
mod day;
mod home;
mod keys;
mod lab;
mod motion;
mod pictures;
mod place;
mod reading;
mod recipient;
mod reply;
mod results;
mod room;
mod rows;
mod subjects;
mod words;

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod walk;

pub use self::alerts::{Blocked, Terminal, after_focus, busy, shell_line, to_notify};
pub use self::aside::{Boxed, InFlight, same};
pub use self::chapters::{Head, NO_REASON, Row, RowFocus, RowFocusState};
pub use self::day::{
    Coming, Day, DayStep, HomeLead, Next, StepState, Subject, day, hold_days, minutes_label,
    next_step,
};
pub use self::home::{
    Conversation, Conversations, ENDED_AT_ONCE, LeftOff, Note, conversation_session, conversations,
    left_off, past_covers, unsaid,
};
pub use self::keys::{
    Close, Effect, FocusLayer, KEY_CLOSE, KEY_HOME, KEY_LAB, KEY_SETTINGS, KEY_SUBJECTS, KeyAction,
    LayerInput, Layers, SHORTCUTS, SettingsBack, ShortcutContext, StandOut, back_action,
    bar_shows_exam, bar_stand_out, box_takes_page_key, exam_card_in_view, exam_label, on_escape,
    on_shortcut, scroll_into_view, settings_back,
};
pub use self::lab::{CheckWords, LabCard, Placement, Said, lab_card, layout};
pub use self::motion::wave;
pub use self::pictures::fit;
pub use self::place::{Event, FilesGo, Landed, Place, StartedRun, World, appeal_to, step};
pub use self::reading::{
    Press, SheetFocus, SheetReads, lab_to_read, plan_links, pressed_link, sheet_focus,
};
pub use self::recipient::{
    Go, Handoff, Pin, Recipient, Sent, answers, handoff, handoff_takes_keys, logged, recipient,
    says_closed, start_outcome, to_line, twin_subject,
};
pub use self::reply::{Appealed, Back, BoxGate, BoxMode, ReplyBox, focus_after_remove};
pub use self::results::{Appeal, Outcome, Results};
pub use self::room::{Room, RoomBox, RoomFocus, RoomFocusState, RoomScroll, room, stepped_out};
pub use self::rows::{
    Landing, Show, at_thread_end, days_to, heading, landing, last_said, new_message, same_place,
    thread, with_on_the_way,
};
pub use self::subjects::{
    Lesson, LessonDetail, NoLessons, Part, detail, no_lessons, open_lesson_session, parts,
    sheet_width, single_column, step_list,
};
pub use self::words::{
    capitalise_keep_article, clock_words, date_heading, level_words, message_count, site, web_link,
};

use crate::views::{MapTopic, Message, PastRun, Session, Today};

/// The views the thread and the exam room are worked out from.
#[derive(Debug, Clone, Copy)]
pub struct Views<'a> {
    pub messages: &'a [Message],
    pub sessions: &'a [Session],
    pub today: Option<&'a Today>,
    pub map: &'a [MapTopic],
    pub past: &'a [PastRun],
}
