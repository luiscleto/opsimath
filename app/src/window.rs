//! The window over an open vault. `Workspace` holds all of its state and is made here,
//! beside what several modules below share: the hints that name a box's keys, a page's
//! frame, and writing a setting. Each module below adds what one concern needs, and says
//! at its top what that is.

mod attachments;
mod home_page;
mod lab_drawer;
mod layout;
mod loading;
mod reading_sheet;
mod sending;
mod settings_page;
mod starting;
mod subjects_sheet;
mod terminals;
mod thread_pane;

use std::cell::Cell;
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

use crate::controls;
use crate::drafts::{self, Attached, Draft, Which};
use crate::files::Shelf;
use crate::model::{
    self, Boxed, Event, InFlight, Pin, Place, Recipient, Room, RoomBox, RoomScroll, Row, Show,
    Terminal, Views, World,
};
use crate::opsi::Opsi;
use crate::settings::Widths;
use crate::setup_view::Settings;
use crate::theme::{self, Choice, Palette};
use crate::thread::{Frame, MEASURE, WIDE};
use crate::topbar::{BarFocus, SettingsBarFocus};
use crate::views::{
    Attachment, Limits, Loaded, MapTopic, Message, Role, Session, Source, Time, Today,
};
use crate::{confine, send};

use self::attachments::discard_later;
use self::lab_drawer::{Checking, LabState};
use self::loading::PastRuns;
use self::reading_sheet::HomeReading;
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
    /// How many past runs the ended conversations Home lists need read, when that is more
    /// than the thread needs.
    past_wanted: usize,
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
    /// The reading of the day's lessons on Home, and the sheet open on one.
    home_reading: HomeReading,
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
    /// How many ended conversations the home page lists; none while they are folded.
    earlier_shown: usize,
    /// The thread's rows or place changed since the list last laid them out.
    relayout: bool,

    /// The thread's reply box.
    reply_box: Entity<TextareaState>,
    /// Words the thread's box is to take, set as soon as the window can.
    box_text: Option<String>,
    /// The window, for setting the box's words once an event has been worked out.
    window: AnyWindowHandle,
    /// The learner pressed a control of the thread that takes the box's draft along, for
    /// the event on its way to `model::step`.
    taking: bool,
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
    /// The first words of each appeal the box holds, while it holds any: an appeal is told,
    /// never sent as an answer.
    appealing: Vec<String>,
    /// The role a message is on its way to.
    sending: Option<Role>,
    /// The box whose message is on its way.
    sending_box: Option<Which>,
    /// Identifies a non-thread send currently on its way, so a watcher refresh never draws
    /// its pending log line as unconfirmed.
    in_flight: Option<InFlight>,
    notices: send::Notices,

    /// The files waiting in each box.
    drafts: HashMap<Which, Draft>,
    /// Persistent focus handles for each box's waiting-file `×` buttons.
    chip_focus: HashMap<Which, Vec<FocusHandle>>,
    /// A picture of a message opened larger.
    viewing: Option<(PathBuf, Attachment)>,

    /// Where the learner is and whom the thread's box writes to, which `model::step`
    /// alone changes.
    place: Place,
    /// When the window stopped being the active one.
    left_at: Option<Instant>,
    /// How long the learner was away, until the rebuild after they came back.
    away: Option<Duration>,
    /// The question the answer field was last focused for.
    focused_question: Option<String>,
    /// Root focus scope for the active page, used to tell whether focus is mounted.
    page_focus: FocusHandle,
    /// Holds focus in the room when no field does, so its shortcuts still work.
    room_focus: FocusHandle,
    /// The exam room's "Show its terminal" button, and which blocked run it auto-focused.
    room_terminal_focus: FocusHandle,
    room_blocked_auto: Option<(String, Time)>,
    /// The hand-off's button, which has focus while it shows, so Enter goes on.
    handoff_focus: FocusHandle,
    /// Focus handle and auto-focus state for the thread's "Exam in progress" card.
    exam_card_focus: Option<FocusHandle>,
    exam_card_auto: Option<(String, Time, bool)>,
    /// Focus handles and auto-focus state for full blocked notices in the thread.
    blocked_focus: HashMap<String, FocusHandle>,
    blocked_auto: Option<(String, Time)>,
    /// Persistent focus handles for the page's top bar and Settings' own top bar.
    bar_focus: BarFocus,
    settings_bar_focus: SettingsBarFocus,
    /// Per-layer focus handles and saved pre-layer focus targets.
    viewer_focus: FocusHandle,
    viewer_close_focus: FocusHandle,
    viewer_before: Option<FocusHandle>,
    subjects_focus: FocusHandle,
    subjects_before: Option<FocusHandle>,
    settings_focus: FocusHandle,
    settings_before: Option<FocusHandle>,
    lab_focus: FocusHandle,
    lab_close_focus: FocusHandle,
    lab_before: Option<FocusHandle>,
    lab_check_focus: FocusHandle,
    lab_stop_focus: FocusHandle,
    lab_output_focus: FocusHandle,
    day_focus: FocusHandle,
    day_first_focus: FocusHandle,
    day_before: Option<FocusHandle>,
    /// Whether the exam room was active on the previous frame, to clear overlays once on entry.
    in_exam_room: bool,
    /// Exact on-screen visibility of the thread's "Exam in progress" card.
    list_bounds: Rc<Cell<Bounds<Pixels>>>,
    exam_card_seen: Rc<Cell<bool>>,
    exam_card_visible: Rc<Cell<Option<bool>>>,
    /// Re-checks focus on the next frame after restoring a handle or crossing narrow width.
    focus_check: bool,
    last_narrow: Option<bool>,

    /// A change of the day's minutes is on its way, and the one chosen since.
    minutes_busy: bool,
    minutes_next: Option<u32>,
    holding: Option<Holding>,
    /// The subject being put off or resumed, and why the last change failed.
    hold_busy: Option<String>,
    hold_error: Option<(String, String)>,
    /// The day column's width, scroll handle, and whether the learner is dragging its edge.
    day_width: f32,
    day_resizing: bool,
    day_open: bool,
    day_scroll: ScrollHandle,
    home_scroll: ScrollHandle,
    room_scroll: ScrollHandle,
    room_scroll_state: RoomScroll,
    room_suppress_autoscroll: Rc<Cell<bool>>,
    room_reveal_answer: Rc<Cell<bool>>,
    room_reveal_ask: Rc<Cell<bool>>,

    /// The Settings page, as a layer over the current page while it is open.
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
    output_scroll_bottom: Rc<Cell<bool>>,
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
                    InputEvent::Focus => {
                        this.answer_focused = true;
                        let effect = this.room_scroll_state.on_box_focus(RoomBox::Answer);
                        if effect.reveal == Some(RoomBox::Answer) {
                            this.room_suppress_autoscroll.set(false);
                            this.room_reveal_answer.set(true);
                        }
                    }
                    InputEvent::Blur => this.answer_focused = false,
                    _ => {}
                }
                cx.notify();
            }),
            cx.subscribe_in(&ask_box, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { shift: false, .. } => this.ask_examiner(window, cx),
                    InputEvent::Change => this.notices.wrote(),
                    InputEvent::Focus => {
                        this.ask_focused = true;
                        let effect = this.room_scroll_state.on_box_focus(RoomBox::Ask);
                        if effect.reveal == Some(RoomBox::Ask) {
                            this.room_suppress_autoscroll.set(false);
                            this.room_reveal_ask.set(true);
                        }
                    }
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
            past_wanted: 0,
            loading: false,
            load_again: false,
            polling: false,
            last_read: Instant::now(),
            limits: None,
            readings: HashMap::new(),
            reading_asked: HashSet::new(),
            home_reading: HomeReading::new(cx.focus_handle(), controls::tab_handle(cx)),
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
            earlier_shown: 0,
            relayout: false,
            reply_box,
            box_text: None,
            window: window.window_handle(),
            taking: false,
            dean_box,
            answer_box,
            ask_box,
            reply_focused: false,
            dean_focused: false,
            answer_focused: false,
            ask_focused: false,
            reply_placeholder: to_dean,
            appealing: Vec::new(),
            sending: None,
            sending_box: None,
            in_flight: None,
            notices: send::Notices::default(),
            drafts: HashMap::new(),
            chip_focus: HashMap::new(),
            viewing: None,
            place: Place::default(),
            left_at: None,
            away: None,
            focused_question: None,
            page_focus: cx.focus_handle(),
            room_focus: cx.focus_handle(),
            room_terminal_focus: controls::tab_handle(cx),
            room_blocked_auto: None,
            handoff_focus: controls::tab_handle(cx),
            exam_card_focus: None,
            exam_card_auto: None,
            blocked_focus: HashMap::new(),
            blocked_auto: None,
            bar_focus: BarFocus::new(cx),
            settings_bar_focus: SettingsBarFocus::new(cx),
            viewer_focus: cx.focus_handle(),
            viewer_close_focus: controls::tab_handle(cx),
            viewer_before: None,
            subjects_focus: cx.focus_handle(),
            subjects_before: None,
            settings_focus: cx.focus_handle(),
            settings_before: None,
            lab_focus: cx.focus_handle(),
            lab_close_focus: controls::tab_handle(cx),
            lab_before: None,
            lab_check_focus: controls::tab_handle(cx),
            lab_stop_focus: controls::tab_handle(cx),
            lab_output_focus: controls::tab_handle(cx),
            day_focus: cx.focus_handle(),
            day_first_focus: controls::tab_handle(cx),
            day_before: None,
            in_exam_room: false,
            list_bounds: Rc::new(Cell::new(Bounds::default())),
            exam_card_seen: Rc::new(Cell::new(false)),
            exam_card_visible: Rc::new(Cell::new(None)),
            focus_check: false,
            last_narrow: None,
            minutes_busy: false,
            minutes_next: None,
            holding: None,
            hold_busy: None,
            hold_error: None,
            day_width: widths.day,
            day_resizing: false,
            day_open: false,
            day_scroll: ScrollHandle::new(),
            home_scroll: ScrollHandle::new(),
            room_scroll: ScrollHandle::new(),
            room_scroll_state: RoomScroll::default(),
            room_suppress_autoscroll: Rc::new(Cell::new(false)),
            room_reveal_answer: Rc::new(Cell::new(false)),
            room_reveal_ask: Rc::new(Cell::new(false)),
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
            output_scroll_bottom: Rc::new(Cell::new(false)),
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
        let way = self.place.on_the_way.iter().map(|way| &way.sent.draft);
        let carried = self
            .place
            .carrying
            .iter()
            .map(|carried| &carried.draft.draft);
        let aside = self.place.aside.drafts().chain(way).chain(carried);
        let files = self
            .drafts
            .values()
            .chain(aside)
            .flat_map(|draft| draft.files.iter());
        files.filter(|file| file.temporary).cloned().collect()
    }

    pub fn reply_box(&self) -> Entity<TextareaState> {
        self.reply_box.clone()
    }

    fn focus_reply_box(&mut self, window: &mut Window, cx: &mut App) {
        self.show_box_text(window, cx);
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
        self.place.recipient(self.views())
    }

    /// Identifies the send currently on its way, from whichever box started it.
    fn in_flight(&self) -> Option<InFlight> {
        self.place
            .on_the_way
            .as_ref()
            .map(|way| way.in_flight())
            .or_else(|| self.in_flight.clone())
    }

    /// The room that has the window.
    fn room(&self) -> Option<Room> {
        let views = self.views();
        let in_flight = self.in_flight();
        let pending = in_flight
            .as_ref()
            .and_then(|sending| sending.pending_id(views.messages, views.sessions));
        self.place
            .room(views)
            .map(|room| room.without_pending(pending))
    }

    /// What an event is judged against, with no control pressed that takes a draft along.
    fn world(&self) -> World<'_> {
        World {
            views: self.views(),
            takes: false,
            limits: self.limits,
            now: Local::now(),
        }
    }

    /// Takes an event that moves the learner or re-aims the box through `model::step`,
    /// then works the thread out again, so all of it agrees before anything draws.
    fn go(&mut self, event: Event, cx: &mut Context<Self>) {
        let landed = self.step(event, cx);
        self.rebuild(cx);
        if let Some(key) = landed {
            self.open_at_results(&key, cx);
        }
    }

    /// Hands the event to `model::step` with the thread box's draft, and takes back what
    /// it leaves in the box.
    fn step(&mut self, event: Event, cx: &mut Context<Self>) -> Option<String> {
        let mut place = std::mem::take(&mut self.place);
        let text = self.thread_text(cx);
        let mut boxed = Boxed {
            text: text.clone(),
            draft: self.drafts.remove(&Which::Thread).unwrap_or_default(),
            appealing: std::mem::take(&mut self.appealing),
        };
        let takes = std::mem::take(&mut self.taking);
        let world = World {
            takes,
            ..self.world()
        };
        let landed = model::step(&mut place, event, &world, &mut boxed);
        self.place = place;
        self.drafts.insert(Which::Thread, boxed.draft);
        self.appealing = boxed.appealing;
        if boxed.text != text {
            self.box_text = Some(boxed.text);
            // Before the next key reaches the box, so no key lands in the words it showed.
            let (window, entity) = (self.window, cx.entity());
            cx.defer(move |cx| {
                _ = window.update(cx, |_, window, cx| {
                    entity.update(cx, |this, cx| this.show_box_text(window, cx))
                });
            });
        }
        discard_later(std::mem::take(&mut self.place.aside.dropped), cx);
        landed
    }

    /// Works the thread out again and changes only the rows that differ, so the list
    /// keeps its place.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let in_thread = self.layers_at(None, cx).in_thread(self.home);
        let scroller = self.scroller.read(cx);
        let at_end = model::at_thread_end(
            in_thread,
            &self.rows,
            scroller.logical_scroll_top().item_ix,
            scrolled_up(scroller),
        );
        let away = self.away.take();
        let results_of = self.step(Event::Look { at_end, away }, cx);
        let recipient = self.recipient();
        let in_flight = self.in_flight();
        let thread = model::thread(
            self.views(),
            Show {
                recipient: &recipient,
                sending: self.writing_back(&recipient),
                toggled: &self.toggled,
                days: self.days_back,
                now: Local::now(),
                stay: self.place.stay.as_ref(),
                in_flight: in_flight.as_ref(),
            },
        );
        self.most_days_back = thread.earlier;
        let mut rows = thread.rows;
        if let Some(way) = &self.place.on_the_way {
            let shown = self.place.shown(self.views());
            model::with_on_the_way(&mut rows, way, self.views(), shown.as_ref());
        }
        splice(&self.scroller, &mut self.rows, rows, cx);
        self.relayout = true;
        if let Some(key) = results_of {
            self.open_at_results(&key, cx);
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
            self.clear_subjects_state();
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

    /// A send is on its way to the conversation the box writes to, whose session is then
    /// shown writing: the thread's send by the conversation it went to, the home page's by
    /// the dean.
    fn writing_back(&self, recipient: &Recipient) -> bool {
        let shown = Pin::from(recipient);
        match (self.sending_box, &self.place.on_the_way, shown) {
            (Some(Which::Thread), Some(way), Some(shown)) => {
                model::same(&way.to, &shown, self.sessions())
            }
            (Some(Which::Dean), _, _) => recipient.role() == Role::Dean,
            _ => false,
        }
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
            return Some(format!("Could not read your study folder: {error}"));
        }
        match &self.today.value {
            Some(today) if !today.channel => Some(
                "In-app messages are turned off for this study folder. Turn them on in Settings."
                    .into(),
            ),
            _ => None,
        }
    }
}

/// The frame of a page that is not the thread: the thread's measure, and no row before.
fn page_frame(now: DateTime<Local>, files: Option<Shelf>, cx: &App) -> Frame {
    Frame::plain(
        Palette::get(cx),
        Palette::is_dark(cx),
        px(MEASURE),
        px(WIDE),
        now,
        files,
    )
}

/// The list is scrolled up from its end: it stopped following its newest row and has not
/// come back to it. The list's own answer needs every row's height, and rows it has not
/// laid out yet have none, as after a splice or a landing until the next frame.
pub(super) fn scrolled_up(state: &MessageScrollerState) -> bool {
    !state.is_following_tail()
}

/// Puts `rows` in place of `old`, changing only the rows that differ. A list scrolled up
/// keeps its place: the row at its top stays there, wherever the rows put it now.
fn splice(
    scroller: &Entity<MessageScrollerState>,
    old: &mut Rc<Vec<Row>>,
    rows: Vec<Row>,
    cx: &mut App,
) {
    let before = old.len();
    let same = old.iter().zip(&rows).take_while(|(a, b)| a == b).count();
    let after = rows.len();
    let state = scroller.read(cx);
    let top = state.logical_scroll_top();
    let kept = if scrolled_up(state) && top.item_ix >= same {
        model::same_place(old, &rows, top.item_ix)
    } else {
        None
    };
    *old = Rc::new(rows);
    if same < before || same < after {
        scroller.update(cx, |state, cx| {
            _ = state.splice(same..before, after - same, cx);
            // How far into a row the learner had scrolled means nothing in another row.
            if let Some(kept) = kept {
                let offset_in_item = if kept.same_row {
                    top.offset_in_item
                } else {
                    px(0.)
                };
                _ = state.scroll_to_offset(
                    ListOffset {
                        item_ix: kept.index,
                        offset_in_item,
                    },
                    cx,
                );
            }
        });
    }
}
