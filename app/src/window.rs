//! The window: the day column, the thread and the reply box, kept up to date from
//! `opsi`'s views.

use std::path::Path;
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use chrono::Local;
use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::message_scroller::{MessageScroller, MessageScrollerState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};

use crate::model::{self, Pick, Recipient, Row};
use crate::opsi::Opsi;
use crate::theme::{self, Choice, Palette, SANS};
use crate::thread::{self, Card, Frame, MEASURE, WIDE};
use crate::views::{Delivery, Message, Role, Session, Today};
use crate::{SwitchTheme, day};

/// Below this width the day column folds into a button in the top bar.
const NARROW: f32 = 1000.;
/// The longest the window goes without asking opsi, as the herdr-app panel does.
const REFRESH: Duration = Duration::from_secs(60);
/// How often the file watcher's events are collected.
const SETTLE: Duration = Duration::from_millis(250);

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

pub struct Workspace {
    opsi: Opsi,
    today: Loaded<Today>,
    sessions: Loaded<Vec<Session>>,
    messages: Loaded<Vec<Message>>,
    rows: Rc<Vec<Row>>,
    scroller: Entity<MessageScrollerState>,
    composer: Entity<TextareaState>,
    pick: Option<Pick>,
    sending: Option<Role>,
    notice: Option<Notice>,
    starting: bool,
    start_error: Option<String>,
    loading: bool,
    load_again: bool,
    theme: Choice,
    day_open: bool,
    composer_focused: bool,
    placeholder: &'static str,
    _watcher: Option<RecommendedWatcher>,
    _subscriptions: Vec<Subscription>,
}

impl Workspace {
    pub fn new(opsi: Opsi, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder(placeholder(&Recipient::NewDean, false))
        });
        let subscriptions = vec![
            cx.observe(&scroller, |_, _, cx| cx.notify()),
            cx.subscribe_in(&composer, window, Self::on_input),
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
            rows: Rc::new(Vec::new()),
            scroller,
            composer,
            pick: None,
            sending: None,
            notice: None,
            starting: false,
            start_error: None,
            loading: false,
            load_again: false,
            theme: Choice::System,
            day_open: false,
            composer_focused: false,
            placeholder: placeholder(&Recipient::NewDean, false),
            _watcher: watcher,
            _subscriptions: subscriptions,
        };
        this.refresh(cx);
        this.every_minute(cx);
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

    fn every_minute(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(REFRESH).await;
                if this.update(cx, |this, cx| this.refresh(cx)).is_err() {
                    break;
                }
            }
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

    /// Reads all three views. One read at a time; a change during a read asks for one more.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.load_again = true;
            return;
        }
        self.loading = true;
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let (today, sessions, messages) = cx
                .background_executor()
                .spawn(async move {
                    std::thread::scope(|scope| {
                        let today = scope.spawn(|| opsi.today());
                        let sessions = scope.spawn(|| opsi.sessions());
                        let messages = opsi.messages();
                        (joined(today), joined(sessions), messages)
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.today.set(today);
                this.sessions.set(sessions);
                this.messages.set(messages);
                this.loading = false;
                this.rebuild(cx);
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

    fn recipient(&self, cx: &App) -> Recipient {
        let typing = !self.composer.read(cx).value().trim().is_empty();
        model::recipient(self.sessions(), self.messages(), self.pick.as_ref(), typing)
    }

    /// Works the thread out again and changes only the rows that differ, so the list
    /// keeps its place.
    fn rebuild(&mut self, cx: &mut Context<Self>) {
        let recipient = self.recipient(cx);
        let rows = model::thread(
            self.messages(),
            self.sessions(),
            self.today.value.as_ref(),
            &recipient,
            self.sending.is_some(),
            Local::now(),
        );
        let old = self.rows.len();
        let same = self
            .rows
            .iter()
            .zip(&rows)
            .take_while(|(a, b)| a == b)
            .count();
        let new = rows.len();
        self.rows = Rc::new(rows);
        if same < old || same < new {
            self.scroller
                .update(cx, |state, cx| _ = state.splice(same..old, new - same, cx));
        }
        cx.notify();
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

    /// Answers an open question, or tells the session the box names. With no dean open,
    /// asking the dean starts one first. What opsi did not confirm is looked up in the log.
    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).value().trim().to_string();
        if self.sending.is_some() || text.is_empty() {
            return;
        }
        let recipient = self.recipient(cx);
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
                .spawn(async move { deliver(&opsi, &recipient, &text, before) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sending = None;
                match outcome {
                    Some(Delivery {
                        delivered: true, ..
                    }) => {
                        this.composer
                            .update(cx, |state, cx| state.set_value("", window, cx));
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
        theme::apply(self.theme, window, cx);
        cx.notify();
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
            },
        )
    }

    fn top_bar(&self, recipient: &Recipient, narrow: bool, cx: &mut Context<Self>) -> Div {
        let p = Palette::get(cx);
        let today = self.today.value.as_ref();
        let (place, detail) = match recipient.session() {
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
        };
        let button = |id: &'static str, label: String, on: bool| {
            div()
                .id(id)
                .px(px(12.))
                .py(px(8.))
                .rounded(px(7.))
                .border_1()
                .border_color(p.rule2)
                .bg(if on { p.sunk } else { p.raised })
                .text_size(px(13.))
                .line_height(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.ink)
                .cursor_pointer()
                .child(label)
        };
        let minutes = today.map(|t| t.budget_minutes).unwrap_or(0);
        h_flex()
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
            )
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
        let notice = self.notice.as_ref().map(|notice| match notice {
            Notice::Refused { role, reason } if self.thread_shows(reason) => format!(
                "Not delivered to the {}. Your message is still in the box.",
                role.name()
            ),
            Notice::Refused { role, reason } => format!(
                "Not delivered to the {}: {reason}. Your message is still in the box.",
                role.name()
            ),
            Notice::Unconfirmed(role) => format!(
                "Could not confirm that the {} got this. Check the thread before you send it again.",
                role.name()
            ),
        });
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
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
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

        let rows = self.rows.clone();
        let entity = cx.entity();
        let now = Local::now();
        let starting = self.starting;
        let start_error: Option<Rc<str>> = self.start_error.as_deref().map(Rc::from);
        let list = MessageScroller::new("thread", self.scroller.clone(), move |index, _, cx| {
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
            let card = match row {
                Row::LeftOff(card) => {
                    let entity = entity.clone();
                    let args = card.next.as_ref().and_then(|s| s.start.clone());
                    Some(Card {
                        card,
                        starting,
                        error: start_error.as_deref(),
                        on_start: Box::new(move |_, _, cx| {
                            if let Some(args) = args.clone() {
                                entity.update(cx, |this, cx| this.start(args, cx));
                            }
                        }),
                    })
                }
                _ => None,
            };
            thread::row(row, &frame, card)
        })
        .with_list_style(StyleRefinement::default().pt(px(4.)).pb(px(22.)))
        .with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))
        .size_full();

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

        let pane_view = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(p.paper)
            .child(self.top_bar(&recipient, narrow, cx))
            .children(banner)
            .child(div().flex_1().min_h_0().child(list))
            .child(self.composer_view(&recipient, measure, window, cx));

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
            .on_action(
                cx.listener(|this, _: &SwitchTheme, window, cx| this.switch_theme(window, cx)),
            )
            .when(!narrow, |el| el.child(self.day_column(cx)))
            .child(pane_view)
            .children(overlay)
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

fn deliver(opsi: &Opsi, recipient: &Recipient, text: &str, before: usize) -> Option<Delivery> {
    let (session, question) = match recipient {
        Recipient::Session(session) => (session.id.clone(), session.question.clone()),
        Recipient::NewDean => match opsi.start(&["dean".to_string()]) {
            Ok(started) => match started.id {
                Some(id) => (id, None),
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
