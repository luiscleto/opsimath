//! The window: the home page, the day column, the thread and the reply box, the exam room
//! and the Subjects sheet, kept up to date from `opsi`'s views.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, Local, NaiveDate};
use gpui_kit::component::input::{InputEvent, Paste, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use notify::event::{CreateKind, RemoveKind};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::drafts::{self, Attached, Draft, Which};
use crate::files::{self, Shelf, Tray};
use crate::model::{
    self, Landing, Pick, Pin, Placement, Recipient, Room, Row, Show, Terminal, Views,
};
use crate::opsi::{Opsi, Stop};
use crate::settings::{self, Widths};
use crate::setup_view::{self, Settings, SettingsEvent};
use crate::theme::{self, Choice, Palette, SANS};
use crate::thread::{self, Card, Frame, MEASURE, OnAppeal, WIDE};
use crate::views::{
    Delivery, Kind, Lab, Limits, LogEntry, MapTopic, Message, PastRun, Role, Session, Source, Time,
    Today,
};
use crate::{SwitchTheme, alert, confine, day, home, lab, room, subjects, terminal};

/// Below this width the day column folds into a button in the top bar, and the lab drawer
/// opens over the thread.
const NARROW: f32 = 1000.;
/// The narrowest the thread gets beside the lab drawer.
const LEAST_THREAD: f32 = 560.;
/// The longest the window goes without reading every view, as the herdr-app panel does.
const REFRESH: Duration = Duration::from_secs(60);
/// How often the window asks whether a working session has stopped.
const TICK: Duration = Duration::from_millis(1500);
/// How often the file watcher's events are collected.
const SETTLE: Duration = Duration::from_millis(250);
/// How many pictures stay decoded before the window lets go of them all.
const KEPT_PICTURES: usize = 32;
/// How many runs `opsi sessions --past` is asked for, and how many more per earlier day
/// the thread reaches back, for the results cards of past chapters.
const PAST_RUNS: usize = 20;
const PAST_RUNS_PER_DAY: usize = 10;
/// How many of a subject's records the Subjects sheet reads.
const SUBJECT_RECORDS: usize = 2000;

/// The last good value of a view, and why the latest read failed, if it did.
struct Loaded<T> {
    value: Option<T>,
    error: Option<String>,
    /// When the read that gave them began.
    read: Option<Instant>,
}

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Loaded {
            value: None,
            error: None,
            read: None,
        }
    }
}

impl<T> Loaded<T> {
    /// Keeps what a read that began at `began` gave, unless a read that began later has
    /// already been kept: reads finish in any order.
    fn set_read(&mut self, began: Instant, result: anyhow::Result<T>) {
        if self.read.is_some_and(|read| read > began) {
            return;
        }
        self.read = Some(began);
        match result {
            Ok(value) => {
                self.value = Some(value);
                self.error = None;
            }
            Err(error) => self.error = Some(format!("{error:#}")),
        }
    }
}

/// What happened to the last message the learner sent, when it did not simply arrive.
enum Notice {
    Refused {
        role: Role,
        reason: String,
    },
    Unconfirmed(Role),
    /// The box holds a message to this session, which an appeal would mix with.
    Occupied(Role),
}

/// A subject whose putting-off choices are open in the day column.
pub struct Holding {
    pub topic: String,
    /// The days to pick from are showing.
    pub picking: bool,
}

/// The Subjects sheet: the subject shown, its open lesson and its records.
struct SubjectsSheet {
    topic: String,
    open: Option<String>,
    log: Loaded<Vec<LogEntry>>,
}

/// The lab of the lesson the box writes to.
struct LabState {
    /// The lesson, as `topic/node`.
    key: String,
    /// Tells this lesson's state apart from an earlier one of the same lesson, whose reads
    /// may still be on their way.
    generation: u64,
    lab: Loaded<Lab>,
    reading: bool,
    read_again: bool,
    /// When the check shown was run, so a newer one opens its output at the end.
    shown_check: Option<Time>,
    /// The drawer's contents from the last good read, and the day they were worked out
    /// on, since a check's time reads differently from the next day.
    prepared: Option<(Rc<lab::Prepared>, NaiveDate)>,
}

/// What a finished read of the lab asks for next.
#[derive(Debug, PartialEq)]
struct LabRead {
    /// A change came while it read: read again.
    again: bool,
    /// It shows a newer check than the one shown before.
    newer: bool,
}

impl LabState {
    fn new(key: String, generation: u64) -> LabState {
        LabState {
            key,
            generation,
            lab: Loaded::default(),
            reading: false,
            read_again: false,
            shown_check: None,
            prepared: None,
        }
    }

    /// Starts a read, unless one is on its way: that one then reads again when it is done.
    fn begin_read(&mut self) -> bool {
        if self.reading {
            self.read_again = true;
            return false;
        }
        self.reading = true;
        true
    }

    fn finish_read(&mut self, began: Instant, result: anyhow::Result<Lab>) -> LabRead {
        self.reading = false;
        self.lab.set_read(began, result);
        self.prepared = None;
        let at = self.last_check_at();
        let newer = at != self.shown_check;
        self.shown_check = at;
        LabRead {
            again: std::mem::take(&mut self.read_again),
            newer,
        }
    }

    fn last_check_at(&self) -> Option<Time> {
        self.lab
            .value
            .as_ref()
            .and_then(|lab| lab.last_check.as_ref())
            .map(|check| check.at)
    }

    /// Works the drawer's contents out again if the lab was read since, or the day turned.
    fn prepare(&mut self, now: DateTime<Local>) {
        let today = now.date_naive();
        if self.prepared.as_ref().is_some_and(|(_, on)| *on == today) {
            return;
        }
        self.prepared = self
            .lab
            .value
            .as_ref()
            .map(|lab| (Rc::new(lab::prepare(model::lab_card(lab, now))), today));
    }
}

/// A check on its way: its lesson, the lesson's title, and what stops it. A window or a
/// vault that goes away stops its check.
struct Checking {
    key: String,
    title: String,
    stop: Arc<Stop>,
}

impl Drop for Checking {
    fn drop(&mut self) {
        self.stop.ask();
    }
}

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

/// Asks the window around the workspace to open the vault in another folder, readied
/// for the app, or, with false, to set one up there.
pub struct OpenVault(pub PathBuf, pub bool);

impl EventEmitter<OpenVault> for Workspace {}

pub struct Workspace {
    opsi: Opsi,
    /// The Settings page, in place of the home page while it is open.
    settings: Option<Entity<Settings>>,
    /// How many files a message may carry and how large; none while unread, or from an
    /// opsi that cannot attach files, which shows no way to attach them.
    limits: Option<Limits>,
    /// The files waiting in each box.
    drafts: HashMap<Which, Draft>,
    /// A picture of a message opened larger.
    viewing: Option<PathBuf>,
    today: Loaded<Today>,
    sessions: Loaded<Vec<Session>>,
    messages: Loaded<Vec<Message>>,
    map: Loaded<Vec<MapTopic>>,
    past: Loaded<Vec<PastRun>>,
    rows: Rc<Vec<Row>>,
    /// Chapters the learner opened or folded, against how each starts.
    toggled: HashSet<String>,
    /// The subjects whose folded resume notes the home page shows.
    notes_open: HashSet<String>,
    /// How many earlier days the thread reaches back, and how many it could.
    days: usize,
    earlier: usize,
    /// The home page shows instead of the thread; none until the first read decides.
    home: Option<bool>,
    scroller: Entity<MessageScrollerState>,
    composer: Entity<TextareaState>,
    /// The home page's box to the dean, a draft of its own.
    dean_draft: Entity<TextareaState>,
    answer: Entity<TextareaState>,
    ask: Entity<TextareaState>,
    pick: Option<Pick>,
    pin: Option<Pin>,
    /// The appeal's first words while the box holds an appeal, which is told, never sent
    /// as an answer.
    appealing: Option<String>,
    sending: Option<Role>,
    /// The box whose message is on its way.
    sending_box: Option<Which>,
    notice: Option<Notice>,
    /// The box the notice is about; only that box shows it.
    notice_box: Which,
    starting: bool,
    start_error: Option<String>,
    loading: bool,
    load_again: bool,
    /// A change of the day's minutes is on its way, and the one chosen since.
    minutes_busy: bool,
    minutes_next: Option<u32>,
    polling: bool,
    last_read: Instant,
    theme: Choice,
    /// The day column's width, and whether the learner is dragging its edge.
    day_width: f32,
    resizing: bool,
    day_open: bool,
    composer_focused: bool,
    dean_focused: bool,
    answer_focused: bool,
    ask_focused: bool,
    placeholder: &'static str,
    /// The examiner's run whose room the learner stepped out of.
    left_room: Option<Time>,
    /// The question the answer field was last focused for.
    focused_question: Option<String>,
    /// Holds focus in the room when no field does, so its shortcuts still work.
    focus: FocusHandle,
    subjects: Option<SubjectsSheet>,
    holding: Option<Holding>,
    /// The subject being put off or resumed, and why the last change failed.
    hold_busy: Option<String>,
    hold_error: Option<(String, String)>,
    readings: HashMap<String, Vec<Source>>,
    reading_asked: HashSet<String>,
    /// The pictures of messages, chips and the viewer, once read; let go of with the
    /// workspace.
    images: Entity<RetainAllImageCache>,
    /// Where each message's files are, from the last read of the messages.
    attachment_files: Rc<Found>,
    /// What came of showing the terminal of each session waiting on one, by session id.
    terminals: HashMap<String, Terminal>,
    /// The app notifies when a session starts to wait for the learner.
    notifications: bool,
    /// The window is the one in use, so what waits shows there.
    window_active: bool,
    lab: Option<LabState>,
    /// How many lab states there have been, to tell them apart.
    lab_generations: u64,
    /// How many reads of the lab have begun, so opsi's words on a check are matched with
    /// a read that began after it.
    lab_reads: u64,
    /// The tutor's run whose lab drawer is open, by session and start: a new lesson starts
    /// with it closed, even in a session whose id the host gave again.
    drawer: Option<(String, Time)>,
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
    /// The vault's folder as the watcher names it, which may differ from the one given.
    watch_root: Option<PathBuf>,
    /// The folders watched for the lab now, shared with the background that changes them.
    lab_watched: Arc<Mutex<Vec<PathBuf>>>,
    /// Shared with the background, where new folders are added to it.
    watcher: Option<Arc<Mutex<RecommendedWatcher>>>,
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
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(placeholder(&Recipient::NewDean, false, false))
        });
        let dean_draft = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(placeholder(&Recipient::NewDean, false, false))
        });
        let answer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(4, 14)
                .placeholder("Write your answer")
        });
        let ask = cx.new(|cx| {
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
            cx.subscribe_in(&composer, window, Self::on_input),
            cx.subscribe_in(&dean_draft, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { shift: false, .. } => this.send_home(window, cx),
                    InputEvent::Focus => this.dean_focused = true,
                    InputEvent::Blur => this.dean_focused = false,
                    InputEvent::Change => this.notice = None,
                    _ => {}
                }
                cx.notify();
            }),
            cx.subscribe_in(&answer, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter {
                        secondary: true, ..
                    } => this.answer_question(window, cx),
                    InputEvent::Change => this.notice = None,
                    InputEvent::Focus => this.answer_focused = true,
                    InputEvent::Blur => this.answer_focused = false,
                    _ => {}
                }
                cx.notify();
            }),
            cx.subscribe_in(&ask, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { shift: false, .. } => this.ask_examiner(window, cx),
                    InputEvent::Change => this.notice = None,
                    InputEvent::Focus => this.ask_focused = true,
                    InputEvent::Blur => this.ask_focused = false,
                    _ => {}
                }
                cx.notify();
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::apply(this.theme, window, cx);
            }),
            cx.observe_window_activation(window, |this, window, _| {
                this.window_active = window.is_window_active();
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
            settings: None,
            limits: None,
            drafts: HashMap::new(),
            viewing: None,
            today: Loaded::default(),
            sessions: Loaded::default(),
            messages: Loaded::default(),
            map: Loaded::default(),
            past: Loaded::default(),
            rows: Rc::new(Vec::new()),
            toggled: HashSet::new(),
            notes_open: HashSet::new(),
            days: 0,
            earlier: 0,
            home: None,
            scroller,
            composer,
            dean_draft,
            answer,
            ask,
            pick: None,
            pin: None,
            appealing: None,
            sending: None,
            sending_box: None,
            notice: None,
            notice_box: Which::Thread,
            starting: false,
            start_error: None,
            loading: false,
            load_again: false,
            minutes_busy: false,
            minutes_next: None,
            polling: false,
            last_read: Instant::now(),
            theme,
            day_width: widths.day,
            resizing: false,
            day_open: false,
            composer_focused: false,
            dean_focused: false,
            answer_focused: false,
            ask_focused: false,
            placeholder: placeholder(&Recipient::NewDean, false, false),
            left_room: None,
            focused_question: None,
            focus: cx.focus_handle(),
            subjects: None,
            holding: None,
            hold_busy: None,
            hold_error: None,
            readings: HashMap::new(),
            reading_asked: HashSet::new(),
            terminals: HashMap::new(),
            attachment_files: Rc::new(HashMap::new()),
            images: RetainAllImageCache::new(cx),
            notifications,
            window_active: window.is_window_active(),
            lab: None,
            lab_generations: 0,
            lab_reads: 0,
            drawer: None,
            lab_width: widths.lab,
            lab_resizing: false,
            checking: None,
            check_said: None,
            output_scroll: ScrollHandle::new(),
            scroll_output: false,
            watch_root: None,
            lab_watched: Arc::new(Mutex::new(Vec::new())),
            watcher: None,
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

    pub fn composer(&self) -> Entity<TextareaState> {
        self.composer.clone()
    }

    fn focus_composer(&self, window: &mut Window, cx: &mut App) {
        self.composer
            .update(cx, |state, cx| state.focus(window, cx));
    }

    /// Asks for the sessions' status often while one works, so "is writing" clears soon
    /// after it stops, every other tick while one is open, and reads every view at the
    /// quiet rate otherwise.
    fn keep_up(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut tick: u64 = 0;
            loop {
                cx.background_executor().timer(TICK).await;
                tick += 1;
                let alive = this.update(cx, |this, cx| {
                    // A session stopped on a prompt in its terminal writes nothing the
                    // watcher sees: while one is open, the sessions are asked now and then.
                    let open = this.sessions().iter().any(|s| s.role.speaks());
                    let busy = model::busy(this.sessions()) || this.sending.is_some();
                    if this.last_read.elapsed() >= REFRESH {
                        this.refresh(cx);
                        this.watch_lab(cx);
                        if this.limits.is_none() {
                            this.read_limits(cx);
                        }
                    } else if busy || (open && tick.is_multiple_of(2)) {
                        this.poll_sessions(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads the sessions alone; a change reads every view.
    fn poll_sessions(&mut self, cx: &mut Context<Self>) {
        if self.polling || self.loading {
            return;
        }
        self.polling = true;
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let sessions = cx
                .background_executor()
                .spawn(async move { opsi.sessions() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.polling = false;
                let changed = match (&sessions, &this.sessions.value) {
                    (Ok(new), Some(old)) => new != old,
                    _ => true,
                };
                if changed {
                    this.keep_sessions(began, sessions, cx);
                    this.rebuild(cx);
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    /// Watches the vault from the background, since setting up the watches reads its
    /// folders. Without a watcher the views are still read every minute.
    fn start_watching(&self, cx: &mut Context<Self>) {
        let Some(vault) = self.opsi.vault().map(Path::to_path_buf) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move {
                    // Events name the folder as the system does, which a relative path
                    // or a link in the one given would not match.
                    let root = vault.canonicalize().unwrap_or(vault);
                    watch(&root).map(|(watcher, events)| (watcher, events, root))
                })
                .await;
            match made {
                Ok((watcher, events, root)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.watcher = Some(Arc::new(Mutex::new(watcher)));
                        this.watch_root = Some(root.clone());
                        this.watch_lab(cx);
                        this.follow_changes(events, root, cx);
                    });
                }
                Err(error) => eprintln!("the vault is not watched: {error}"),
            }
        })
        .detach();
    }

    fn follow_changes(
        &self,
        events: Receiver<notify::Result<notify::Event>>,
        vault: PathBuf,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SETTLE).await;
                let events: Vec<notify::Event> = events.try_iter().filter_map(Result::ok).collect();
                let changed = events.iter().any(|event| relevant(&vault, event));
                let sources = events.iter().any(|event| {
                    relevant(&vault, event)
                        && event.paths.iter().any(|p| p.ends_with("resources.md"))
                });
                let config = events.iter().any(|event| {
                    relevant(&vault, event)
                        && event
                            .paths
                            .iter()
                            .any(|p| p == &vault.join("opsimath.toml"))
                });
                let folders = new_folders(&vault, &events);
                let made = !folders.is_empty();
                if !folders.is_empty() {
                    let watcher = this.update(cx, |this, _| this.watcher.clone());
                    if let Ok(Some(watcher)) = watcher {
                        cx.background_executor()
                            .spawn(async move {
                                if let Ok(mut watcher) = watcher.lock() {
                                    for folder in &folders {
                                        let _ = watcher.watch(folder, RecursiveMode::NonRecursive);
                                    }
                                }
                            })
                            .await;
                    }
                }
                let alive = this.update(cx, |this, cx| {
                    let Some(key) = this.lab.as_ref().map(|state| state.key.clone()) else {
                        return;
                    };
                    let change = events
                        .iter()
                        .map(|event| touches_lab(&vault, &key, event))
                        .max()
                        .unwrap_or(LabChange::None);
                    // A subject's folder made just now may already hold the lab's.
                    if change == LabChange::Folders || made {
                        this.watch_lab(cx);
                    } else if change == LabChange::Files {
                        this.read_lab(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
                if !changed {
                    continue;
                }
                let alive = this.update(cx, |this, cx| {
                    if sources {
                        this.reading_asked.clear();
                    }
                    if config {
                        this.read_limits(cx);
                    }
                    this.refresh(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads every view. One read at a time; a change during a read asks for one more.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.load_again = true;
            return;
        }
        self.loading = true;
        let opsi = self.opsi.clone();
        let runs = PAST_RUNS + self.days * PAST_RUNS_PER_DAY;
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let (today, sessions, messages, map, past) = cx
                .background_executor()
                .spawn(async move {
                    std::thread::scope(|scope| {
                        let today = scope.spawn(|| opsi.today());
                        let sessions = scope.spawn(|| opsi.sessions());
                        let map = scope.spawn(|| opsi.map());
                        let past = scope.spawn(|| opsi.past(runs));
                        let messages = opsi.messages();
                        let files = found_files(opsi.vault(), &messages);
                        (
                            joined(today),
                            joined(sessions),
                            (messages, files),
                            joined(map),
                            joined(past),
                        )
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.today.set_read(began, today);
                this.keep_sessions(began, sessions, cx);
                this.keep_messages(began, messages);
                this.map.set_read(began, map);
                this.past.set_read(began, past);
                if this.home.is_none() && this.sessions.value.is_some() {
                    let open = this.sessions().iter().any(|s| s.role.speaks());
                    this.home = Some(!open);
                }
                this.loading = false;
                this.last_read = Instant::now();
                this.rebuild(cx);
                if this.subjects.is_some() {
                    this.load_subject_log(cx);
                }
                if std::mem::take(&mut this.load_again) {
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    /// Keeps a read of the sessions, and notifies of what started to wait for the learner
    /// since the read before, unless the learner turned that off or the window is the
    /// one in use, where it shows.
    fn keep_sessions(
        &mut self,
        began: Instant,
        read: anyhow::Result<Vec<Session>>,
        cx: &mut Context<Self>,
    ) {
        let before = self.sessions.value.clone();
        self.sessions.set_read(began, read);
        let Some(after) = &self.sessions.value else {
            return;
        };
        let summaries = model::to_notify(
            before.as_deref(),
            after,
            self.notifications,
            self.window_active,
        );
        if summaries.is_empty() {
            return;
        }
        cx.background_executor()
            .spawn(async move {
                for summary in summaries {
                    if let Err(error) = alert::send(&summary) {
                        eprintln!("could not notify: {error:#}");
                    }
                }
            })
            .detach();
    }

    /// Keeps a read of the messages, with where their files are found in the vault.
    fn keep_messages(&mut self, began: Instant, read: (anyhow::Result<Vec<Message>>, Found)) {
        let (messages, files) = read;
        self.messages.set_read(began, messages);
        if self.messages.read == Some(began) {
            self.attachment_files = Rc::new(files);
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
            past: self.past.value.as_deref().unwrap_or_default(),
        }
    }

    fn recipient(&self, _cx: &App) -> Recipient {
        let examining = model::room(self.views()).map(|room| room.examiner.id);
        model::recipient(
            self.sessions(),
            self.messages(),
            self.pick.as_ref(),
            self.pin.as_ref(),
            examining.as_deref(),
        )
    }

    /// An older chapter is in view, so the box's text is not a reply to what shows.
    fn reading_back(&self, cx: &App) -> bool {
        let state = self.scroller.read(cx);
        model::new_message(
            &self.rows,
            state.logical_scroll_top().item_ix,
            state.is_scrolled_up(),
        )
    }

    /// Holds the box to whom it names now if it has text, else lets it follow again.
    fn pin_box(&mut self, cx: &App) {
        self.pin = None;
        if self.thread_has_draft(cx) {
            self.pin = Pin::from(&self.recipient(cx));
        }
    }

    /// The thread's box holds words or files for whom it names.
    fn thread_has_draft(&self, cx: &App) -> bool {
        !self.composer.read(cx).value().trim().is_empty() || self.has_files(Which::Thread)
    }

    /// The room, unless the learner stepped out of this run's.
    fn room(&self) -> Option<Room> {
        model::room(self.views()).filter(|room| self.left_room != Some(room.examiner.run))
    }

    /// Works the thread out again and changes only the rows that differ, so the list
    /// keeps its place.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        if self
            .pick
            .as_ref()
            .is_some_and(|pick| model::lapsed(pick, self.messages()))
        {
            self.pick = None;
        }
        let recipient = self.recipient(cx);
        let thread = model::thread(
            self.views(),
            Show {
                recipient: &recipient,
                sending: self.sending.is_some(),
                toggled: &self.toggled,
                days: self.days,
                now: Local::now(),
            },
        );
        self.earlier = thread.earlier;
        splice(&self.scroller, &mut self.rows, thread.rows, cx);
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
        let lesson = lesson_key(recipient.session());
        if let Some(key) = &lesson {
            self.want_reading(key.clone(), cx);
        }
        self.want_lab(lesson, cx);
        cx.notify();
    }

    /// Shows the terminal of a session waiting on a prompt there: its host brings the
    /// window forward, else a terminal opens on it through the system's, else the command
    /// to run shows.
    fn show_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.terminals.get(id) == Some(&Terminal::Asking) {
            return;
        }
        self.terminals.insert(id.to_string(), Terminal::Asking);
        cx.notify();
        let opsi = self.opsi.clone();
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let focused = match opsi.focus(&asked) {
                        Ok(focused) => focused,
                        Err(error) => return Terminal::Failed(format!("{error:#}")),
                    };
                    match model::after_focus(&focused, terminal::can_open()) {
                        Terminal::Open(argv) => match terminal::open(&argv) {
                            Ok(()) => Terminal::Opened,
                            Err(_) => Terminal::Command(model::shell_line(&argv)),
                        },
                        other => other,
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A session that answered its prompt meanwhile needs nothing more.
                if this.terminals.contains_key(&id) {
                    this.terminals.insert(id, outcome);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The terminals' states and the button that shows one, for whatever draws a notice.
    fn terminals_view(&self, cx: &mut Context<Self>) -> thread::Terminals {
        let entity = cx.entity();
        thread::Terminals {
            states: Rc::new(self.terminals.clone()),
            on_show: Rc::new(move |id, _, cx| {
                entity.update(cx, |this, cx| this.show_terminal(id, cx))
            }),
            dark: Palette::is_dark(cx),
        }
    }

    /// Follows the lab of the lesson the box writes to: watched and read when the lesson
    /// changes.
    fn want_lab(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        if self.lab.as_ref().map(|lab| &lab.key) == key.as_ref() {
            return;
        }
        self.lab_generations += 1;
        let generation = self.lab_generations;
        self.lab = key.map(|key| LabState::new(key, generation));
        self.watch_lab(cx);
    }

    /// Reads the lab with `opsi lab`. One read at a time; a change during a read asks for
    /// one more.
    fn read_lab(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.lab else {
            return;
        };
        if !state.begin_read() {
            return;
        }
        self.lab_reads += 1;
        let read = self.lab_reads;
        let (key, generation) = (state.key.clone(), state.generation);
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let lab = cx
                .background_executor()
                .spawn(async move { opsi.lab(&key) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = this.lab.as_mut().filter(|s| s.generation == generation) else {
                    return;
                };
                let done = state.finish_read(began, lab);
                if done.newer {
                    this.scroll_output = true;
                }
                let at = state.last_check_at();
                let key = state.key.clone();
                if let Some((said_key, said, from)) = &mut this.check_said
                    && *said_key == key
                    && read > *from
                    && !said.read(at)
                {
                    this.check_said = None;
                }
                if done.again {
                    this.read_lab(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Watches the folders on the way to the lab's files and the check opsi keeps, each
    /// alone, so the lab's build folders stay unwatched, and no longer those of the lesson
    /// before. Then reads the lab, so nothing written before a watch began is missed.
    fn watch_lab(&mut self, cx: &mut Context<Self>) {
        let (Some(watcher), Some(root)) = (self.watcher.clone(), self.watch_root.clone()) else {
            self.read_lab(cx);
            return;
        };
        let wanted = match &self.lab {
            Some(state) => lab_folders(&root, &state.key),
            None => Vec::new(),
        };
        let watched = self.lab_watched.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    let Ok(mut watcher) = watcher.lock() else {
                        return;
                    };
                    let Ok(mut watched) = watched.lock() else {
                        return;
                    };
                    for folder in watched.iter().filter(|f| !wanted.contains(f)) {
                        let _ = watcher.unwatch(folder);
                    }
                    *watched = wanted
                        .into_iter()
                        .filter(|folder| folder.is_dir())
                        .filter(|folder| watcher.watch(folder, RecursiveMode::NonRecursive).is_ok())
                        .collect();
                })
                .await;
            let _ = this.update(cx, |this, cx| this.read_lab(cx));
        })
        .detach();
    }

    /// Runs the lab's check with `opsi check`, then reads the lab again for its result.
    /// One check runs at a time.
    fn run_check(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &self.lab else {
            return;
        };
        if self.checking.is_some() {
            return;
        }
        let key = state.key.clone();
        let title = state
            .lab
            .value
            .as_ref()
            .map_or_else(|| key.clone(), |lab| lab.title.clone());
        let stop = Arc::new(Stop::default());
        self.checking = Some(Checking {
            key: key.clone(),
            title,
            stop: stop.clone(),
        });
        self.check_said = None;
        cx.notify();
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let asked = key.clone();
            let result = cx
                .background_executor()
                .spawn(async move { opsi.check(&asked, stop) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.checking = None;
                let lines = match result {
                    Ok(notes) => notes,
                    Err(error) => vec![format!("{error:#}")],
                };
                if !lines.is_empty() {
                    let lines = lines.iter().map(|l| model::capitalise_keep_article(l));
                    let said = model::Said::new(lines.collect());
                    this.check_said = Some((key, said, this.lab_reads));
                }
                this.read_lab(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the lab's folder with the system's opener, only where it really is a folder
    /// inside the vault: opsi names it from data anyone may have shaped.
    fn open_lab_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let (Some(vault), Some(key)) = (
            self.opsi.vault().map(Path::to_path_buf),
            self.lab.as_ref().map(|state| state.key.clone()),
        ) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { confine::lab_folder(&vault, &folder) })
                .await;
            let _ = this.update(cx, |this, cx| match found {
                Some(folder) => cx.open_with_system(&folder),
                None => {
                    let said = "The lab folder is not a folder inside your vault, so it is not \
                                opened."
                        .to_string();
                    this.check_said = Some((key, model::Said::new(vec![said]), this.lab_reads));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn stop_check(&mut self, cx: &mut Context<Self>) {
        if let Some(checking) = &self.checking {
            checking.stop.ask();
        }
        cx.notify();
    }

    /// Reads a lesson's sources once, for the top bar's link and the Subjects sheet.
    fn want_reading(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.reading_asked.insert(key.clone()) {
            return;
        }
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let asked = key.clone();
            let sources = cx
                .background_executor()
                .spawn(async move { opsi.reading(&asked) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match sources {
                    Ok(sources) => {
                        this.readings.insert(key, sources);
                    }
                    Err(_) => {
                        this.reading_asked.remove(&key);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_input(
        &mut self,
        _: &Entity<TextareaState>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::PressEnter { shift: false, .. } => self.send(window, cx),
            InputEvent::Focus => self.composer_focused = true,
            InputEvent::Blur => self.composer_focused = false,
            InputEvent::Change => {
                self.notice = None;
                let text = self.composer.read(cx).value().to_string();
                let empty = !self.thread_has_draft(cx);
                if self
                    .appealing
                    .as_ref()
                    .is_some_and(|draft| !model::still_appealing(&text, draft))
                {
                    self.appealing = None;
                }
                if empty || self.pin.is_none() {
                    if !empty && self.reading_back(cx) {
                        self.scroller
                            .update(cx, |state, cx| state.scroll_to_end(cx));
                    }
                    self.pin_box(cx);
                    self.rebuild(cx);
                }
            }
            _ => {}
        }
        cx.notify();
    }

    fn ask_the_dean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick = Some(Pick {
            role: Role::Dean,
            session: None,
            after: self.messages().len(),
        });
        self.pin = None;
        self.pin_box(cx);
        self.notice = None;
        self.rebuild(cx);
        self.land(None, cx);
        self.focus_composer(window, cx);
    }

    /// Puts an appeal's first words in the box, after anything typed, addressed to the
    /// examiner if one is open, else to the dean, who files it once the learner sends it.
    fn appeal(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.composer.read(cx).value().to_string();
        let files = self.has_files(Which::Thread);
        let Some(text) = model::appeal_text(&typed, files, draft, self.appealing.is_some()) else {
            self.notice = Some(Notice::Occupied(self.recipient(cx).role()));
            self.notice_box = Which::Thread;
            self.focus_composer(window, cx);
            cx.notify();
            return;
        };
        let end = text.len();
        self.composer.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.set_selected_range(end..end, cx);
        });
        let examining = model::room(self.views()).is_some();
        let examiner = self.sessions().iter().any(|s| s.role == Role::Examiner);
        self.pick = Some(Pick {
            role: if examiner && !examining {
                Role::Examiner
            } else {
                Role::Dean
            },
            session: None,
            after: self.messages().len(),
        });
        self.appealing = Some(draft.to_string());
        self.pin = None;
        self.pin_box(cx);
        self.notice = None;
        self.rebuild(cx);
        self.land(None, cx);
        self.focus_composer(window, cx);
    }

    /// Answers the open question the box names, or tells its session. With no dean open,
    /// asking the dean starts one first.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Enter in a box behind the Subjects sheet sends nothing the learner cannot see.
        if self.subjects.is_some() {
            return;
        }
        let recipient = self.recipient(cx);
        if let Recipient::Closed(role) = recipient {
            self.notice = Some(Notice::Refused {
                role,
                reason: "it has closed".into(),
            });
            self.notice_box = Which::Thread;
            cx.notify();
            return;
        }
        let examining = model::room(self.views()).map(|room| room.examiner.id);
        let question = model::answers(&recipient, examining.as_deref(), self.appealing.is_some());
        self.deliver(self.composer.clone(), recipient, question, window, cx);
    }

    /// Sends the home page's box to the dean, starting one if none is open. The thread
    /// opens on the dean's chapter once it arrives; until then the text stays on the page.
    fn send_home(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.subjects.is_some() || self.settings.is_some() {
            return;
        }
        if self.sending.is_some()
            || (self.dean_draft.read(cx).value().trim().is_empty() && !self.has_files(Which::Dean))
        {
            return;
        }
        let recipient = match self.sessions().iter().find(|s| s.role == Role::Dean) {
            Some(dean) => Recipient::Session(dean.clone()),
            None => Recipient::NewDean,
        };
        self.deliver(self.dean_draft.clone(), recipient, None, window, cx);
    }

    /// Sends the room's answer field as the answer to the open question.
    fn answer_question(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(room) = self.room() else { return };
        let Some(question) = room.question.filter(Message::is_open_question) else {
            return;
        };
        let recipient = Recipient::Session(room.examiner);
        self.deliver(
            self.answer.clone(),
            recipient,
            Some(question.id),
            window,
            cx,
        );
    }

    /// Tells the examiner what the learner asks about the question, which stays open.
    fn ask_examiner(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(room) = self.room() else { return };
        let recipient = Recipient::Session(room.examiner);
        self.deliver(self.ask.clone(), recipient, None, window, cx);
    }

    /// Sends what `field` holds. What opsi did not confirm is looked up in the log; text
    /// that did not arrive stays in the field.
    fn deliver(
        &mut self,
        field: Entity<TextareaState>,
        recipient: Recipient,
        question: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = field.read(cx).value().trim().to_string();
        let which = if field == self.dean_draft {
            Which::Dean
        } else if field == self.answer {
            Which::Answer
        } else if field == self.ask {
            Which::Ask
        } else {
            Which::Thread
        };
        let no_files = self.drafts.get(&which).is_none_or(Draft::is_empty);
        if self.sending.is_some() || self.viewing.is_some() || (text.is_empty() && no_files) {
            return;
        }
        let files = self.drafts.entry(which).or_default().begin_send();
        let role = recipient.role();
        let mark = self.messages().last().map(|m| m.id.clone());
        let from_home = field == self.dean_draft;
        self.sending = Some(role);
        self.sending_box = Some(which);
        self.notice = None;
        self.rebuild(cx);
        self.scroller
            .update(cx, |state, cx| state.scroll_to_end(cx));
        let opsi = self.opsi.clone();
        cx.spawn_in(window, async move |this, cx| {
            let sent = text.clone();
            let (outcome, began, messages, sessions) = cx
                .background_executor()
                .spawn(async move {
                    let outcome =
                        hand_over(&opsi, &recipient, question, &sent, &files, mark.as_deref());
                    let began = Instant::now();
                    let messages = opsi.messages();
                    let files = found_files(opsi.vault(), &messages);
                    (outcome, began, (messages, files), opsi.sessions())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                this.sending_box = None;
                this.keep_messages(began, messages);
                this.keep_sessions(began, sessions, cx);
                let delivered = matches!(
                    outcome,
                    Some(Delivery {
                        delivered: true,
                        ..
                    })
                );
                let gone = this.drafts.entry(which).or_default().sent(delivered);
                discard_later(gone, cx);
                match outcome {
                    Some(Delivery {
                        delivered: true, ..
                    }) => {
                        let current = field.read(cx).value().to_string();
                        if let Some(rest) = model::after_send(&current, &text) {
                            field.update(cx, |state, cx| state.set_value(rest, window, cx));
                        }
                        if from_home {
                            this.pick = Some(Pick {
                                role: Role::Dean,
                                session: None,
                                after: this.messages().len(),
                            });
                            this.leave_home();
                            this.rebuild(cx);
                            this.land(None, cx);
                            this.focus_composer(window, cx);
                        } else if which == Which::Thread {
                            let rest = field.read(cx).value().to_string();
                            if rest.trim().is_empty() {
                                this.appealing = None;
                            }
                            let files = this.has_files(Which::Thread);
                            this.pin = model::pin_after_send(&rest, files, this.pin.take());
                        }
                    }
                    Some(Delivery { reason, .. }) => {
                        this.notice = Some(Notice::Refused {
                            role,
                            reason: reason.unwrap_or_else(|| "opsi gave no reason".into()),
                        })
                    }
                    None => this.notice = Some(Notice::Unconfirmed(role)),
                }
                this.notice_box = which;
                this.refresh(cx);
                this.rebuild(cx);
            });
        })
        .detach();
    }

    fn start(&mut self, args: Vec<String>, cx: &mut Context<Self>) {
        if self.starting {
            return;
        }
        self.starting = true;
        self.start_error = None;
        self.pick = None;
        self.leave_home();
        self.rebuild(cx);
        self.land(None, cx);
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { opsi.start(&args) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.starting = false;
                let started = result.map(|started| (model::start_outcome(&started), started.id));
                this.start_error = match started {
                    Ok((Ok(role), id)) => {
                        this.pick = role.map(|role| Pick {
                            role,
                            session: id,
                            after: this.messages().len(),
                        });
                        None
                    }
                    Ok((Err(reason), _)) => Some(reason),
                    Err(error) => Some(format!("{error:#}")),
                };
                this.rebuild(cx);
                this.land(None, cx);
                this.refresh(cx);
            });
        })
        .detach();
    }

    /// Sets the day's minutes, one change at a time; a choice made meanwhile follows.
    fn set_minutes(&mut self, minutes: u32, cx: &mut Context<Self>) {
        if self.minutes_busy {
            self.minutes_next = Some(minutes);
            return;
        }
        self.minutes_busy = true;
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { opsi.set_minutes(minutes) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.minutes_busy = false;
                this.today.set_read(began, result);
                this.rebuild(cx);
                if let Some(next) = this.minutes_next.take() {
                    this.set_minutes(next, cx);
                }
            });
        })
        .detach();
    }

    /// Sets the day column's width while its edge is dragged.
    fn drag_day_edge(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let width = settings::day_width(f32::from(x));
        if width != self.day_width {
            self.day_width = width;
            cx.notify();
        }
    }

    /// Keeps the day column's width for the next run; with `reset`, goes back to the
    /// usual width first.
    fn keep_day_width(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.resizing = false;
        if reset {
            self.day_width = settings::DAY_WIDTH;
        }
        let width = self.day_width;
        let ticket = settings::ticket("day-width");
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = settings::write("day-width", &width.to_string(), ticket) {
                    eprintln!("the day column's width will not be remembered: {error:#}");
                }
            })
            .detach();
        cx.notify();
    }

    /// The day column's edge, which drags to resize the column and resets on a double
    /// click.
    fn day_edge(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::get(cx);
        div()
            .id("day-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(self.day_width - 3.))
            .w(px(6.))
            .cursor_col_resize()
            .hover(|el| el.bg(p.rule2.opacity(0.5)))
            .when(self.resizing, |el| el.bg(p.rule2.opacity(0.5)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.click_count >= 2 {
                        this.keep_day_width(true, cx);
                    } else {
                        this.resizing = true;
                        cx.notify();
                    }
                }),
            )
    }

    /// Sets the lab drawer's width while its edge is dragged.
    fn drag_lab_edge(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = settings::lab_width(width);
        if width != self.lab_width {
            self.lab_width = width;
            cx.notify();
        }
    }

    /// Keeps the lab drawer's width for the next run; with `reset`, goes back to the
    /// usual width first.
    fn keep_lab_width(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.lab_resizing = false;
        if reset {
            self.lab_width = settings::LAB_WIDTH;
        }
        let width = self.lab_width;
        let ticket = settings::ticket("lab-width");
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = settings::write("lab-width", &width.to_string(), ticket) {
                    eprintln!("the lab drawer's width will not be remembered: {error:#}");
                }
            })
            .detach();
        cx.notify();
    }

    /// The lab drawer's edge, `left` from the window's, which drags like the day column's.
    fn lab_edge(&self, left: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::get(cx);
        div()
            .id("lab-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(left - 3.))
            .w(px(6.))
            .cursor_col_resize()
            .hover(|el| el.bg(p.rule2.opacity(0.5)))
            .when(self.lab_resizing, |el| el.bg(p.rule2.opacity(0.5)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if event.click_count >= 2 {
                        this.keep_lab_width(true, cx);
                    } else {
                        this.lab_resizing = true;
                        cx.notify();
                    }
                }),
            )
    }

    /// The lab of the lesson the box writes to, when the lesson has one.
    fn current_lab(&self) -> Option<&Lab> {
        self.lab
            .as_ref()?
            .lab
            .value
            .as_ref()
            .filter(|lab| lab.has_lab())
    }

    /// The drawer is open on the lesson the box writes to.
    fn drawer_open(&self, recipient: &Recipient) -> bool {
        self.current_lab().is_some() && self.drawer.is_some() && self.drawer == run_of(recipient)
    }

    fn lab_drawer(
        &mut self,
        width: f32,
        sheet: bool,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let state = self.lab.as_mut()?;
        state.prepare(Local::now());
        // Asked as the frame is drawn, so the scroll lands at the end of the output this
        // frame lays out.
        if std::mem::take(&mut self.scroll_output) {
            self.output_scroll.scroll_to_bottom();
        }
        let state = self.lab.as_ref()?;
        let lab = state.lab.value.as_ref();
        let checking = self.checking.as_ref().filter(|c| c.key == state.key);
        let elsewhere = self
            .checking
            .as_ref()
            .filter(|c| c.key != state.key)
            .map(|c| c.title.as_str());
        let folder = lab.map(|lab| lab.folder.clone());
        let frame = Frame {
            palette: Palette::get(cx),
            dark: Palette::is_dark(cx),
            measure: px(MEASURE),
            wide: px(WIDE),
            now: Local::now(),
            continues: false,
            files: None,
        };
        Some(lab::drawer(
            lab::Drawer {
                prepared: state
                    .prepared
                    .as_ref()
                    .map(|(prepared, _)| prepared.as_ref()),
                error: state.lab.error.as_deref(),
                readings: self
                    .readings
                    .get(&state.key)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
                checking: checking.is_some(),
                stopping: checking.is_some_and(|c| c.stop.asked()),
                elsewhere,
                check_said: self
                    .check_said
                    .as_ref()
                    .filter(|(key, _, _)| *key == state.key)
                    .map(|(_, said, _)| said.lines.as_slice())
                    .unwrap_or_default(),
                width,
                sheet,
                output_scroll: self.output_scroll.clone(),
                on_folder: Box::new(cx.listener(move |this, _, _, cx| {
                    if let Some(folder) = folder.clone() {
                        this.open_lab_folder(folder, cx);
                    }
                })),
                on_check: Box::new(cx.listener(|this, _, _, cx| this.run_check(cx))),
                on_stop: Box::new(cx.listener(|this, _, _, cx| this.stop_check(cx))),
                on_link: Rc::new(|url, _, cx| thread::open_web(url, cx)),
                on_close: Box::new(cx.listener(|this, _, _, cx| {
                    this.drawer = None;
                    cx.notify();
                })),
            },
            &frame,
        ))
    }

    fn switch_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_theme(self.theme.next(), window, cx);
    }

    /// Applies one theme and keeps it, written once.
    fn set_theme(&mut self, choice: Choice, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = choice;
        theme::choose(choice, window, cx);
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

    /// Turns notifications on or off, and keeps the choice.
    fn set_notifications(&mut self, on: bool, cx: &mut Context<Self>) {
        self.notifications = on;
        let ticket = settings::ticket("notifications");
        cx.background_executor()
            .spawn(async move {
                let word = settings::notifications_word(on);
                if let Err(error) = settings::write("notifications", word, ticket) {
                    eprintln!("the notifications setting will not be remembered: {error:#}");
                }
            })
            .detach();
        cx.notify();
    }

    /// The widths of the day column and the lab drawer, carried over to the next vault.
    pub fn widths(&self) -> Widths {
        Widths {
            day: self.day_width,
            lab: self.lab_width,
        }
    }

    /// Opens or folds a chapter, or shows the next earlier day.
    fn toggle(&mut self, key: &str, cx: &mut Context<Self>) {
        if key == thread::EARLIER {
            self.show_earlier(cx);
            return;
        }
        if !self.toggled.remove(key) {
            self.toggled.insert(key.to_string());
        }
        self.rebuild(cx);
    }

    fn show_earlier(&mut self, cx: &mut Context<Self>) {
        if self.days >= self.earlier {
            return;
        }
        self.days += 1;
        self.rebuild(cx);
        if self
            .past
            .value
            .as_ref()
            .is_some_and(|past| past.len() >= PAST_RUNS)
        {
            self.refresh(cx);
        }
    }

    /// Shows the next earlier day once the learner has scrolled up to its row.
    fn reach_back(&mut self, cx: &mut Context<Self>) {
        let state = self.scroller.read(cx);
        let top = state.logical_scroll_top().item_ix;
        if top == 0 && state.is_scrolled_up() && matches!(self.rows.first(), Some(Row::Earlier(_)))
        {
            self.show_earlier(cx);
        }
    }

    /// Shows the thread and lands it: at the end, its newest message above the box, or
    /// at a done examined step's results card when `results_of` names its chapter.
    fn land(&mut self, results_of: Option<&str>, cx: &mut Context<Self>) {
        let landing = model::landing(&self.rows, results_of);
        self.scroller.update(cx, |state, cx| match landing {
            Landing::End => state.scroll_to_end(cx),
            Landing::Row(index) => {
                state.scroll_to_item(index, cx);
            }
        });
        cx.notify();
    }

    /// Reads opsi's limits on attached files. An opsi that gives none cannot attach
    /// them, and no box offers to.
    fn read_limits(&self, cx: &mut Context<Self>) {
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let config = cx
                .background_executor()
                .spawn(async move { opsi.config() })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A read that failed keeps what was known; the next refresh asks again.
                if let Ok(config) = config {
                    this.limits = config.attachments;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Where the thread finds a message's files, and how it opens them.
    fn shelf(&self, cx: &mut Context<Self>) -> Option<Shelf> {
        self.opsi.vault()?;
        let viewer = cx.entity();
        Some(Shelf {
            files: self.attachment_files.clone(),
            images: self.images.clone(),
            on_view: Rc::new(move |path, _, cx| {
                viewer.update(cx, |this, cx| {
                    this.viewing = Some(path.to_path_buf());
                    cx.notify();
                })
            }),
            on_open: Rc::new(|path, _, cx| cx.open_with_system(path)),
        })
    }

    /// A box's files and what can be done with them; none from an opsi that cannot
    /// attach files.
    fn tray(&self, which: Which, id: &'static str, cx: &mut Context<Self>) -> Option<Tray> {
        self.limits?;
        let remove = cx.entity();
        let pick = cx.entity();
        let drop = cx.entity();
        Some(Tray {
            id,
            images: self.images.clone(),
            draft: self.drafts.get(&which).cloned().unwrap_or_default(),
            on_remove: Rc::new(move |index, _, cx| {
                remove.update(cx, |this, cx| this.remove_file(which, index, cx))
            }),
            on_pick: Rc::new(move |window, cx| {
                pick.update(cx, |this, cx| this.pick_files(which, window, cx))
            }),
            on_drop: Rc::new(move |paths, _, cx| {
                drop.update(cx, |this, cx| this.add_files(which, paths, cx))
            }),
        })
    }

    fn has_files(&self, which: Which) -> bool {
        self.drafts
            .get(&which)
            .is_some_and(|draft| !draft.is_empty())
    }

    fn add_files(&mut self, which: Which, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.attach(which, paths, Vec::new(), cx);
    }

    /// Looks at the files and writes the pasted pictures away from the window, then puts
    /// each in the box, or says why it cannot go.
    fn attach(
        &mut self,
        which: Which,
        paths: Vec<PathBuf>,
        pictures: Vec<Image>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            let found =
                cx.background_executor()
                    .spawn(async move {
                        let mut found: Vec<Result<Attached, String>> = pictures
                            .iter()
                            .map(|picture| {
                                keep_picture(picture).map_err(|error| {
                                    format!("the pasted picture could not be kept: {error:#}")
                                })
                            })
                            .collect();
                        found.extend(paths.into_iter().map(|path| {
                            match std::fs::metadata(&path) {
                                Ok(meta) if meta.is_file() => {
                                    Ok(Attached::new(path, meta.len(), false))
                                }
                                Ok(_) => Err(format!(
                                    "{} is a folder, not a file; attach the files in it",
                                    path.display()
                                )),
                                Err(error) => {
                                    Err(format!("{} cannot be read: {error}", path.display()))
                                }
                            }
                        }));
                        found
                    })
                    .await;
            let kept: Vec<Attached> = found.iter().flatten().cloned().collect();
            let added = this.update(cx, |this, cx| {
                let limits = this.limits;
                let unused = this.drafts.entry(which).or_default().add_all(found, limits);
                discard_later(unused, cx);
                if which == Which::Thread {
                    this.pin_box(cx);
                }
                cx.notify();
            });
            // The window went away meanwhile: nothing holds the app's own copies now.
            if added.is_err() {
                kept.iter().for_each(drafts::discard);
            }
        })
        .detach();
    }

    /// Empties boxes of their files, removing the app's own copies.
    fn clear_drafts(&mut self, boxes: &[Which], cx: &mut Context<Self>) {
        for which in boxes {
            let gone = self.drafts.entry(*which).or_default().clear();
            discard_later(gone, cx);
        }
    }

    fn remove_file(&mut self, which: Which, index: usize, cx: &mut Context<Self>) {
        if let Some(file) = self.drafts.entry(which).or_default().remove(index) {
            discard_later(vec![file], cx);
        }
        if which == Which::Thread {
            self.pin_box(cx);
            self.rebuild(cx);
        }
        cx.notify();
    }

    fn pick_files(&mut self, which: Which, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Attach".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update(cx, |this, cx| match picked {
                Ok(Ok(Some(paths))) => this.add_files(which, paths, cx),
                Ok(Err(error)) => {
                    this.drafts.entry(which).or_default().refused = Some(format!(
                        "the file picker could not open: {}; drop the files on the box or paste them instead",
                        format!("{error:#}").trim_end_matches('.')
                    ));
                    cx.notify();
                }
                _ => {}
            });
        })
        .detach();
    }

    /// The box that has the keyboard, if one that sends to a session does.
    /// The box that has the keyboard's focus and shows; none while a sheet, the picture
    /// viewer or the folded day column covers the boxes.
    fn focused_box(&self, window: &Window, cx: &App) -> Option<Which> {
        if self.overlaid(window, cx) {
            return None;
        }
        self.box_with_focus(window, cx)
    }

    /// Something covers the boxes of the view: Subjects, Settings, the picture viewer, or
    /// the day column open over the thread.
    fn overlaid(&self, window: &Window, cx: &App) -> bool {
        let narrow = window.viewport_size().width < px(NARROW);
        let folded = narrow || self.drawer_open(&self.recipient(cx));
        let settings = self.settings.is_some() && self.home == Some(true);
        let day = self.day_open && folded && self.home != Some(true) && self.room().is_none();
        self.subjects.is_some() || settings || self.viewing.is_some() || day
    }

    fn box_with_focus(&self, window: &Window, cx: &App) -> Option<Which> {
        if self.composer.read(cx).focus_handle(cx).is_focused(window) {
            Some(Which::Thread)
        } else if self.dean_draft.read(cx).focus_handle(cx).is_focused(window) {
            Some(Which::Dean)
        } else if self.answer.read(cx).focus_handle(cx).is_focused(window) {
            Some(Which::Answer)
        } else if self.ask.read(cx).focus_handle(cx).is_focused(window) {
            Some(Which::Ask)
        } else {
            None
        }
    }

    /// Ctrl+V with a picture or copied files on the clipboard attaches them to the
    /// focused box; with text, the box pastes the text as ever. True when it took them.
    fn paste_files(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.limits.is_none() {
            return false;
        }
        let Some(which) = self.focused_box(window, cx) else {
            return false;
        };
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let mut paths = Vec::new();
        let mut pictures = Vec::new();
        for entry in item.entries() {
            match entry {
                ClipboardEntry::Image(image) => pictures.push(image.clone()),
                ClipboardEntry::ExternalPaths(found) => paths.extend(found.paths().iter().cloned()),
                ClipboardEntry::String(text) => {
                    paths.extend(drafts::pasted_paths(text.text()).unwrap_or_default())
                }
            }
        }
        // A picture or files may come with words beside them, such as a file's name: the
        // files are what was copied. Words alone paste as words.
        if pictures.is_empty() && paths.is_empty() {
            return false;
        }
        self.attach(which, paths, pictures, cx);
        true
    }

    fn leave_home(&mut self) {
        self.home = Some(false);
        self.settings = None;
        self.subjects = None;
        self.day_open = false;
    }

    /// Opens an open session's conversation: the box writes to it and the thread lands at
    /// its newest message.
    fn open_conversation(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_home();
        let chosen = model::conversation_session(self.sessions(), key)
            .map(|session| (session.role, session.id.clone()));
        // The examiner's conversation is the exam: it opens in the room again.
        if chosen
            .as_ref()
            .is_some_and(|(role, _)| *role == Role::Examiner)
        {
            self.left_room = None;
        }
        if let Some((role, id)) = chosen {
            self.pick = Some(Pick {
                role,
                session: Some(id),
                after: self.messages().len(),
            });
            // What waits in the box goes to the session it was written for.
            if !self.thread_has_draft(cx) {
                self.pin = None;
            }
        }
        self.rebuild(cx);
        self.land(None, cx);
        self.focus_composer(window, cx);
    }

    /// Opens a done examined step's chapter at its results card, reaching back to its day.
    fn open_chapter(&mut self, key: &str, cx: &mut Context<Self>) {
        self.leave_home();
        self.rebuild(cx);
        let days = self.days;
        while self.days < self.earlier
            && !self
                .rows
                .iter()
                .any(|row| model::head_key(row) == Some(key))
        {
            self.days += 1;
            self.rebuild(cx);
        }
        let shut = self
            .rows
            .iter()
            .any(|row| matches!(row, Row::Chapter(h) | Row::Struck(h) if h.key == key && !h.open));
        if shut {
            self.toggle(key, cx);
        }
        self.land(Some(key), cx);
        let more_runs = self
            .past
            .value
            .as_ref()
            .is_some_and(|past| past.len() >= PAST_RUNS);
        if self.days > days && more_runs {
            self.refresh(cx);
        }
        cx.notify();
    }

    /// Opens the thread at its end with the latest closed chapters folded above the box's,
    /// reaching back to the day of the last of them, so the learner scrolls up into the
    /// past.
    fn open_earlier(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_home();
        self.rebuild(cx);
        let days = self.days;
        while self.days < self.earlier && !model::shows_past(&self.rows) {
            self.days += 1;
            self.rebuild(cx);
        }
        self.land(None, cx);
        self.focus_composer(window, cx);
        let more_runs = self
            .past
            .value
            .as_ref()
            .is_some_and(|past| past.len() >= PAST_RUNS);
        if self.days > days && more_runs {
            self.refresh(cx);
        }
    }

    /// Opens Subjects on the next step's subject, else the first.
    fn open_any_subject(&mut self, cx: &mut Context<Self>) {
        let next = self
            .today
            .value
            .as_ref()
            .and_then(|today| model::next_step(today, &self.views(), Local::now()))
            .and_then(|next| next.step.topics.first().cloned());
        let topic = next.or_else(|| self.map().first().map(|t| t.name.clone()));
        if let Some(topic) = topic {
            self.open_subjects(&topic, cx);
        }
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let opsi = self.opsi.clone();
        let settings = cx.new(|cx| Settings::new(opsi, window, cx));
        cx.subscribe(&settings, |_, _, event: &SettingsEvent, cx| match event {
            SettingsEvent::OpenAnother(dir, vault) => cx.emit(OpenVault(dir.clone(), *vault)),
        })
        .detach();
        self.settings = Some(settings);
        self.subjects = None;
        cx.notify();
    }

    /// The Settings page: the vault, its agents, and the theme.
    fn settings_view(&self, settings: &Entity<Settings>, cx: &mut Context<Self>) -> Div {
        let p = Palette::get(cx);
        let theme_entity = cx.entity();
        let themes = setup_view::theme_choices(
            self.theme,
            Rc::new(move |choice, window, cx| {
                theme_entity.update(cx, |this, cx| this.set_theme(choice, window, cx))
            }),
            p,
        );
        let notify_entity = cx.entity();
        let notifications = setup_view::notification_choice(
            self.notifications,
            Rc::new(move |on, _, cx| {
                notify_entity.update(cx, |this, cx| this.set_notifications(on, cx))
            }),
            p,
        );
        v_flex()
            .size_full()
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(SANS)
            .child(
                h_flex()
                    .h(px(46.))
                    .flex_none()
                    .px(px(16.))
                    .gap(px(10.))
                    .items_center()
                    .border_b_1()
                    .border_color(p.rule)
                    .child(
                        thread::quiet_button("settings-home", "Home", p).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.settings = None;
                                this.go_home(cx);
                            },
                        )),
                    )
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Settings"),
                    ),
            )
            .child(
                div()
                    .id("settings-page")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        v_flex()
                            .w_full()
                            .items_center()
                            .px(px(24.))
                            .pt(px(28.))
                            .pb(px(40.))
                            .child(
                                v_flex()
                                    .w_full()
                                    .max_w(px(620.))
                                    .child(settings.clone())
                                    .child(themes)
                                    .child(notifications),
                            ),
                    ),
            )
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        self.home = Some(true);
        self.settings = None;
        self.subjects = None;
        self.day_open = false;
        cx.notify();
    }

    /// Puts a subject off with `opsi topic hold`, or resumes it.
    fn hold(&mut self, topic: String, until: Option<Vec<String>>, cx: &mut Context<Self>) {
        if self.hold_busy.is_some() {
            return;
        }
        self.hold_busy = Some(topic.clone());
        self.hold_error = None;
        cx.notify();
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let asked = topic.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    match until {
                        Some(until) => opsi.hold(&asked, &until),
                        None => opsi.resume(&asked),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.hold_busy = None;
                match result {
                    Ok(()) => this.holding = None,
                    Err(error) => this.hold_error = Some((topic, format!("{error:#}"))),
                }
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn open_subjects(&mut self, topic: &str, cx: &mut Context<Self>) {
        let open = self.map().iter().find(|t| t.name == topic).and_then(|t| {
            model::parts(t, self.map(), Local::now())
                .into_iter()
                .flat_map(|part| part.lessons)
                .find(|lesson| lesson.now)
                .map(|lesson| lesson.key)
        });
        self.subjects = Some(SubjectsSheet {
            topic: topic.to_string(),
            open: open.clone(),
            log: Loaded::default(),
        });
        if let Some(key) = open {
            self.want_reading(key, cx);
        }
        self.day_open = false;
        self.load_subject_log(cx);
        cx.notify();
    }

    fn open_lesson(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(sheet) = &mut self.subjects {
            sheet.open = Some(key.to_string());
        }
        self.want_reading(key.to_string(), cx);
        cx.notify();
    }

    fn load_subject_log(&mut self, cx: &mut Context<Self>) {
        let Some(topic) = self.subjects.as_ref().map(|s| s.topic.clone()) else {
            return;
        };
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let asked = topic.clone();
            let log = cx
                .background_executor()
                .spawn(async move { opsi.log(Some(&asked), SUBJECT_RECORDS) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(sheet) = this.subjects.as_mut().filter(|s| s.topic == topic) {
                    sheet.log.set_read(began, log);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn day(&self) -> Option<model::Day> {
        let today = self.today.value.as_ref()?;
        Some(model::day(today, &self.views(), Local::now()))
    }

    /// What the day's buttons do, for the day column and the home page.
    fn day_actions(&self, cx: &mut Context<Self>) -> day::Actions {
        let minutes = cx.entity();
        let start = cx.entity();
        let chapter = cx.entity();
        let subject = cx.entity();
        let choices = cx.entity();
        let pick = cx.entity();
        let hold = cx.entity();
        day::Actions {
            on_minutes: Rc::new(move |value, _, cx| {
                minutes.update(cx, |this, cx| this.set_minutes(value, cx))
            }),
            on_start: Rc::new(move |args, _, cx| {
                let args = args.to_vec();
                start.update(cx, |this, cx| this.start(args, cx))
            }),
            starting: self.starting,
            on_chapter: Rc::new(move |key, _, cx| {
                chapter.update(cx, |this, cx| this.open_chapter(key, cx))
            }),
            on_subject: Rc::new(move |topic, _, cx| {
                subject.update(cx, |this, cx| this.open_subjects(topic, cx))
            }),
            open_subject: self.subjects.as_ref().map(|s| s.topic.clone()),
            terminals: self.terminals_view(cx),
            hold: day::Hold {
                open: self.holding.as_ref().map(|h| (h.topic.clone(), h.picking)),
                busy: self.hold_busy.clone(),
                error: self.hold_error.clone(),
                on_choices: Rc::new(move |topic, _, cx| {
                    choices.update(cx, |this, cx| {
                        let same = this.holding.as_ref().is_some_and(|h| h.topic == topic);
                        this.holding = (!same).then(|| Holding {
                            topic: topic.to_string(),
                            picking: false,
                        });
                        this.hold_error = None;
                        cx.notify();
                    })
                }),
                on_pick: Rc::new(move |_, cx| {
                    pick.update(cx, |this, cx| {
                        if let Some(holding) = &mut this.holding {
                            holding.picking = !holding.picking;
                        }
                        cx.notify();
                    })
                }),
                on_hold: Rc::new(move |topic, until, _, cx| {
                    let topic = topic.to_string();
                    hold.update(cx, |this, cx| this.hold(topic, until, cx))
                }),
            },
        }
    }

    fn day_column(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::get(cx);
        let day = self.day();
        let theme_entity = cx.entity();
        let actions = self.day_actions(cx);
        day::column(
            day.as_ref(),
            self.today.error.as_deref(),
            Local::now(),
            self.day_width,
            p,
            actions,
            Box::new(move |_, window, cx| {
                theme_entity.update(cx, |this, cx| this.switch_theme(window, cx))
            }),
            self.theme.label(),
        )
    }

    /// `today`: the day column is folded, so its button stands in the bar.
    fn top_bar(
        &self,
        recipient: &Recipient,
        narrow: bool,
        today: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::get(cx);
        let plan = self.today.value.as_ref();
        let top = self.scroller.read(cx).logical_scroll_top().item_ix;
        let (place, detail) = match model::heading(&self.rows, top) {
            Some(head) => (head.what.clone(), (!narrow).then(|| head.who())),
            None => (format!("The {}", recipient.role().name()), None),
        };
        let button = |id: &'static str, label: String, on: bool| {
            thread::quiet_button(id, &label, p).when(on, |el| el.bg(p.selected))
        };
        let quiet = |id: &'static str, label: String| {
            div()
                .id(id)
                .flex_none()
                .px(px(6.))
                .py(px(8.))
                .rounded(px(6.))
                .text_size(px(13.))
                .line_height(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover).text_color(p.ink))
                .active(|el| el.bg(p.selected))
                .child(label)
        };
        let reading = lesson_key(recipient.session()).and_then(|key| {
            self.readings
                .get(&key)
                .and_then(|sources| {
                    sources
                        .iter()
                        .find(|s| s.url.as_deref().is_some_and(model::web_link))
                })
                .cloned()
        });
        let minutes = plan.map(|t| t.budget_minutes).unwrap_or(0);
        let lab = self.current_lab().is_some();
        let drawer_open = self.drawer_open(recipient);
        let run = run_of(recipient);
        let left_room = self.left_room.is_some() && model::room(self.views()).is_some();
        h_flex()
            .h(px(46.))
            .flex_none()
            .px(px(16.))
            .gap(px(10.))
            .items_center()
            .border_b_1()
            .border_color(p.rule)
            .bg(p.paper)
            .text_size(px(13.5))
            .child(
                button("home", "Home".into(), false)
                    .on_click(cx.listener(|this, _, _, cx| this.go_home(cx))),
            )
            .child(
                button("subjects", "Subjects".into(), self.subjects.is_some()).on_click(
                    cx.listener(|this, _, _, cx| {
                        if this.subjects.is_some() {
                            this.subjects = None;
                            cx.notify();
                        } else {
                            this.open_any_subject(cx);
                        }
                    }),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(place),
                    )
                    .when_some(detail, |el, detail| {
                        el.child(
                            div()
                                .flex_none()
                                .text_size(px(13.))
                                .text_color(p.muted)
                                .child(detail),
                        )
                    }),
            )
            .when(lab, |el| {
                el.child(
                    button("lab", "Lab and reading".into(), drawer_open).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.drawer = if drawer_open { None } else { run.clone() };
                            cx.notify();
                        },
                    )),
                )
            })
            .when_some(reading.filter(|_| !lab), |el, source| {
                let url = source.url.clone().unwrap_or_default();
                let tip = url.clone();
                el.child(
                    quiet("reading", format!("{} ↗", source.text))
                        .max_w(px(if narrow { 150. } else { 260. }))
                        .truncate()
                        .tooltip(move |window, cx| thread::web_tooltip(&tip, window, cx))
                        .on_click(move |_, _, cx| thread::open_web(&url, cx)),
                )
            })
            .when(left_room, |el| {
                el.child(
                    button("back-to-exam", "Back to the exam".into(), false).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.left_room = None;
                            this.notice = None;
                            cx.notify();
                        },
                    )),
                )
            })
            .when(today, |el| {
                el.child(
                    button(
                        "today",
                        format!("Today · {}", day::minutes_label(minutes)),
                        self.day_open,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.day_open = !this.day_open;
                        cx.notify();
                    })),
                )
            })
            .when(
                recipient.role() != Role::Dean || matches!(recipient, Recipient::Closed(_)),
                |el| {
                    el.child(
                        button("ask-dean", "Ask the dean".into(), false).on_click(
                            cx.listener(|this, _, window, cx| this.ask_the_dean(window, cx)),
                        ),
                    )
                },
            )
    }

    /// The notice in words. In the thread, a refusal the thread already shows under the
    /// message leaves its reason out; elsewhere the notice is all the learner sees.
    fn notice_text(&self, boxes: &[Which], in_thread: bool) -> Option<String> {
        if !boxes.contains(&self.notice_box) {
            return None;
        }
        self.notice.as_ref().map(|notice| {
            let shown = match notice {
                Notice::Refused { reason, .. } => in_thread && self.thread_shows(reason),
                Notice::Unconfirmed(_) | Notice::Occupied(_) => false,
            };
            notice_words(notice, shown)
        })
    }

    fn composer_view(
        &mut self,
        recipient: &Recipient,
        measure: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::get(cx);
        let examining = model::room(self.views()).map(|room| room.examiner.id);
        let question =
            model::answers(recipient, examining.as_deref(), self.appealing.is_some()).is_some();
        let working = recipient.session().is_some_and(Session::working);
        let closed = matches!(recipient, Recipient::Closed(_));
        let empty = (self.composer.read(cx).value().trim().is_empty()
            && !self.has_files(Which::Thread))
            || closed;
        let wanted = placeholder(recipient, working, question);
        if self.placeholder != wanted {
            self.placeholder = wanted;
            self.composer
                .update(cx, |state, cx| state.set_placeholder(wanted, window, cx));
        }
        let scrolled_up = self.scroller.read(cx).is_scrolled_up();
        let fresh = self.reading_back(cx);
        let subject = model::twin_subject(recipient, self.sessions(), self.today.value.as_ref());
        let (who, state) = model::to_line(recipient, question, fresh, subject.as_deref());
        let blocked = recipient.session().is_some_and(Session::blocked);
        let to = h_flex()
            .mb(px(8.))
            .gap(px(8.))
            .items_center()
            .text_size(px(13.))
            .line_height(px(13.))
            .text_color(p.muted)
            .when(question || blocked, |el| {
                el.child(div().size(px(7.)).rounded_full().bg(p.accent))
            })
            .child("To")
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child(who),
            )
            .when_some(state, |el, state| {
                el.child(
                    div()
                        .when(blocked, |el| el.text_color(p.accent))
                        .child(format!("· {state}")),
                )
            })
            .when(scrolled_up, |el| {
                el.child(div().flex_1()).child(
                    div()
                        .id("jump-to-latest")
                        .cursor_pointer()
                        .hover(|el| el.text_color(p.ink))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.scroller
                                .update(cx, |state, cx| state.scroll_to_end(cx))
                        }))
                        .child("Jump to latest ↓"),
                )
            });
        let sending = self.sending_box == Some(Which::Thread);
        let tray = self.tray(Which::Thread, "thread-files", cx);
        let send = h_flex()
            .id("send")
            .flex_none()
            .h(px(files::CONTROL))
            .px(px(12.))
            .pt(px(files::LABEL_DROP))
            .rounded(px(7.))
            .text_size(px(13.))
            .line_height(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .map(|el| {
                if empty || sending {
                    el.text_color(p.muted)
                } else {
                    el.bg(p.ink)
                        .text_color(p.paper)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
                }
            })
            .child(if sending { "Sending…" } else { "Send" });
        let focused = self.composer_focused;
        let field = h_flex()
            .items_end()
            .gap(px(10.))
            .min_h(px(52.))
            .pl(px(if tray.is_some() { 12. } else { 16. }))
            .pr(px(12.))
            .py(px(10.))
            .rounded(px(12.))
            .border_1()
            .border_color(if focused || question {
                p.accent
            } else {
                p.rule2
            })
            .bg(p.raised)
            .when(focused, |el| {
                el.shadow(vec![BoxShadow {
                    color: p.accent_soft,
                    offset: point(px(0.), px(0.)),
                    blur_radius: px(0.),
                    spread_radius: px(3.),
                    inset: false,
                }])
            })
            .children(tray.as_ref().map(|tray| {
                files::beside_line(files::attach_button(tray, files::Look::reply(p)), 1.)
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pb(px(1.))
                    .text_size(px(15.5))
                    .text_color(p.ink)
                    .child(Textarea::new(&self.composer).appearance(false)),
            )
            .child(files::beside_line(send, 1.));
        let chips = tray.as_ref().and_then(|tray| files::chips(tray, p));
        let field = match &tray {
            Some(tray) => files::takes_drops(field, tray, p),
            None => field,
        };
        let notice = self.notice_text(&[Which::Thread], true);
        h_flex()
            .flex_none()
            .w_full()
            .justify_center()
            .px(px(24.))
            .pb(px(16.))
            .pt(px(8.))
            .child(
                v_flex()
                    .w(measure)
                    .font_family(SANS)
                    .child(to)
                    .children(chips)
                    .child(field)
                    .when(focused, |el| el.child(enter_hint(ENTER_SENDS, p)))
                    .when_some(notice, |el, notice| {
                        el.child(
                            div()
                                .mt(px(8.))
                                .text_size(px(12.5))
                                .line_height(relative(1.4))
                                .text_color(p.ink2)
                                .child(notice),
                        )
                    }),
            )
    }

    /// The last thing the learner sent is in the thread with this reason under it.
    fn thread_shows(&self, reason: &str) -> bool {
        self.rows.iter().rev().find_map(|row| match row {
            Row::Message(m) if m.kind.by_learner() => Some(m.reason.as_deref() == Some(reason)),
            _ => None,
        }) == Some(true)
    }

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

    /// The thread's rows, with the cards' buttons and the chapters' toggles.
    fn list(&self, measure: Pixels, wide: Pixels, cx: &mut Context<Self>) -> MessageScroller {
        let rows = self.rows.clone();
        let entity = cx.entity();
        let now = Local::now();
        let starting = self.starting;
        let start_error: Option<Rc<str>> = self.start_error.as_deref().map(Rc::from);
        let appeal_entity = cx.entity();
        let on_appeal: OnAppeal = Rc::new(move |draft, window, cx| {
            appeal_entity.update(cx, |this, cx| this.appeal(draft, window, cx))
        });
        let toggle_entity = cx.entity();
        let on_toggle: subjects::OnKey =
            Rc::new(move |key, _, cx| toggle_entity.update(cx, |this, cx| this.toggle(key, cx)));
        let shelf = self.shelf(cx);
        let terminals = self.terminals_view(cx);
        MessageScroller::new("thread", self.scroller.clone(), move |index, _, cx| {
            let Some(row) = rows.get(index) else {
                return div().into_any_element();
            };
            let continues = match (index.checked_sub(1).and_then(|i| rows.get(i)), row) {
                (Some(Row::Message(before)), Row::Message(message)) => {
                    before.session == message.session
                        && matches!(before.kind, Kind::Say | Kind::Ask)
                        && (message.ts - before.ts).num_minutes() < 10
                }
                _ => false,
            };
            let frame = Frame {
                palette: Palette::get(cx),
                dark: Palette::is_dark(cx),
                measure,
                wide,
                now,
                continues,
                files: shelf.clone(),
            };
            let next = match row {
                Row::Next(next) => Some(Some(next)),
                Row::Results(card) => Some(card.next.as_ref()),
                _ => None,
            };
            let card = next.map(|next| {
                let entity = entity.clone();
                let args = next.and_then(|n| n.step.start.clone());
                Card {
                    starting,
                    error: start_error.as_deref(),
                    on_start: Box::new(move |_, _, cx| {
                        if let Some(args) = args.clone() {
                            entity.update(cx, |this, cx| this.start(args, cx));
                        }
                    }),
                    on_appeal: on_appeal.clone(),
                }
            });
            if let Row::Blocked {
                blocked,
                full: true,
            } = row
            {
                return thread::blocked_row(blocked, &terminals, &frame);
            }
            thread::row(row, &frame, card, &on_toggle)
        })
        .jump_button(false)
        .with_list_style(StyleRefinement::default().pt(px(4.)).pb(px(22.)))
        .with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))
        .size_full()
    }

    fn room_view(&self, room: &Room, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let width = window.viewport_size().width;
        let frame = Frame {
            palette: Palette::get(cx),
            dark: Palette::is_dark(cx),
            measure: px(MEASURE),
            wide: px(WIDE),
            now: Local::now(),
            continues: false,
            files: self.shelf(cx),
        };
        room::draw(
            room::Parts {
                room,
                answer: &self.answer,
                ask: &self.ask,
                answer_empty: self.answer.read(cx).value().trim().is_empty()
                    && !self.has_files(Which::Answer),
                ask_empty: self.ask.read(cx).value().trim().is_empty()
                    && !self.has_files(Which::Ask),
                answer_tray: self.tray(Which::Answer, "answer-files", cx),
                ask_tray: self.tray(Which::Ask, "ask-files", cx),
                answer_hint: self.answer_focused.then_some(CTRL_ENTER_SENDS),
                ask_hint: self.ask_focused.then_some(ENTER_SENDS),
                sending: matches!(self.sending_box, Some(Which::Answer | Which::Ask)),
                notice: self.notice_text(&[Which::Answer, Which::Ask], false),
                on_stop: Box::new(cx.listener(|this, _, _, cx| {
                    this.left_room = model::room(this.views()).map(|r| r.examiner.run);
                    this.notice = None;
                    cx.notify();
                })),
                on_answer: Box::new(
                    cx.listener(|this, _, window, cx| this.answer_question(window, cx)),
                ),
                on_ask: Box::new(cx.listener(|this, _, window, cx| this.ask_examiner(window, cx))),
                terminals: self.terminals_view(cx),
            },
            &frame,
            width,
        )
    }

    fn home_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = Palette::get(cx);
        let width = window.viewport_size().width;
        let now = Local::now();
        let day = self.day();
        let views = self.views();
        let left_off = self
            .today
            .value
            .as_ref()
            .and_then(|today| model::left_off(today, &views, now));
        let conversations = model::conversations(views, now);
        let open = self.recipient(cx).session().map(|s| s.role);
        let stepped_out = self.left_room.is_some() && model::room(self.views()).is_some();
        let dean_open = self.sessions().iter().any(|s| s.role == Role::Dean);
        let frame = Frame {
            palette: p,
            dark: Palette::is_dark(cx),
            measure: px(MEASURE),
            wide: px(WIDE),
            now,
            continues: false,
            files: None,
        };
        let conversation = cx.entity();
        let theme_entity = cx.entity();
        let note_entity = cx.entity();
        let actions = self.day_actions(cx);
        let page = home::draw(
            home::Home {
                day: day.as_ref(),
                error: self.today.error.as_deref(),
                now,
                actions,
                left_off,
                notes_open: &self.notes_open,
                on_note: Rc::new(move |topic, _, cx| {
                    note_entity.update(cx, |this, cx| {
                        if !this.notes_open.remove(topic) {
                            this.notes_open.insert(topic.to_string());
                        }
                        cx.notify();
                    })
                }),
                conversations,
                on_conversation: Rc::new(move |key, window, cx| {
                    conversation.update(cx, |this, cx| this.open_conversation(key, window, cx))
                }),
                on_earlier: Box::new(
                    cx.listener(|this, _, window, cx| this.open_earlier(window, cx)),
                ),
                on_subjects: Box::new(cx.listener(|this, _, _, cx| this.open_any_subject(cx))),
                banner: self.banner(),
                on_settings: Box::new(
                    cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                ),
                back: Some(match (open, stepped_out) {
                    (_, true) => "Back to the exam".to_string(),
                    (Some(role), false) => format!("Back to the {}", role.name()),
                    (None, false) => "Conversation".to_string(),
                }),
                on_back: Box::new(cx.listener(|this, _, window, cx| {
                    this.left_room = None;
                    this.leave_home();
                    this.rebuild(cx);
                    this.land(None, cx);
                    this.focus_composer(window, cx);
                })),
                on_theme: Box::new(move |_, window, cx| {
                    theme_entity.update(cx, |this, cx| this.switch_theme(window, cx))
                }),
                theme_label: self.theme.label(),
                dean: home::Dean {
                    field: &self.dean_draft,
                    empty: self.dean_draft.read(cx).value().trim().is_empty()
                        && !self.has_files(Which::Dean),
                    tray: self.tray(Which::Dean, "dean-files", cx),
                    focused: self.dean_focused,
                    sending: self.sending_box == Some(Which::Dean),
                    notice: self.notice_text(&[Which::Dean], false),
                    starts: !dean_open,
                    hint: ENTER_SENDS,
                    on_send: Box::new(
                        cx.listener(|this, _, window, cx| this.send_home(window, cx)),
                    ),
                },
            },
            width,
            &frame,
        );
        div()
            .relative()
            .size_full()
            .child(page)
            .children(self.sheet_overlay(cx))
    }

    fn sheet_overlay(&self, cx: &mut Context<Self>) -> Option<Div> {
        let p = Palette::get(cx);
        let sheet = self.subjects_sheet(cx)?;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("subjects-scrim")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(p.scrim)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.subjects = None;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .top(px(14.))
                        .left(px(14.))
                        .right(px(14.))
                        .bottom_0()
                        .occlude()
                        .child(sheet),
                ),
        )
    }

    fn subjects_sheet(&self, cx: &mut Context<Self>) -> Option<Div> {
        let sheet = self.subjects.as_ref()?;
        let p = Palette::get(cx);
        let topics = self.map();
        let topic = topics.iter().find(|t| t.name == sheet.topic)?;
        let now = Local::now();
        let log = sheet.log.value.as_deref().unwrap_or_default();
        let detail = sheet
            .open
            .as_deref()
            .and_then(|key| model::detail(topic, topics, key, log, now));
        let reading = sheet
            .open
            .as_ref()
            .and_then(|key| self.readings.get(key))
            .map(Vec::as_slice)
            .unwrap_or_default();
        let topic_entity = cx.entity();
        let lesson_entity = cx.entity();
        let frame = Frame {
            palette: p,
            dark: Palette::is_dark(cx),
            measure: px(MEASURE),
            wide: px(WIDE),
            now,
            continues: false,
            files: None,
        };
        let name = sheet.topic.clone();
        Some(subjects::draw(
            subjects::Sheet {
                topics,
                topic: &sheet.topic,
                parts: model::parts(topic, topics, now),
                no_lessons: model::no_lessons(topic, self.today.value.as_ref(), now),
                on_ask_dean: Box::new(cx.listener(|this, _, window, cx| {
                    this.subjects = None;
                    if this.home == Some(true) {
                        this.dean_draft
                            .update(cx, |state, cx| state.focus(window, cx));
                        cx.notify();
                    } else {
                        this.ask_the_dean(window, cx);
                    }
                })),
                on_resume: Box::new(
                    cx.listener(move |this, _, _, cx| this.hold(name.clone(), None, cx)),
                ),
                resuming: self.hold_busy.as_deref() == Some(sheet.topic.as_str()),
                resume_error: self
                    .hold_error
                    .as_ref()
                    .filter(|(topic, _)| *topic == sheet.topic)
                    .map(|(_, error)| error.clone()),
                open: sheet.open.as_deref(),
                detail,
                reading,
                no_records: match (&sheet.log.value, &sheet.log.error) {
                    (_, Some(error)) => format!("The records could not be read: {error}"),
                    (None, None) => "Reading the records…".to_string(),
                    (Some(_), None) => "Nothing recorded yet.".to_string(),
                },
                on_topic: Rc::new(move |name, _, cx| {
                    topic_entity.update(cx, |this, cx| this.open_subjects(name, cx))
                }),
                on_lesson: Rc::new(move |key, _, cx| {
                    lesson_entity.update(cx, |this, cx| this.open_lesson(key, cx))
                }),
                on_link: Rc::new(|url, _, cx| thread::open_web(url, cx)),
                on_close: Box::new(cx.listener(|this, _, _, cx| {
                    this.subjects = None;
                    cx.notify();
                })),
            },
            &frame,
        ))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        // Each picture read stays decoded until let go of: past a few dozen, start again.
        self.images.update(cx, |images, cx| {
            if images.len() > KEPT_PICTURES {
                images.clear(window, cx);
            }
        });
        let switch = cx.listener(|this, _: &SwitchTheme, window, cx| this.switch_theme(window, cx));
        let viewer = self.viewing.as_ref().map(|path| {
            let entity = cx.entity();
            files::viewer(
                path,
                &self.images,
                Rc::new(move |_, cx| {
                    entity.update(cx, |this, cx| {
                        this.viewing = None;
                        cx.notify();
                    })
                }),
                p,
            )
        });
        if let Some(room) = self.room() {
            // The exam ends on the thread, at its results, whatever page it began over.
            self.home = Some(false);
            self.settings = None;
            let open = room
                .question
                .as_ref()
                .filter(|q| q.is_open_question())
                .map(|q| q.id.clone());
            if open.is_some() && open != self.focused_question {
                if self.focused_question.is_some() {
                    for field in [&self.answer, &self.ask] {
                        field.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    // A file attached for one question is not sent with the next.
                    self.clear_drafts(&[Which::Answer, Which::Ask], cx);
                }
                self.focused_question = open;
                self.answer.update(cx, |state, cx| state.focus(window, cx));
            } else if matches!(
                self.box_with_focus(window, cx),
                Some(Which::Thread | Which::Dean)
            ) || window.focused(cx).is_none()
                || (open.is_some() && self.focus.is_focused(window))
            {
                // Focus left in a box of the thread or the home page would take keys
                // meant for the room.
                match open {
                    Some(_) => self.answer.update(cx, |state, cx| state.focus(window, cx)),
                    None => self.focus.focus(window, cx),
                }
            }
            return div()
                .id("workspace")
                .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                    if this.paste_files(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .track_focus(&self.focus)
                .size_full()
                .font_family(SANS)
                .on_action(switch)
                .child(self.room_view(&room, window, cx))
                .children(viewer)
                .into_any_element();
        }
        if let Some(settings) = self.settings.clone().filter(|_| self.home == Some(true)) {
            return div()
                .id("workspace")
                .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                    if this.paste_files(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .size_full()
                .font_family(SANS)
                .on_action(switch)
                .child(self.settings_view(&settings, cx))
                .into_any_element();
        }
        if self.home == Some(true) {
            let elsewhere = matches!(
                self.box_with_focus(window, cx),
                Some(Which::Thread | Which::Answer | Which::Ask)
            );
            if elsewhere || window.focused(cx).is_none() || self.focus.is_focused(window) {
                self.dean_draft
                    .update(cx, |state, cx| state.focus(window, cx));
            }
            return div()
                .id("workspace")
                .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                    if this.paste_files(window, cx) {
                        cx.stop_propagation();
                    }
                }))
                .size_full()
                .font_family(SANS)
                .on_action(switch)
                .child(self.home_view(window, cx))
                .into_any_element();
        }
        // The room's own focus, a click there, or a box of another view would take keys
        // meant for the thread.
        if matches!(
            self.box_with_focus(window, cx),
            Some(Which::Dean | Which::Answer | Which::Ask)
        ) || self.focus.is_focused(window)
        {
            self.focus_composer(window, cx);
        }
        let width = window.viewport_size().width;
        let narrow = width < px(NARROW);
        let recipient = self.recipient(cx);
        let layout = model::layout(narrow, self.drawer_open(&recipient));
        let window_width = f32::from(width);
        // Beside the thread the drawer leaves the thread room for its column; over it, a
        // strip of the thread shows.
        let lab_width = match layout.drawer {
            Placement::Sheet => self.lab_width.min(window_width - 48.),
            _ => self.lab_width.min(window_width - LEAST_THREAD).max(0.),
        };
        let mut pane = width;
        if layout.day_column {
            pane -= px(self.day_width);
        }
        if layout.drawer == Placement::Beside {
            pane -= px(lab_width);
        }
        let measure = px(MEASURE).min(pane - px(48.));
        let wide = px(WIDE).min(pane - px(48.)).max(measure);

        let list = self.list(measure, wide, cx);

        let banner = self.banner().map(|text| {
            h_flex().w_full().justify_center().pt(px(14.)).child(
                div()
                    .w(measure)
                    .px(px(14.))
                    .py(px(10.))
                    .rounded(px(9.))
                    .border_1()
                    .border_color(p.rule2)
                    .text_size(px(13.))
                    .text_color(p.ink2)
                    .child(text),
            )
        });

        let foot = self.composer_view(&recipient, measure, window, cx);

        let sheet = self.sheet_overlay(cx);

        let pane_view = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.paper)
            .child(self.top_bar(&recipient, narrow, !layout.day_column, cx))
            .children(banner)
            .child(div().flex_1().min_h_0().child(list))
            .child(foot)
            .children(sheet);

        let overlay = (!layout.day_column && self.day_open).then(|| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .child(
                    div()
                        .id("scrim")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .bg(p.scrim)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.day_open = false;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .h_full()
                        .occlude()
                        .child(self.day_column(cx)),
                )
        });

        let edge = layout.day_column.then(|| self.day_edge(cx));
        let beside = match layout.drawer {
            Placement::Beside => self.lab_drawer(lab_width, false, cx),
            _ => None,
        };
        let lab_edge = beside
            .is_some()
            .then(|| self.lab_edge(window_width - lab_width, cx));
        let lab_sheet = match layout.drawer {
            Placement::Sheet => self.lab_drawer(lab_width, true, cx).map(|drawer| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .child(
                        div()
                            .id("lab-scrim")
                            .absolute()
                            .top_0()
                            .left_0()
                            .size_full()
                            .bg(p.scrim)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.drawer = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .right_0()
                            .h_full()
                            .occlude()
                            .child(drawer),
                    )
            }),
            _ => None,
        };
        h_flex()
            .id("workspace")
            .capture_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.paste_files(window, cx) {
                    cx.stop_propagation();
                }
            }))
            .relative()
            .size_full()
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(SANS)
            .on_action(switch)
            .when(self.resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            this.drag_day_edge(event.position.x, cx);
                        } else {
                            this.keep_day_width(false, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.keep_day_width(false, cx)),
                    )
            })
            .when(self.lab_resizing, |el| {
                el.cursor_col_resize()
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            let right = window.viewport_size().width - event.position.x;
                            this.drag_lab_edge(f32::from(right), cx);
                        } else {
                            this.keep_lab_width(false, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| this.keep_lab_width(false, cx)),
                    )
            })
            .when(layout.day_column, |el| el.child(self.day_column(cx)))
            .child(pane_view)
            .children(beside)
            .children(overlay)
            .children(lab_sheet)
            .children(edge)
            .children(lab_edge)
            .children(viewer)
            .into_any_element()
    }
}

/// Keeps a pasted picture for opsi to copy when it is sent: see `drafts::keep_picture`.
fn keep_picture(picture: &Image) -> anyhow::Result<Attached> {
    let extension = match picture.format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Svg => "svg",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
    };
    drafts::keep_picture(&picture.bytes, extension, picture.id, &std::env::temp_dir())
}

/// Removes the app's own copies of pasted pictures, away from the window.
fn discard_later(files: Vec<Attached>, cx: &App) {
    if files.iter().all(|file| !file.temporary) {
        return;
    }
    cx.background_executor()
        .spawn(async move { files.iter().for_each(drafts::discard) })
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

const ENTER_SENDS: &str = "Enter sends. Shift+Enter starts a new line.";
const CTRL_ENTER_SENDS: &str = "Enter starts a new line. Ctrl+Enter sends your answer.";

/// The keys a text field takes, shown under it while it has focus.
fn enter_hint(text: &'static str, p: Palette) -> Div {
    div()
        .mt(px(6.))
        .px(px(4.))
        .text_size(px(11.5))
        .text_color(p.muted)
        .child(text)
}

/// The run the box writes to, by session id and start: a host gives ids again.
fn run_of(recipient: &Recipient) -> Option<(String, Time)> {
    recipient.session().map(|s| (s.id.clone(), s.run))
}

/// The `topic/node` of a tutor's lesson.
fn lesson_key(session: Option<&Session>) -> Option<String> {
    match session? {
        Session {
            role: Role::Tutor,
            topic: Some(topic),
            node: Some(node),
            ..
        } => Some(format!("{topic}/{node}")),
        _ => None,
    }
}

/// What a notice says. `shown`: the thread already shows a refusal's reason.
fn notice_words(notice: &Notice, shown: bool) -> String {
    match notice {
        Notice::Refused { role, .. } if shown => format!(
            "Not delivered to the {}. Your message is still in the box.",
            role.name()
        ),
        Notice::Refused { role, reason } => format!(
            "Not delivered to the {}: {reason}. Your message is still in the box.",
            role.name()
        ),
        Notice::Unconfirmed(role) => format!(
            "Could not confirm that the {} got this. Check before you send it again.",
            role.name()
        ),
        Notice::Occupied(role) => format!(
            "Your message to the {} is still in the box. Send it or clear it, then appeal.",
            role.name()
        ),
    }
}

fn placeholder(recipient: &Recipient, working: bool, question: bool) -> &'static str {
    match (recipient.role(), working, question) {
        (_, _, true) => "Write your answer",
        (Role::Tutor, true, _) => "Write a message. The tutor gets it when it stops working.",
        (Role::Examiner, true, _) => "Write a message. The examiner gets it when it stops working.",
        (Role::Dean, true, _) => "Write a message. The dean gets it when it stops working.",
        (Role::Dean, false, _) => {
            "Write to the dean: change the plan, add a subject, or ask anything"
        }
        (Role::Tutor, false, _) => "Write to the tutor",
        (Role::Examiner, false, _) => "Write to the examiner",
        (Role::Other, _, _) => "Write a message",
    }
}

/// Answers `question`, or tells the recipient's session, starting a dean first when the
/// box writes to one that is not open.
fn hand_over(
    opsi: &Opsi,
    recipient: &Recipient,
    question: Option<String>,
    text: &str,
    files: &[PathBuf],
    mark: Option<&str>,
) -> Option<Delivery> {
    // The log records seconds; a second early leaves no doubt the send's line counts.
    let since = (Local::now() - chrono::Duration::seconds(1)).fixed_offset();
    let run = recipient.session().map(|session| session.run);
    let session = match recipient {
        Recipient::Session(session) => session.id.clone(),
        Recipient::Closed(role) => {
            return Some(Delivery {
                delivered: false,
                reason: Some(format!("the {} has closed", role.name())),
            });
        }
        Recipient::NewDean => match opsi.start(&["dean".to_string()]) {
            Ok(started) => match started.id {
                Some(id) => id,
                None => {
                    return Some(Delivery {
                        delivered: false,
                        reason: Some(
                            started
                                .reason
                                .unwrap_or_else(|| "the dean could not be started".into()),
                        ),
                    });
                }
            },
            Err(error) => {
                return Some(Delivery {
                    delivered: false,
                    reason: Some(format!("the dean could not be started: {error:#}")),
                });
            }
        },
    };
    let kind = if question.is_some() {
        Kind::Reply
    } else {
        Kind::Tell
    };
    match opsi.send(question.as_deref(), &session, text, files) {
        Ok(Some(delivery)) => Some(delivery),
        Ok(None) => {
            let messages = opsi.messages().ok()?;
            model::logged(
                &messages,
                &model::Sent {
                    after: mark,
                    since,
                    session: &session,
                    run,
                    question: question.as_deref(),
                    kind,
                    text,
                },
            )
        }
        Err(error) => Some(Delivery {
            delivered: false,
            reason: Some(format!("{error:#}")),
        }),
    }
}

/// Each message's files, by message id, where they are found: see `confine::attachment`.
type Found = HashMap<String, Vec<Option<PathBuf>>>;

/// Where the files of `messages` are, each only when it is a plain file in its message's
/// folder of the vault. Reads the disk, so it runs away from the window.
fn found_files(vault: Option<&Path>, messages: &anyhow::Result<Vec<Message>>) -> Found {
    let (Some(vault), Ok(messages)) = (vault, messages) else {
        return HashMap::new();
    };
    messages
        .iter()
        .filter(|message| !message.attachments.is_empty())
        .map(|message| {
            let paths = message.attachments.iter().map(|file| {
                let path = file.path.as_deref()?;
                confine::attachment(vault, &message.id, path)
            });
            (message.id.clone(), paths.collect())
        })
        .collect()
}

fn joined<T>(handle: std::thread::ScopedJoinHandle<'_, anyhow::Result<T>>) -> anyhow::Result<T> {
    handle
        .join()
        .unwrap_or_else(|_| Err(anyhow::anyhow!("reading opsi stopped unexpectedly")))
}

fn watch(
    vault: &Path,
) -> notify::Result<(RecommendedWatcher, Receiver<notify::Result<notify::Event>>)> {
    let (sender, receiver) = channel();
    let mut watcher = notify::recommended_watcher(move |event| {
        let _ = sender.send(event);
    })?;
    // Each folder alone, not recursively: a subject's labs hold build trees that would
    // take thousands of watches and change on every check.
    watcher.watch(vault, RecursiveMode::NonRecursive)?;
    for entry in std::fs::read_dir(vault)?.flatten() {
        let hidden = entry.file_name().to_string_lossy().starts_with('.');
        if entry.path().is_dir() && (!hidden || entry.file_name() == ".opsimath") {
            watcher.watch(&entry.path(), RecursiveMode::NonRecursive)?;
        }
    }
    Ok((watcher, receiver))
}

/// The folders made at the top of the vault that need watching: a subject's, and the
/// record folder opsi makes when a new vault's first session starts.
fn new_folders(vault: &Path, events: &[notify::Event]) -> Vec<PathBuf> {
    events
        .iter()
        .filter(|event| matches!(event.kind, EventKind::Create(CreateKind::Folder)))
        .flat_map(|event| event.paths.iter())
        .filter(|path| path.parent() == Some(vault))
        .filter(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy())
                .is_some_and(|name| !name.starts_with('.') || name == ".opsimath")
        })
        .cloned()
        .collect()
}

/// A write that changes what the window shows. opsi writes its own bookkeeping under
/// .opsimath on every read; only the message log, the sessions, the runs and the day
/// there say something changed. In a subject's folder, its graph, log and notes do.
fn relevant(vault: &Path, event: &notify::Event) -> bool {
    let writes = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    );
    let folder = matches!(
        event.kind,
        EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder)
    );
    writes
        && event.paths.iter().any(|path| {
            let Ok(inside) = path.strip_prefix(vault) else {
                return false;
            };
            let parts: Vec<String> = inside
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect();
            match parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                [".opsimath", file] => {
                    ["messages.jsonl", "sessions.json", "runs.json", "day.json"].contains(&file)
                }
                ["opsimath.toml"] => true,
                [name] => folder && (!name.starts_with('.') || name == ".opsimath"),
                [topic, file] => {
                    !topic.starts_with('.')
                        && ["log.jsonl", "graph.toml", "resume.md", "resources.md"].contains(&file)
                }
                _ => false,
            }
        })
}

/// The folders on the way to the lab of `key` and to the check opsi keeps of it,
/// outermost first: the parts of the vault that say the drawer changed.
fn lab_folders(vault: &Path, key: &str) -> Vec<PathBuf> {
    let Some((topic, node)) = key.split_once('/') else {
        return Vec::new();
    };
    let checks = vault.join(".opsimath").join("checks");
    let labs = vault.join(topic).join("labs");
    vec![
        checks.clone(),
        checks.join(topic),
        labs.clone(),
        labs.join(node),
    ]
}

/// What a write means for the lab drawer, least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum LabChange {
    None,
    /// The task, the worked example or the kept check: read the lab again.
    Files,
    /// A folder on the way to them was made or removed: watch again, then read.
    Folders,
}

/// What a write means for the lab drawer of `key`. The learner's files, the build folders
/// in the lab, and a folder's times changing say nothing.
fn touches_lab(vault: &Path, key: &str, event: &notify::Event) -> LabChange {
    let Some((topic, node)) = key.split_once('/') else {
        return LabChange::None;
    };
    let kept = format!("{node}.json");
    let writes = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    );
    let folder = matches!(
        event.kind,
        EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder)
    );
    if !writes {
        return LabChange::None;
    }
    let change = |path: &PathBuf| {
        let Ok(inside) = path.strip_prefix(vault) else {
            return LabChange::None;
        };
        let parts: Vec<String> = inside
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect();
        let on_the_way = match parts.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [".opsimath", "checks"] => true,
            [".opsimath", "checks", t] => t == topic,
            [t, "labs"] => t == topic,
            [t, "labs", n] => t == topic && n == node,
            [".opsimath", "checks", t, file] => {
                return match t == topic && file == kept {
                    true => LabChange::Files,
                    false => LabChange::None,
                };
            }
            [t, "labs", n, file] => {
                let shown = t == topic && n == node && ["README.md", "example.md"].contains(&file);
                return match shown {
                    true => LabChange::Files,
                    false => LabChange::None,
                };
            }
            _ => false,
        };
        match on_the_way && folder {
            true => LabChange::Folders,
            false => LabChange::None,
        }
    };
    event
        .paths
        .iter()
        .map(change)
        .max()
        .unwrap_or(LabChange::None)
}

#[cfg(test)]
mod tests {
    use super::{
        Checking, LabChange, LabRead, LabState, Loaded, Notice, hand_over, lab_folders,
        new_folders, notice_words, relevant, touches_lab,
    };
    use crate::model::Recipient;
    use crate::opsi::tests::scripted;
    use crate::views::Role;
    use crate::views::Session;
    use notify::EventKind;
    use notify::event::{AccessKind, CreateKind, MetadataKind, ModifyKind, RemoveKind, RenameMode};
    use std::path::Path;
    use std::time::{Duration, Instant};

    fn event(kind: EventKind, path: &str) -> notify::Event {
        notify::Event::new(kind).add_path(Path::new("/v").join(path))
    }

    #[test]
    fn a_send_starts_the_dean_it_needs_or_says_why_it_could_not() {
        let (dir, opsi, _turn) = scripted("no-dean", "echo 'error: no agent is set' >&2; exit 1");
        let refused = hand_over(&opsi, &Recipient::NewDean, None, "hello", &[], None).unwrap();
        assert!(!refused.delivered);
        assert_eq!(
            refused.reason.as_deref(),
            Some("the dean could not be started: no agent is set")
        );
        let closed = hand_over(
            &opsi,
            &Recipient::Closed(Role::Tutor),
            None,
            "hello",
            &[],
            None,
        )
        .unwrap();
        assert_eq!(closed.reason.as_deref(), Some("the tutor has closed"));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_send_opsi_did_not_answer_is_read_from_the_log() {
        // Logged after the send began, however long the test waits for its turn: a line
        // older than the send is another message.
        let now = (chrono::Utc::now() + chrono::Duration::minutes(1)).format("%Y-%m-%dT%H:%M:%SZ");
        let log = format!(
            r#"[{{"id":"m1","ts":"2026-11-24T16:00:00Z","session":"t1","role":"tutor","kind":"say","text":"hi"}},
                {{"id":"m2","ts":"{now}","session":"t1","role":"tutor","kind":"tell","text":"hello","delivered":false,"reason":"the tutor is still working"}}]"#
        );
        let (dir, opsi, _turn) = scripted(
            "unanswered",
            &format!("case \"$2\" in messages) echo '{log}' ;; *) cat >/dev/null ;; esac"),
        );
        let tutor = Session {
            id: "t1".into(),
            role: Role::Tutor,
            topic: None,
            node: None,
            started: chrono::DateTime::parse_from_rfc3339("2026-11-24T15:00:00Z").unwrap(),
            status: None,
            question: None,
            run: chrono::DateTime::parse_from_rfc3339("2026-11-24T15:00:00Z").unwrap(),
            follows: None,
            examining: None,
            attach: None,
        };
        let outcome = hand_over(
            &opsi,
            &Recipient::Session(tutor),
            None,
            "hello",
            &[],
            Some("m1"),
        )
        .unwrap();
        assert!(!outcome.delivered);
        assert_eq!(
            outcome.reason.as_deref(),
            Some("the tutor is still working")
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_read_that_began_earlier_never_replaces_a_newer_one() {
        let first = Instant::now();
        let second = first + Duration::from_millis(5);
        let mut sessions: Loaded<u32> = Loaded::default();
        sessions.set_read(second, Ok(2));
        sessions.set_read(first, Ok(1));
        assert_eq!(sessions.value, Some(2), "the older read finished last");
        sessions.set_read(
            second + Duration::from_millis(5),
            Err(anyhow::anyhow!("gone")),
        );
        assert_eq!(sessions.value, Some(2));
        assert_eq!(sessions.error.as_deref(), Some("gone"));
    }

    #[test]
    fn a_refusal_gives_its_reason_unless_the_thread_in_view_shows_it() {
        let refused = Notice::Refused {
            role: Role::Examiner,
            reason: "the examiner is still working".into(),
        };
        let reason = "Not delivered to the examiner: the examiner is still working. Your message is still in the box.";
        assert_eq!(notice_words(&refused, false), reason);
        assert_eq!(
            notice_words(&refused, true),
            "Not delivered to the examiner. Your message is still in the box."
        );
    }

    #[test]
    fn only_writes_that_change_what_the_window_shows_refresh_it() {
        let vault = Path::new("/v");
        let write = EventKind::Modify(ModifyKind::Any);
        assert!(relevant(vault, &event(write, ".opsimath/messages.jsonl")));
        assert!(relevant(vault, &event(write, ".opsimath/sessions.json")));
        assert!(relevant(
            vault,
            &event(EventKind::Create(CreateKind::File), "rust/log.jsonl")
        ));
        assert!(!relevant(vault, &event(write, ".opsimath/state.json")));
        assert!(relevant(vault, &event(write, ".opsimath/day.json")));
        assert!(relevant(vault, &event(write, ".opsimath/runs.json")));
        assert!(relevant(vault, &event(write, "opsimath.toml")));
        for file in ["graph.toml", "resume.md", "resources.md"] {
            assert!(
                relevant(vault, &event(write, &format!("rust/{file}"))),
                "{file}"
            );
        }
        assert!(relevant(
            vault,
            &event(EventKind::Create(CreateKind::Folder), "go")
        ));
        assert!(!relevant(
            vault,
            &event(write, "rust/labs/r9.2/target/debug/app")
        ));
        assert!(!relevant(vault, &event(write, "rust/labs/r9.2/src/lib.rs")));
        assert!(!relevant(vault, &event(write, "rust/sessions/t1.md")));
        assert!(!relevant(vault, &event(write, ".git/index")));
        assert!(!relevant(
            vault,
            &event(EventKind::Access(AccessKind::Any), "rust/log.jsonl")
        ));
    }

    fn lab(at: Option<&str>) -> crate::views::Lab {
        let check = at.map(|at| {
            format!(
                r#"{{"at":"{at}","passed":false,"exit":1,"output":"","recorded":true,"assisted":false}}"#
            )
        });
        crate::views::parse(
            "lab",
            &format!(
                r#"{{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":true,
                    "check":"code","last_check":{}}}"#,
                check.unwrap_or("null".into())
            ),
        )
        .unwrap()
    }

    #[test]
    fn a_check_stops_when_its_window_or_vault_goes_away() {
        let stop = std::sync::Arc::new(crate::opsi::Stop::default());
        let checking = Checking {
            key: "go/g3.1".into(),
            title: "Errors".into(),
            stop: stop.clone(),
        };
        assert!(!stop.asked());
        drop(checking);
        assert!(
            stop.asked(),
            "the background then ends the check and its checker"
        );
    }

    #[test]
    fn one_read_of_the_lab_at_a_time_and_a_change_meanwhile_reads_again() {
        let mut state = LabState::new("go/g3.1".into(), 1);
        assert!(state.begin_read());
        assert!(!state.begin_read(), "one is on its way");
        let began = Instant::now();
        let done = state.finish_read(began, Ok(lab(Some("2026-11-24T19:00:00Z"))));
        assert_eq!(
            done,
            LabRead {
                again: true,
                newer: true
            }
        );
        assert!(state.begin_read());
        let done = state.finish_read(Instant::now(), Ok(lab(Some("2026-11-24T19:00:00Z"))));
        assert_eq!(
            done,
            LabRead {
                again: false,
                newer: false
            },
            "the same check"
        );
        assert!(state.begin_read());
        let done = state.finish_read(Instant::now(), Err(anyhow::anyhow!("graph.toml is broken")));
        assert!(!done.newer, "a failed read keeps what showed");
        assert_eq!(state.lab.error.as_deref(), Some("graph.toml is broken"));
        assert!(state.lab.value.is_some());
    }

    #[test]
    fn the_drawer_follows_its_labs_task_and_kept_check_but_not_the_build() {
        let vault = Path::new("/v");
        let write = EventKind::Modify(ModifyKind::Any);
        let made = EventKind::Create(CreateKind::Folder);
        let gone = EventKind::Remove(RemoveKind::Folder);
        let touches = |kind, path: &str| touches_lab(vault, "go/g3.1", &event(kind, path));
        assert_eq!(touches(write, "go/labs/g3.1/README.md"), LabChange::Files);
        assert_eq!(touches(write, "go/labs/g3.1/example.md"), LabChange::Files);
        assert_eq!(
            touches(
                EventKind::Create(CreateKind::File),
                ".opsimath/checks/go/g3.1.json"
            ),
            LabChange::Files
        );
        assert_eq!(
            touches(
                EventKind::Modify(ModifyKind::Name(RenameMode::To)),
                ".opsimath/checks/go/g3.1.json"
            ),
            LabChange::Files,
            "opsi writes the kept check beside it and moves it into place"
        );
        for folder in [
            ".opsimath/checks",
            ".opsimath/checks/go",
            "go/labs",
            "go/labs/g3.1",
        ] {
            assert_eq!(touches(made, folder), LabChange::Folders, "{folder}");
            assert_eq!(touches(gone, folder), LabChange::Folders, "{folder}");
            assert_eq!(
                touches(
                    EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any)),
                    folder
                ),
                LabChange::None,
                "a folder's times change with every build: {folder}"
            );
            assert_eq!(touches(write, folder), LabChange::None, "{folder}");
        }
        assert_eq!(touches(write, "go/labs/g3.1/config.go"), LabChange::None);
        assert_eq!(
            touches(write, "go/labs/g3.1/target/debug/app"),
            LabChange::None
        );
        assert_eq!(touches(write, "go/labs/g3.2/README.md"), LabChange::None);
        assert_eq!(touches(made, "go/labs/g3.2"), LabChange::None);
        assert_eq!(
            touches(write, ".opsimath/checks/go/g3.2.json"),
            LabChange::None
        );
        assert_eq!(touches(write, "rust/labs/g3.1/README.md"), LabChange::None);
        assert_eq!(
            touches(EventKind::Access(AccessKind::Any), "go/labs/g3.1/README.md"),
            LabChange::None
        );
        assert_eq!(
            touches_lab(vault, "nothing", &event(write, "go/labs/g3.1/README.md")),
            LabChange::None
        );
        assert!(LabChange::Folders > LabChange::Files && LabChange::Files > LabChange::None);
        assert_eq!(
            lab_folders(vault, "go/g3.1"),
            [
                Path::new("/v/.opsimath/checks"),
                Path::new("/v/.opsimath/checks/go"),
                Path::new("/v/go/labs"),
                Path::new("/v/go/labs/g3.1"),
            ],
            "outermost first"
        );
    }

    #[test]
    fn a_new_vaults_record_folder_is_watched_once_opsi_makes_it() {
        let vault = Path::new("/v");
        let made = |path: &str| event(EventKind::Create(CreateKind::Folder), path);
        assert!(relevant(vault, &made(".opsimath")));
        assert!(!relevant(vault, &made(".git")));
        let events = [made(".opsimath"), made(".git"), made("go"), made("go/labs")];
        assert_eq!(
            new_folders(vault, &events),
            [Path::new("/v/.opsimath"), Path::new("/v/go")]
        );
    }
}
