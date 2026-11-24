//! The window: the day column, the thread and the reply box, the exam room, History and
//! the Subjects sheet, kept up to date from `opsi`'s views.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use chrono::{Local, NaiveDate};
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::model::{self, Pick, Recipient, Room, Row, Views};
use crate::opsi::Opsi;
use crate::theme::{self, Choice, Palette, SANS};
use crate::thread::{self, Card, Frame, MEASURE, OnAppeal, WIDE};
use crate::views::{Delivery, LogEntry, MapTopic, Message, Role, Session, Source, Time, Today};
use crate::{SwitchTheme, day, room, subjects};

/// Below this width the day column folds into a button in the top bar.
const NARROW: f32 = 1000.;
/// The longest the window goes without reading every view, as the herdr-app panel does.
const REFRESH: Duration = Duration::from_secs(60);
/// How often the window asks whether a working session has stopped.
const TICK: Duration = Duration::from_millis(1500);
/// How often the file watcher's events are collected.
const SETTLE: Duration = Duration::from_millis(250);
/// How many of the newest records the results card looks for the examiner's notes in.
const RECENT: usize = 200;
/// How many of a subject's records the Subjects sheet reads.
const SUBJECT_RECORDS: usize = 2000;

/// The last good value of a view, and why the latest read failed, if it did.
struct Loaded<T> {
    value: Option<T>,
    error: Option<String>,
}

impl<T> Default for Loaded<T> {
    fn default() -> Self {
        Loaded {
            value: None,
            error: None,
        }
    }
}

impl<T> Loaded<T> {
    fn set(&mut self, result: anyhow::Result<T>) {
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
    Refused { role: Role, reason: String },
    Unconfirmed(Role),
}

/// The Subjects sheet: the subject shown, its open lesson and its records.
struct SubjectsSheet {
    topic: String,
    open: Option<String>,
    log: Loaded<Vec<LogEntry>>,
}

pub struct Workspace {
    opsi: Opsi,
    today: Loaded<Today>,
    sessions: Loaded<Vec<Session>>,
    messages: Loaded<Vec<Message>>,
    map: Loaded<Vec<MapTopic>>,
    log: Loaded<Vec<LogEntry>>,
    rows: Rc<Vec<Row>>,
    scroller: Entity<MessageScrollerState>,
    composer: Entity<TextareaState>,
    answer: Entity<TextareaState>,
    ask: Entity<TextareaState>,
    pick: Option<Pick>,
    sending: Option<Role>,
    notice: Option<Notice>,
    starting: bool,
    start_error: Option<String>,
    loading: bool,
    load_again: bool,
    polling: bool,
    last_read: Instant,
    theme: Choice,
    day_open: bool,
    composer_focused: bool,
    placeholder: &'static str,
    /// The examiner's run whose room the learner stepped out of.
    left_room: Option<Time>,
    /// The question the answer field was last focused for.
    focused_question: Option<String>,
    /// Holds focus in the room when no field does, so its shortcuts still work.
    focus: FocusHandle,
    /// The earlier day History shows.
    history: Option<NaiveDate>,
    history_rows: Rc<Vec<Row>>,
    history_scroller: Entity<MessageScrollerState>,
    subjects: Option<SubjectsSheet>,
    readings: HashMap<String, Vec<Source>>,
    reading_asked: HashSet<String>,
    _watcher: Option<RecommendedWatcher>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(opsi: Opsi, theme: Choice, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let history_scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(placeholder(&Recipient::NewDean, false))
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
            cx.observe(&scroller, |_, _, cx| cx.notify()),
            cx.subscribe_in(&composer, window, Self::on_input),
            cx.subscribe_in(&answer, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.notice = None;
                }
                cx.notify();
            }),
            cx.subscribe_in(&ask, window, |this, _, event, window, cx| {
                match event {
                    InputEvent::PressEnter { shift: false, .. } => this.ask_examiner(window, cx),
                    InputEvent::Change => this.notice = None,
                    _ => {}
                }
                cx.notify();
            }),
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::apply(this.theme, window, cx);
            }),
        ];
        let (watcher, events) = match watch(opsi.vault()) {
            Ok((watcher, events)) => (Some(watcher), Some(events)),
            Err(_) => (None, None),
        };
        let mut this = Workspace {
            opsi,
            today: Loaded::default(),
            sessions: Loaded::default(),
            messages: Loaded::default(),
            map: Loaded::default(),
            log: Loaded::default(),
            rows: Rc::new(Vec::new()),
            scroller,
            composer,
            answer,
            ask,
            pick: None,
            sending: None,
            notice: None,
            starting: false,
            start_error: None,
            loading: false,
            load_again: false,
            polling: false,
            last_read: Instant::now(),
            theme,
            day_open: false,
            composer_focused: false,
            placeholder: placeholder(&Recipient::NewDean, false),
            left_room: None,
            focused_question: None,
            focus: cx.focus_handle(),
            history: None,
            history_rows: Rc::new(Vec::new()),
            history_scroller,
            subjects: None,
            readings: HashMap::new(),
            reading_asked: HashSet::new(),
            _watcher: watcher,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this.keep_up(cx);
        if let Some(events) = events {
            this.follow_changes(events, cx);
        }
        this
    }

    pub fn composer(&self) -> Entity<TextareaState> {
        self.composer.clone()
    }

    fn focus_composer(&self, window: &mut Window, cx: &mut App) {
        self.composer
            .update(cx, |state, cx| state.focus(window, cx));
    }

    /// Asks for the sessions' status often while one works, so "is writing" clears soon
    /// after it stops, and reads every view at the quiet rate otherwise.
    fn keep_up(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let alive = this.update(cx, |this, cx| {
                    if model::busy(this.sessions()) || this.sending.is_some() {
                        this.poll_sessions(cx);
                    } else if this.last_read.elapsed() >= REFRESH {
                        this.refresh(cx);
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
                    this.sessions.set(sessions);
                    this.rebuild(cx);
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    fn follow_changes(
        &self,
        events: Receiver<notify::Result<notify::Event>>,
        cx: &mut Context<Self>,
    ) {
        let vault = self.opsi.vault().to_path_buf();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SETTLE).await;
                let changed = events
                    .try_iter()
                    .filter_map(Result::ok)
                    .any(|event| relevant(&vault, &event));
                if changed && this.update(cx, |this, cx| this.refresh(cx)).is_err() {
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
        cx.spawn(async move |this, cx| {
            let (today, sessions, messages, map, log) = cx
                .background_executor()
                .spawn(async move {
                    std::thread::scope(|scope| {
                        let today = scope.spawn(|| opsi.today());
                        let sessions = scope.spawn(|| opsi.sessions());
                        let map = scope.spawn(|| opsi.map());
                        let log = scope.spawn(|| opsi.log(None, RECENT));
                        let messages = opsi.messages();
                        (
                            joined(today),
                            joined(sessions),
                            messages,
                            joined(map),
                            joined(log),
                        )
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.today.set(today);
                this.sessions.set(sessions);
                this.messages.set(messages);
                this.map.set(map);
                this.log.set(log);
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
            log: self.log.value.as_deref().unwrap_or_default(),
        }
    }

    fn recipient(&self, cx: &App) -> Recipient {
        let typing = !self.composer.read(cx).value().trim().is_empty();
        model::recipient(self.sessions(), self.messages(), self.pick.as_ref(), typing)
    }

    /// The room, unless the learner stepped out of this run's.
    fn room(&self) -> Option<Room> {
        model::room(self.views()).filter(|room| self.left_room != Some(room.examiner.run))
    }

    /// Works the thread out again and changes only the rows that differ, so the list
    /// keeps its place.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let recipient = self.recipient(cx);
        let rows = model::thread(
            self.views(),
            &recipient,
            self.sending.is_some(),
            Local::now(),
        );
        splice(&self.scroller, &mut self.rows, rows, cx);
        if let Some(day) = self.history {
            let rows = model::history(self.messages(), day);
            splice(&self.history_scroller, &mut self.history_rows, rows, cx);
        }
        if let Some(key) = lesson_key(recipient.session()) {
            self.want_reading(key, cx);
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
                this.readings.insert(key, sources.unwrap_or_default());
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
            InputEvent::Change => self.notice = None,
            _ => {}
        }
        cx.notify();
    }

    fn ask_the_dean(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick = Some(Pick {
            role: Role::Dean,
            after: self.messages().len(),
        });
        self.notice = None;
        self.rebuild(cx);
        self.focus_composer(window, cx);
    }

    /// Puts an appeal's first words in the box, after anything typed, addressed to the
    /// examiner if one is open, else to the dean, who files it once the learner sends it.
    fn appeal(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.composer.read(cx).value().trim().to_string();
        let text = if typed.is_empty() {
            draft.to_string()
        } else {
            format!("{typed}\n\n{draft}")
        };
        let end = text.len();
        self.composer.update(cx, |state, cx| {
            state.set_value(text, window, cx);
            state.set_selected_range(end..end, cx);
        });
        let examiner = self.sessions().iter().any(|s| s.role == Role::Examiner);
        self.pick = Some(Pick {
            role: if examiner { Role::Examiner } else { Role::Dean },
            after: self.messages().len(),
        });
        self.notice = None;
        self.rebuild(cx);
        self.focus_composer(window, cx);
    }

    /// Answers the open question the box names, or tells its session. With no dean open,
    /// asking the dean starts one first.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let recipient = self.recipient(cx);
        let question = recipient.session().and_then(|s| s.question.clone());
        self.deliver(self.composer.clone(), recipient, question, window, cx);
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
        if self.sending.is_some() || text.is_empty() {
            return;
        }
        let role = recipient.role();
        let before = self.messages().len();
        self.sending = Some(role);
        self.notice = None;
        self.rebuild(cx);
        self.scroller
            .update(cx, |state, cx| state.scroll_to_end(cx));
        let opsi = self.opsi.clone();
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_executor()
                .spawn(async move { hand_over(&opsi, &recipient, question, &text, before) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                match outcome {
                    Some(Delivery {
                        delivered: true, ..
                    }) => {
                        field.update(cx, |state, cx| state.set_value("", window, cx));
                    }
                    Some(Delivery { reason, .. }) => {
                        this.notice = Some(Notice::Refused {
                            role,
                            reason: reason.unwrap_or_else(|| "opsi gave no reason".into()),
                        })
                    }
                    None => this.notice = Some(Notice::Unconfirmed(role)),
                }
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
        cx.notify();
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { opsi.start(&args) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.starting = false;
                this.start_error = match result {
                    Ok(started) if started.started || started.shown => None,
                    Ok(started) => Some(
                        started
                            .reason
                            .unwrap_or_else(|| "opsi did not say why".into()),
                    ),
                    Err(error) => Some(format!("{error:#}")),
                };
                this.refresh(cx);
            });
        })
        .detach();
    }

    fn set_minutes(&mut self, minutes: u32, cx: &mut Context<Self>) {
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { opsi.set_minutes(minutes) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.today.set(result);
                this.rebuild(cx);
            });
        })
        .detach();
    }

    fn switch_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = self.theme.next();
        if let Err(error) = self.theme.remember() {
            eprintln!("the theme will not be remembered: {error:#}");
        }
        theme::apply(self.theme, window, cx);
        cx.notify();
    }

    fn open_history(&mut self, day: Option<NaiveDate>, cx: &mut Context<Self>) {
        self.history = day;
        let rows = day
            .map(|day| model::history(self.messages(), day))
            .unwrap_or_default();
        self.history_rows = Rc::new(rows);
        let count = self.history_rows.len();
        self.history_scroller.update(cx, |state, cx| {
            state.reset(count, cx);
            state.scroll_to_item(0, cx);
        });
        cx.notify();
    }

    fn open_subjects(&mut self, topic: &str, cx: &mut Context<Self>) {
        let open = self.map().iter().find(|t| t.name == topic).and_then(|t| {
            model::parts(t, Local::now())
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
        cx.spawn(async move |this, cx| {
            let asked = topic.clone();
            let log = cx
                .background_executor()
                .spawn(async move { opsi.log(Some(&asked), SUBJECT_RECORDS) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(sheet) = this.subjects.as_mut().filter(|s| s.topic == topic) {
                    sheet.log.set(log);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn day_column(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let p = Palette::get(cx);
        let day = self
            .today
            .value
            .as_ref()
            .map(|today| model::day(today, self.sessions()));
        let entity = cx.entity();
        let theme_entity = cx.entity();
        let subject_entity = cx.entity();
        day::column(
            day.as_ref(),
            self.today.error.as_deref(),
            Local::now(),
            p,
            day::Actions {
                on_minutes: Box::new(move |minutes, _, cx| {
                    entity.update(cx, |this, cx| this.set_minutes(minutes, cx))
                }),
                on_theme: Box::new(move |_, window, cx| {
                    theme_entity.update(cx, |this, cx| this.switch_theme(window, cx))
                }),
                theme_label: self.theme.label(),
                on_subject: Rc::new(move |topic, _, cx| {
                    subject_entity.update(cx, |this, cx| this.open_subjects(topic, cx))
                }),
                open_subject: self.subjects.as_ref().map(|s| s.topic.clone()),
            },
        )
    }

    fn top_bar(&self, recipient: &Recipient, narrow: bool, cx: &mut Context<Self>) -> Div {
        let p = Palette::get(cx);
        let today = self.today.value.as_ref();
        let (place, detail) = match self.history {
            Some(day) => (day.format("%A %-d %B").to_string(), Some("History".into())),
            None => match recipient.session() {
                Some(Session {
                    role: Role::Tutor,
                    topic: Some(topic),
                    node: Some(node),
                    ..
                }) => {
                    let key = format!("{topic}/{node}");
                    let title = today.map(|t| t.title(&key).to_string()).unwrap_or(key);
                    let subject = today.map(|t| t.subject(topic).to_string());
                    (
                        title,
                        Some(format!("lesson · {}", subject.unwrap_or(topic.clone()))),
                    )
                }
                _ => (format!("The {}", recipient.role().name()), None),
            },
        };
        let button = |id: &'static str, label: String, on: bool| {
            thread::quiet_button(id, &label, p).when(on, |el| el.bg(p.sunk))
        };
        let quiet = |id: &'static str, label: String| {
            div()
                .id(id)
                .flex_none()
                .px(px(6.))
                .py(px(8.))
                .text_size(px(13.))
                .line_height(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|el| el.text_color(p.ink))
                .child(label)
        };
        let reading = match (self.history, lesson_key(recipient.session())) {
            (None, Some(key)) => self
                .readings
                .get(&key)
                .and_then(|sources| sources.iter().find(|s| s.url.is_some()))
                .cloned(),
            _ => None,
        };
        let minutes = today.map(|t| t.budget_minutes).unwrap_or(0);
        let days = model::days(self.messages(), Local::now());
        let left_room = self.left_room.is_some() && model::room(self.views()).is_some();
        let mut bar = h_flex()
            .h(px(46.))
            .flex_none()
            .px(px(24.))
            .gap(px(12.))
            .items_center()
            .border_b_1()
            .border_color(p.rule)
            .bg(p.paper)
            .text_size(px(13.5))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(place),
                    )
                    .when_some(detail, |el, detail| {
                        el.child(div().text_size(px(13.)).text_color(p.muted).child(detail))
                    }),
            );
        if let Some(shown) = self.history {
            let at = days.iter().position(|d| *d == shown);
            let earlier = at.and_then(|i| days.get(i + 1)).copied();
            let later = at
                .and_then(|i| i.checked_sub(1))
                .and_then(|i| days.get(i))
                .copied();
            return bar
                .when_some(earlier, |el, day| {
                    el.child(quiet("earlier", "‹ Earlier".into()).on_click(
                        cx.listener(move |this, _, _, cx| this.open_history(Some(day), cx)),
                    ))
                })
                .when_some(later, |el, day| {
                    el.child(quiet("later", "Later ›".into()).on_click(
                        cx.listener(move |this, _, _, cx| this.open_history(Some(day), cx)),
                    ))
                })
                .child(
                    button("back-today", "Back to today".into(), false)
                        .on_click(cx.listener(|this, _, _, cx| this.open_history(None, cx))),
                );
        }
        bar = bar
            .when_some(reading, |el, source| {
                let url = source.url.clone().unwrap_or_default();
                el.child(
                    quiet("reading", format!("{} ↗", source.text))
                        .max_w(px(260.))
                        .truncate()
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            })
            .when(!days.is_empty(), |el| {
                let latest = days.first().copied();
                el.child(
                    quiet("history", "History".into())
                        .on_click(cx.listener(move |this, _, _, cx| this.open_history(latest, cx))),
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
            .when(narrow, |el| {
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
            .when(recipient.role() != Role::Dean, |el| {
                el.child(
                    button("ask-dean", "Ask the dean".into(), false)
                        .on_click(cx.listener(|this, _, window, cx| this.ask_the_dean(window, cx))),
                )
            });
        bar
    }

    fn notice_text(&self) -> Option<String> {
        self.notice.as_ref().map(|notice| match notice {
            Notice::Refused { role, reason } if self.thread_shows(reason) => format!(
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
        let question = recipient
            .session()
            .and_then(|s| s.question.as_ref())
            .is_some();
        let working = recipient.session().is_some_and(Session::working);
        let empty = self.composer.read(cx).value().trim().is_empty();
        let wanted = placeholder(recipient, working);
        if self.placeholder != wanted {
            self.placeholder = wanted;
            self.composer
                .update(cx, |state, cx| state.set_placeholder(wanted, window, cx));
        }
        let scrolled_up = self.scroller.read(cx).is_scrolled_up();
        let to = h_flex()
            .mb(px(8.))
            .gap(px(8.))
            .items_center()
            .text_size(px(13.))
            .line_height(px(13.))
            .text_color(p.muted)
            .when(question, |el| {
                el.child(div().size(px(7.)).rounded_full().bg(p.accent))
            })
            .child("To")
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.ink)
                    .child(format!("the {}", recipient.role().name())),
            )
            .when(question, |el| el.child("· answering the question above"))
            .when(*recipient == Recipient::NewDean, |el| {
                el.child("· the dean starts when you send")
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
        let sending = self.sending.is_some();
        let send = div()
            .id("send")
            .flex_none()
            .px(px(12.))
            .py(px(8.))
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
            .pl(px(16.))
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
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .pb(px(1.))
                    .text_size(px(15.5))
                    .text_color(p.ink)
                    .child(Textarea::new(&self.composer).appearance(false)),
            )
            .child(send);
        let notice = self.notice_text();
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
                    .child(field)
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

    /// A list of thread rows. The rows of today carry the cards' buttons; History's
    /// rows have none.
    fn list(
        &self,
        id: &'static str,
        rows: Rc<Vec<Row>>,
        scroller: Entity<MessageScrollerState>,
        measure: Pixels,
        wide: Pixels,
        cx: &mut Context<Self>,
    ) -> MessageScroller {
        let entity = cx.entity();
        let now = Local::now();
        let starting = self.starting;
        let start_error: Option<Rc<str>> = self.start_error.as_deref().map(Rc::from);
        let appeal_entity = cx.entity();
        let on_appeal: OnAppeal = Rc::new(move |draft, window, cx| {
            appeal_entity.update(cx, |this, cx| this.appeal(draft, window, cx))
        });
        MessageScroller::new(id, scroller, move |index, _, cx| {
            let Some(row) = rows.get(index) else {
                return div().into_any_element();
            };
            let continues = match (index.checked_sub(1).and_then(|i| rows.get(i)), row) {
                (Some(Row::Message(before)), Row::Message(message)) => {
                    before.session == message.session
                        && !before.kind.by_learner()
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
            };
            let next = match row {
                Row::LeftOff(card) => Some(card.next.as_ref()),
                Row::Results(card) => Some(card.next.as_ref()),
                _ => None,
            };
            let card = next.map(|next| {
                let entity = entity.clone();
                let args = next.and_then(|s| s.start.clone());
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
            thread::row(row, &frame, card)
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
        };
        room::draw(
            room::Parts {
                room,
                answer: &self.answer,
                ask: &self.ask,
                answer_empty: self.answer.read(cx).value().trim().is_empty(),
                ask_empty: self.ask.read(cx).value().trim().is_empty(),
                sending: self.sending.is_some(),
                notice: self.notice_text(),
                on_stop: Box::new(cx.listener(|this, _, _, cx| {
                    this.left_room = model::room(this.views()).map(|r| r.examiner.run);
                    this.notice = None;
                    cx.notify();
                })),
                on_answer: Box::new(
                    cx.listener(|this, _, window, cx| this.answer_question(window, cx)),
                ),
                on_ask: Box::new(cx.listener(|this, _, window, cx| this.ask_examiner(window, cx))),
            },
            &frame,
            width,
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
            .and_then(|key| model::detail(topic, key, log, now));
        let reading = sheet
            .open
            .as_ref()
            .and_then(|key| self.readings.get(key))
            .map(Vec::as_slice)
            .unwrap_or_default();
        let topic_entity = cx.entity();
        let lesson_entity = cx.entity();
        Some(subjects::draw(
            subjects::Sheet {
                topics,
                topic: &sheet.topic,
                parts: model::parts(topic, now),
                open: sheet.open.as_deref(),
                detail,
                reading,
                on_topic: Rc::new(move |name, _, cx| {
                    topic_entity.update(cx, |this, cx| this.open_subjects(name, cx))
                }),
                on_lesson: Rc::new(move |key, _, cx| {
                    lesson_entity.update(cx, |this, cx| this.open_lesson(key, cx))
                }),
                on_link: Rc::new(|url, _, cx| cx.open_url(url)),
                on_close: Box::new(cx.listener(|this, _, _, cx| {
                    this.subjects = None;
                    cx.notify();
                })),
            },
            p,
        ))
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let switch = cx.listener(|this, _: &SwitchTheme, window, cx| this.switch_theme(window, cx));
        if let Some(room) = self.room() {
            let open = room
                .question
                .as_ref()
                .filter(|q| q.is_open_question())
                .map(|q| q.id.clone());
            if open.is_some() && open != self.focused_question {
                self.focused_question = open;
                self.answer.update(cx, |state, cx| state.focus(window, cx));
            } else if window.focused(cx).is_none() {
                self.focus.focus(window, cx);
            }
            return div()
                .id("workspace")
                .track_focus(&self.focus)
                .size_full()
                .font_family(SANS)
                .on_action(switch)
                .child(self.room_view(&room, window, cx))
                .into_any_element();
        }
        let width = window.viewport_size().width;
        let narrow = width < px(NARROW);
        let pane = if narrow {
            width
        } else {
            width - px(day::WIDTH)
        };
        let measure = px(MEASURE).min(pane - px(48.));
        let wide = px(WIDE).min(pane - px(48.)).max(measure);
        let recipient = self.recipient(cx);

        let list = match self.history {
            Some(_) => self.list(
                "history",
                self.history_rows.clone(),
                self.history_scroller.clone(),
                measure,
                wide,
                cx,
            ),
            None => self.list(
                "thread",
                self.rows.clone(),
                self.scroller.clone(),
                measure,
                wide,
                cx,
            ),
        };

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

        let foot = match self.history {
            Some(_) => h_flex()
                .flex_none()
                .w_full()
                .justify_center()
                .py(px(16.))
                .border_t_1()
                .border_color(p.rule)
                .text_size(px(13.))
                .text_color(p.muted)
                .child("History shows what was said. The thread opens on today."),
            None => self.composer_view(&recipient, measure, window, cx),
        };

        let sheet = self.subjects_sheet(cx).map(|sheet| {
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
                )
        });

        let pane_view = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.paper)
            .child(self.top_bar(&recipient, narrow, cx))
            .children(banner)
            .child(div().flex_1().min_h_0().child(list))
            .child(foot)
            .children(sheet);

        let overlay = (narrow && self.day_open).then(|| {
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

        h_flex()
            .id("workspace")
            .relative()
            .size_full()
            .bg(p.paper)
            .text_color(p.ink)
            .font_family(SANS)
            .on_action(switch)
            .when(!narrow, |el| el.child(self.day_column(cx)))
            .child(pane_view)
            .children(overlay)
            .into_any_element()
    }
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

fn placeholder(recipient: &Recipient, working: bool) -> &'static str {
    let question = recipient.session().is_some_and(|s| s.question.is_some());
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
    before: usize,
) -> Option<Delivery> {
    let session = match recipient {
        Recipient::Session(session) => session.id.clone(),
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
    opsi.send(question.as_deref(), &session, text).or_else(|| {
        let messages = opsi.messages().ok()?;
        model::logged(&messages, before, &session, text)
    })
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
    watcher.watch(vault, RecursiveMode::Recursive)?;
    Ok((watcher, receiver))
}

// opsi writes its own bookkeeping under .opsimath on every read; only the message log
// and the session registry there say something changed.
fn relevant(vault: &Path, event: &notify::Event) -> bool {
    let writes = matches!(
        event.kind,
        EventKind::Create(_) | EventKind::Modify(_) | EventKind::Remove(_)
    );
    writes
        && event.paths.iter().any(|path| {
            let Ok(inside) = path.strip_prefix(vault) else {
                return false;
            };
            match inside.strip_prefix(".opsimath") {
                Ok(rest) => {
                    rest == Path::new("messages.jsonl") || rest == Path::new("sessions.json")
                }
                Err(_) => !inside.starts_with(".git"),
            }
        })
}

#[cfg(test)]
mod tests {
    use super::relevant;
    use notify::EventKind;
    use notify::event::{AccessKind, CreateKind, ModifyKind};
    use std::path::Path;

    fn event(kind: EventKind, path: &str) -> notify::Event {
        notify::Event::new(kind).add_path(Path::new("/v").join(path))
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
        assert!(!relevant(vault, &event(write, ".git/index")));
        assert!(!relevant(
            vault,
            &event(EventKind::Access(AccessKind::Any), "rust/log.jsonl")
        ));
    }
}
