//! The window over an open vault. `Workspace` holds all of its state and is made here,
//! beside what several modules below share: the hints that name a box's keys, a page's
//! frame, and writing a setting. Each module below adds what one concern needs, and says
//! at its top what that is.

mod attachments;
mod home_page;
mod lab_drawer;
mod layout;
mod loading;
mod sending;
mod settings_page;
mod starting;
mod subjects_sheet;
mod terminals;
mod thread_pane;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local};
use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::*;
use notify::RecommendedWatcher;

use crate::drafts::{self, Attached, Draft, Which};
use crate::files::Shelf;
use crate::model::{
    self, Held, Leave, Look, Pick, Pin, Recipient, Room, Row, Show, Stay, Terminal, Views, Went,
};
use crate::opsi::Opsi;
use crate::settings::{self, Widths};
use crate::setup_view::Settings;
use crate::theme::{self, Choice, Palette};
use crate::thread::{Frame, MEASURE, WIDE};
use crate::views::{
    Attachment, Limits, Loaded, MapTopic, Message, Role, Session, Source, Time, Today,
};
use crate::{confine, send};

use self::lab_drawer::{Checking, LabState};
use self::loading::PastRuns;
use self::starting::Holding;
use self::subjects_sheet::SubjectsSheet;

/// Another vault opens in its place: the app's copies of pasted pictures waiting in its
/// boxes go, away from the window.
impl Drop for Workspace {
    fn drop(&mut self) {
        let files = self.temporary_files();
        if !files.is_empty() {
            std::thread::spawn(move || files.iter().for_each(drafts::discard));
        }
    }
}

/// The keys of the boxes that send on Enter, and of the exam's answer field.
const ENTER_SENDS: &str = "Enter sends. Shift+Enter starts a new line.";
const CTRL_ENTER_SENDS: &str = "Enter starts a new line. Ctrl+Enter sends your answer.";

/// Asks the window around the workspace to open the vault in another folder, readied
/// for the app, or, with false, to set one up there.
pub struct OpenVault(pub PathBuf, pub bool);

impl EventEmitter<OpenVault> for Workspace {}

pub struct Workspace {
    opsi: Opsi,

    today: Loaded<Today>,
    sessions: Loaded<Vec<Session>>,
    messages: Loaded<Vec<Message>>,
    map: Loaded<Vec<MapTopic>>,
    past: PastRuns,
    /// A read of every view is on its way, and a change since asks for one more.
    loading: bool,
    load_again: bool,
    /// A read of the sessions alone is on its way.
    polling: bool,
    last_read: Instant,
    /// How many files a message may carry and how large; none while unread, or from an
    /// opsi that cannot attach files, which shows no way to attach them.
    limits: Option<Limits>,
    /// Each lesson's sources by `topic/node`, read once, and the lessons asked for.
    readings: HashMap<String, Vec<Source>>,
    reading_asked: HashSet<String>,
    /// Where each message's files are, from the last read of the messages.
    attachment_files: Rc<confine::Found>,
    /// The vault's folder as the watcher names it, which may differ from the one given.
    watch_root: Option<PathBuf>,
    /// Shared with the background, where new folders are added to it.
    watcher: Option<Arc<Mutex<RecommendedWatcher>>>,

    /// The home page shows instead of the thread; none until the first read decides.
    home: Option<bool>,
    rows: Rc<Vec<Row>>,
    scroller: Entity<MessageScrollerState>,
    /// Chapters the learner opened or folded, against how each starts.
    toggled: HashSet<String>,
    /// How many earlier days the thread reaches back, and how many it could.
    days_back: usize,
    most_days_back: usize,
    /// The subjects whose folded resume notes the home page shows.
    notes_open: HashSet<String>,

    /// The thread's reply box.
    reply_box: Entity<TextareaState>,
    /// The home page's box to the dean, a draft of its own.
    dean_box: Entity<TextareaState>,
    /// The exam room's fields: the answer to the open question, and a question about it.
    answer_box: Entity<TextareaState>,
    ask_box: Entity<TextareaState>,
    reply_focused: bool,
    dean_focused: bool,
    answer_focused: bool,
    ask_focused: bool,
    /// What the empty reply box says now, so it is set only when it changes.
    reply_placeholder: &'static str,
    pick: Option<Pick>,
    pin: Option<Pin>,
    /// The first words of each appeal the box holds, while it holds any: an appeal is told,
    /// never sent as an answer.
    appealing: Vec<String>,
    /// The role a message is on its way to.
    sending: Option<Role>,
    /// The box whose message is on its way.
    sending_box: Option<Which>,
    notices: send::Notices,

    /// The files waiting in each box.
    drafts: HashMap<Which, Draft>,
    /// A picture of a message opened larger.
    viewing: Option<(PathBuf, Attachment)>,

    /// The exam the learner went to: only its room takes the window.
    exam: Option<Went>,
    /// The examiner whose room the learner was in at the last rebuild: when its exam ends,
    /// the thread lands at its results.
    in_room: Option<Session>,
    /// The run the box wrote to at the last rebuild.
    reading: Option<Pin>,
    /// The stay on that run, once it closed with the learner reading it, as
    /// `model::stay_after` rules.
    stay: Option<Stay>,
    /// The learner went somewhere or started something since the last rebuild.
    went: bool,
    /// When the window stopped being the active one.
    left_at: Option<Instant>,
    /// How long the learner was away, until the rebuild after they came back.
    away: Option<Duration>,
    /// The question the answer field was last focused for.
    focused_question: Option<String>,
    /// Holds focus in the room when no field does, so its shortcuts still work.
    room_focus: FocusHandle,
    /// The hand-off's button, which has focus while it shows, so Enter goes on.
    handoff_focus: FocusHandle,

    /// A step is starting.
    starting: bool,
    /// A change of the day's minutes is on its way, and the one chosen since.
    minutes_busy: bool,
    minutes_next: Option<u32>,
    holding: Option<Holding>,
    /// The subject being put off or resumed, and why the last change failed.
    hold_busy: Option<String>,
    hold_error: Option<(String, String)>,
    /// The day column's width, and whether the learner is dragging its edge.
    day_width: f32,
    day_resizing: bool,
    day_open: bool,

    /// The Settings page, in place of the home page while it is open.
    settings: Option<Entity<Settings>>,
    subjects: Option<SubjectsSheet>,
    theme: Choice,
    /// The app notifies when a session starts to wait for the learner.
    notifications: bool,
    /// The window is the one in use, so what waits shows there.
    window_active: bool,
    /// What came of showing the terminal of each session waiting on one, by session id.
    terminals: HashMap<String, Terminal>,

    lab_state: Option<LabState>,
    /// How many lab states there have been, to tell them apart.
    lab_generations: u64,
    /// How many reads of the lab have begun, so opsi's words on a check are matched with
    /// a read that began after it.
    lab_reads: u64,
    /// The tutor's run whose lab drawer is open, by session and start: a new lesson starts
    /// with it closed, even in a session whose id the host gave again.
    drawer_run: Option<(String, Time)>,
    /// The drawer's width, and whether the learner is dragging its edge.
    lab_width: f32,
    lab_resizing: bool,
    checking: Option<Checking>,
    /// The lesson whose check the learner ran last, what opsi said of it, and the count
    /// of reads begun when it said it.
    check_said: Option<(String, model::Said, u64)>,
    output_scroll: ScrollHandle,
    /// A newer check arrived: its output opens at the end the next time it is drawn.
    scroll_output: bool,
    /// The folders watched for the lab now, shared with the background that changes them.
    lab_watched: Arc<Mutex<Vec<PathBuf>>>,

    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(
        opsi: Opsi,
        theme: Choice,
        widths: Widths,
        notifications: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let to_dean = send::placeholder(&Recipient::NewDean, false, false);
        let reply_box = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(to_dean)
        });
        let dean_box = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(to_dean)
        });
        let answer_box = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 14)
                .placeholder("Write your answer")
        });
        let ask_box = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .submit_on_enter(true)
                .placeholder("Ask what part of the question means")
        });
        let subscriptions = vec![
            cx.observe(&scroller, |this, _, cx| {
                this.reach_back(cx);
                cx.notify();
            }),
            cx.subscribe_in(&reply_box, window, Self::on_input),
            cx.subscribe_in(&dean_box, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { shift: false, .. } => this.send_home(window, cx),
                    InputEvent::Focus => this.dean_focused = true,
                    InputEvent::Blur => this.dean_focused = false,
                    InputEvent::Change => this.notices.wrote(),
                    _ => {}
                }
                cx.notify();
            }),
            cx.subscribe_in(&answer_box, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => this.answer_question(window, cx),
                    InputEvent::Change => this.notices.wrote(),
                    InputEvent::Focus => this.answer_focused = true,
                    InputEvent::Blur => this.answer_focused = false,
                    _ => {}
                }
                cx.notify();
            }),
            cx.subscribe_in(&ask_box, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { shift: false, .. } => this.ask_examiner(window, cx),
                    InputEvent::Change => this.notices.wrote(),
                    InputEvent::Focus => this.ask_focused = true,
                    InputEvent::Blur => this.ask_focused = false,
                    _ => {}
                }
                cx.notify();
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::apply(this.theme, window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                this.window_active = window.is_window_active();
                if !this.window_active {
                    this.left_at = Some(Instant::now());
                } else if let Some(left) = this.left_at.take() {
                    this.away = Some(left.elapsed());
                    this.rebuild(cx);
                    cx.notify();
                }
            }),
            // The app ends before the background can stop a check gently, or remove the
            // app's copies of pasted pictures.
            cx.on_app_quit(|this, _| {
                if let Some(checking) = &this.checking {
                    checking.stop.end_now();
                }
                this.temporary_files().iter().for_each(drafts::discard);
                async {}
            }),
        ];
        let mut this = Workspace {
            opsi,
            today: Loaded::default(),
            sessions: Loaded::default(),
            messages: Loaded::default(),
            map: Loaded::default(),
            past: PastRuns::default(),
            loading: false,
            load_again: false,
            polling: false,
            last_read: Instant::now(),
            limits: None,
            readings: HashMap::new(),
            reading_asked: HashSet::new(),
            attachment_files: Rc::new(HashMap::new()),
            watch_root: None,
            watcher: None,
            home: None,
            rows: Rc::new(Vec::new()),
            scroller,
            toggled: HashSet::new(),
            days_back: 0,
            most_days_back: 0,
            notes_open: HashSet::new(),
            reply_box,
            dean_box,
            answer_box,
            ask_box,
            reply_focused: false,
            dean_focused: false,
            answer_focused: false,
            ask_focused: false,
            reply_placeholder: to_dean,
            pick: None,
            pin: None,
            appealing: Vec::new(),
            sending: None,
            sending_box: None,
            notices: send::Notices::default(),
            drafts: HashMap::new(),
            viewing: None,
            exam: None,
            in_room: None,
            reading: None,
            stay: None,
            went: false,
            left_at: None,
            away: None,
            focused_question: None,
            room_focus: cx.focus_handle(),
            handoff_focus: cx.focus_handle(),
            starting: false,
            minutes_busy: false,
            minutes_next: None,
            holding: None,
            hold_busy: None,
            hold_error: None,
            day_width: widths.day,
            day_resizing: false,
            day_open: false,
            settings: None,
            subjects: None,
            theme,
            notifications,
            window_active: window.is_window_active(),
            terminals: HashMap::new(),
            lab_state: None,
            lab_generations: 0,
            lab_reads: 0,
            drawer_run: None,
            lab_width: widths.lab,
            lab_resizing: false,
            checking: None,
            check_said: None,
            output_scroll: ScrollHandle::new(),
            scroll_output: false,
            lab_watched: Arc::new(Mutex::new(Vec::new())),
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this.read_limits(cx);
        this.keep_up(cx);
        this.start_watching(cx);
        this
    }

    /// The app's own copies of pasted pictures waiting in any box.
    fn temporary_files(&self) -> Vec<Attached> {
        let files = self.drafts.values().flat_map(|draft| draft.files.iter());
        files.filter(|file| file.temporary).cloned().collect()
    }

    pub fn reply_box(&self) -> Entity<TextareaState> {
        self.reply_box.clone()
    }

    fn focus_reply_box(&self, window: &mut Window, cx: &mut App) {
        self.reply_box
            .update(cx, |state, cx| state.focus(window, cx));
    }

    /// The text field of a box.
    fn field(&self, which: Which) -> &Entity<TextareaState> {
        match which {
            Which::Thread => &self.reply_box,
            Which::Dean => &self.dean_box,
            Which::Answer => &self.answer_box,
            Which::Ask => &self.ask_box,
        }
    }

    fn sessions(&self) -> &[Session] {
        self.sessions.value.as_deref().unwrap_or_default()
    }

    fn messages(&self) -> &[Message] {
        self.messages.value.as_deref().unwrap_or_default()
    }

    fn map(&self) -> &[MapTopic] {
        self.map.value.as_deref().unwrap_or_default()
    }

    fn views(&self) -> Views<'_> {
        Views {
            messages: self.messages(),
            sessions: self.sessions(),
            today: self.today.value.as_ref(),
            map: self.map(),
            past: self.past.runs.value.as_deref().unwrap_or_default(),
        }
    }

    /// Who the thread's reply box writes to.
    fn recipient(&self) -> Recipient {
        model::while_staying(self.following(), self.stay.as_ref())
    }

    /// Ends any stay and aims the box where the learner went, as `model::leave_stay` says.
    fn leave(&mut self, to: Leave, cx: &App) {
        let draft = self.has_draft(Which::Thread, cx);
        let mut stay = self.stay.take();
        let held = Held {
            pick: self.pick.take(),
            pin: self.pin.take(),
            draft,
            sessions: self.sessions(),
            after: self.messages().len(),
        };
        let left = model::leave_stay(&mut stay, held, &to);
        self.stay = stay;
        self.pick = left.pick;
        self.pin = left.pin;
        self.went = true;
    }

    /// Takes the learner into the open room.
    fn enter_room(&mut self) {
        self.exam = model::room(self.views()).map(|room| Went::to(&room.examiner));
    }

    /// Who the box would write to were no run ended under the learner: whom it goes to next.
    fn following(&self) -> Recipient {
        let examining = model::room(self.views()).map(|room| room.examiner.id);
        model::recipient(
            self.sessions(),
            self.messages(),
            self.pick.as_ref(),
            self.pin.as_ref(),
            examining.as_deref(),
        )
    }

    /// The room, unless the learner stepped out of this run's.
    fn room(&self) -> Option<Room> {
        model::entered(model::room(self.views()), self.exam.as_ref())
    }

    /// Works the thread out again and changes only the rows that differ, so the list
    /// keeps its place.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let before = self.stay.take();
        let in_thread = self.home == Some(false)
            && self.subjects.is_none()
            && self.settings.is_none()
            && self.room().is_none();
        let scroller = self.scroller.read(cx);
        let at_end = model::at_thread_end(
            in_thread,
            &self.rows,
            scroller.logical_scroll_top().item_ix,
            scroller.is_scrolled_up(),
        );
        let went = std::mem::take(&mut self.went) || self.starting;
        let away = self.away.take();
        let stay = model::stay_after(
            before,
            &Look {
                reading: self.reading.as_ref(),
                at_end,
                went,
                away,
                now: Local::now(),
                sessions: self.sessions(),
                messages: self.messages(),
            },
        );
        self.stay = stay;
        if self
            .pick
            .as_ref()
            .is_some_and(|pick| model::lapsed(pick, self.messages()))
        {
            self.pick = None;
        }
        let examining = model::room(self.views());
        if let (Some(went), Some(room)) = (&mut self.exam, &examining)
            && went.run.is_none()
            && went.is(&room.examiner)
        {
            went.run = Some(room.examiner.run);
        }
        let was = self.in_room.take();
        let results_of = model::closed_room(was.as_ref(), examining.as_ref());
        self.in_room = self.room().map(|room| room.examiner);
        // The room closing onto its results is the one move the app makes by itself, and
        // the learner stays on those results whatever opened meanwhile.
        if let (Some(_), Some(was)) = (&results_of, &was) {
            self.stay = model::stay_after_exam(was, self.sessions(), self.messages(), Local::now());
        }
        let recipient = self.recipient();
        self.reading = Pin::from(&recipient);
        let thread = model::thread(
            self.views(),
            Show {
                recipient: &recipient,
                sending: self.sending.is_some(),
                toggled: &self.toggled,
                days: self.days_back,
                now: Local::now(),
                stay: self.stay.as_ref(),
            },
        );
        self.most_days_back = thread.earlier;
        splice(&self.scroller, &mut self.rows, thread.rows, cx);
        if let Some(key) = results_of {
            self.land(Some(&key), cx);
        }
        let blocked: HashSet<&str> = self
            .sessions()
            .iter()
            .filter(|s| s.blocked())
            .map(|s| s.id.as_str())
            .collect();
        let gone: Vec<String> = self
            .terminals
            .keys()
            .filter(|id| !blocked.contains(id.as_str()))
            .cloned()
            .collect();
        for id in gone {
            self.terminals.remove(&id);
        }
        // A subject gone from the map takes its sheet with it.
        let gone = self.subjects.as_ref().is_some_and(|sheet| {
            self.map.value.is_some() && !self.map().iter().any(|t| t.name == sheet.topic)
        });
        if gone {
            self.subjects = None;
        }
        // Once the exam is over, what waited in its boxes belongs to no question.
        let exam_files = [Which::Answer, Which::Ask]
            .iter()
            .any(|which| self.drafts.get(which).is_some_and(|d| !d.is_empty()));
        if exam_files && model::room(self.views()).is_none() {
            self.clear_drafts(&[Which::Answer, Which::Ask], cx);
        }
        let lesson = recipient.session().and_then(Session::lesson_key);
        if let Some(key) = &lesson {
            self.want_reading(key.clone(), cx);
        }
        self.want_lab(lesson, cx);
        cx.notify();
    }

    /// The theme in use, which the window carries over to the next screen.
    pub fn theme(&self) -> Choice {
        self.theme
    }

    /// Whether the app notifies, carried over to the next vault.
    pub fn notifications(&self) -> bool {
        self.notifications
    }

    /// The widths of the day column and the lab drawer, carried over to the next vault.
    pub fn widths(&self) -> Widths {
        Widths {
            day: self.day_width,
            lab: self.lab_width,
        }
    }

    /// What stands above the thread and the home page when opsi could not be read, or the
    /// vault passes no messages.
    fn banner(&self) -> Option<String> {
        if let Some(error) = self
            .messages
            .error
            .as_ref()
            .or(self.sessions.error.as_ref())
        {
            return Some(format!("opsi could not be read: {error}"));
        }
        match &self.today.value {
            Some(today) if !today.channel => Some(
                "This vault does not pass messages between the learner and its sessions. Turn it on with `channel = true` under `[learner]` in opsimath.toml.".into(),
            ),
            _ => None,
        }
    }
}

/// The frame of a page that is not the thread: the thread's measure, and no row before.
fn page_frame(now: DateTime<Local>, files: Option<Shelf>, cx: &App) -> Frame {
    Frame {
        palette: Palette::get(cx),
        dark: Palette::is_dark(cx),
        measure: px(MEASURE),
        wide: px(WIDE),
        now,
        continues: false,
        files,
    }
}

/// Writes a setting for the next run, away from the window. `what` names it in the
/// message that says it will not be remembered.
fn remember(name: &'static str, value: String, what: &'static str, cx: &App) {
    // Taken now, so a later choice's write wins over this one if they cross.
    let ticket = settings::ticket(name);
    cx.background_executor()
        .spawn(async move {
            if let Err(error) = settings::write(name, &value, ticket) {
                eprintln!("{what} will not be remembered: {error:#}");
            }
        })
        .detach();
}

/// Puts `rows` in place of `old`, changing only the rows that differ so the list keeps
/// its place.
fn splice(
    scroller: &Entity<MessageScrollerState>,
    old: &mut Rc<Vec<Row>>,
    rows: Vec<Row>,
    cx: &mut App,
) {
    let before = old.len();
    let same = old.iter().zip(&rows).take_while(|(a, b)| a == b).count();
    let after = rows.len();
    *old = Rc::new(rows);
    if same < before || same < after {
        scroller.update(cx, |state, cx| {
            _ = state.splice(same..before, after - same, cx)
        });
    }
}
