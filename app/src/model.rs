//! What the window shows, worked out from opsi's views. No GPUI here, so all of it is
//! tested directly. Each module below holds one part, with its tests beside it; this file
//! names what the rest of the app takes from them, and the views they all read.

mod alerts;
mod chapters;
mod day;
mod home;
mod lab;
mod motion;
mod pictures;
mod recipient;
mod reply;
mod results;
mod room;
mod rows;
mod subjects;
mod words;

#[cfg(test)]
mod fixtures;

pub use self::alerts::{Blocked, Terminal, after_focus, busy, shell_line, to_notify};
pub use self::chapters::{Head, Row, head_key};
pub use self::day::{Coming, Day, DayStep, Next, StepState, Subject, day, hold_days, next_step};
pub use self::home::{Conversations, LeftOff, Note, conversation_session, conversations, left_off};
pub use self::lab::{CheckWords, LabCard, Placement, Said, lab_card, layout};
pub use self::motion::wave;
pub use self::pictures::fit;
pub use self::recipient::{
    Go, Handoff, Held, Leave, Look, Pick, Pin, Recipient, Sent, Stay, answers, handoff,
    handoff_takes_keys, lapsed, leave_stay, logged, pin_after_step, recipient, says_closed,
    start_outcome, stay_after, stay_after_exam, to_line, twin_subject, while_staying,
};
pub use self::reply::{Appealed, Back, ReplyBox};
pub use self::results::{Appeal, Outcome, Results};
pub use self::room::{Room, Went, closed_room, entered, room, stepped_out};
pub use self::rows::{
    Landing, Show, at_thread_end, heading, landing, new_message, shows_past, thread,
};
pub use self::subjects::{Lesson, LessonDetail, NoLessons, Part, detail, no_lessons, parts};
pub use self::words::{capitalise_keep_article, clock_words, level_words, site, web_link};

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
