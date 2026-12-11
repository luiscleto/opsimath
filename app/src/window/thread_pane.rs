//! The thread's pane: its top bar, its rows, its reply box, and where the thread lands when
//! it opens.

use std::cell::Cell;
use std::rc::Rc;

use chrono::Local;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::message_scroller::MessageScroller;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::drafts::Which;
use crate::files;
use crate::model::{
    self, Blocked, Event, Go, Handoff, Landing, Recipient, Row, RowFocus, RowFocusState,
};
use crate::send;
use crate::theme::{Palette, SANS};
use crate::thread::{self, Card, Frame, OnAppeal, RowLook};
use crate::topbar;
use crate::views::{Role, Session};

use super::{ENTER_SENDS, Workspace, scrolled_up};

/// What the empty reply box says while its session is blocked on its own terminal.
const BLOCKED_PLACEHOLDER: &str = "Waiting for the prompt in its terminal…";

/// The keys a text field takes, reserving its height even while hidden so nothing shifts.
fn enter_hint(text: Option<&'static str>, p: Palette) -> Div {
    div()
        .mt(px(6.))
        .px(px(4.))
        .min_h(px(16.))
        .text_size(px(11.5))
        .line_height(px(16.))
        .text_color(p.muted)
        .when_some(text, |el, text| el.child(text))
}

impl Workspace {
    /// The bar over the thread: navigation tabs, the current open chapter's heading, the
    /// lab or reading link, and the secondary actions. `today`: the day column is folded, so
    /// its button stands in the bar.
    pub(super) fn top_bar(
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
        let reading = recipient
            .session()
            .and_then(Session::lesson_key)
            .and_then(|key| {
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
        let has_lab = self.current_lab().is_some();
        let drawer_open = self.drawer_open(recipient);
        let run = recipient.run();
        let open_room = model::room(self.views()).filter(|_| self.room().is_none());
        let stepped_out = model::stepped_out(open_room.as_ref(), self.place.exam.as_ref());
        let handoff_to_exam = self.place.stay.is_some() && open_room.is_some();
        let has_exam_row = self.rows.iter().any(|r| matches!(r, Row::Exam { .. }));
        let exam_card_in_view = model::exam_card_in_view(
            has_exam_row,
            self.exam_card_visible.get(),
            scrolled_up(self.scroller.read(cx)),
        );
        let show_exam =
            model::bar_shows_exam(open_room.is_some(), handoff_to_exam, exam_card_in_view);
        let current = if self.subjects.is_some() {
            topbar::Current::Subjects
        } else {
            topbar::Current::Thread
        };
        topbar::draw(
            topbar::TopBar {
                current,
                narrow,
                focus: topbar::BarHandles::Page(&self.bar_focus),
                on_home: Box::new(cx.listener(|this, _, _, cx| this.go_home(cx))),
                on_subjects: self.layers_at(None, cx).can_open_subjects().then(|| {
                    Box::new(cx.listener(|this, _, window, cx| this.toggle_subjects(window, cx)))
                        as thread::OnClick
                }),
                on_settings: Box::new(
                    cx.listener(|this, _, window, cx| this.open_settings(window, cx)),
                ),
                heading: Some(topbar::Heading { place, detail }),
                exam: show_exam.then(|| topbar::Action {
                    label: open_room
                        .as_ref()
                        .map_or_else(
                            || model::exam_label(stepped_out),
                            |r| r.kind.enter_label(stepped_out),
                        )
                        .into(),
                    on_click: Box::new(cx.listener(|this, _, _, cx| {
                        this.notices.sent = None;
                        this.go(Event::EnterRoom, cx);
                    })),
                }),
                lab: has_lab.then(|| topbar::LabAction {
                    open: drawer_open,
                    on_click: Box::new(cx.listener(move |this, _, window, cx| {
                        this.viewing = None;
                        if drawer_open {
                            this.drawer_run = None;
                            this.focus_check = true;
                        } else {
                            this.day_open = false;
                            this.drawer_run = run.clone();
                        }
                        this.keep_layers_focus(window, cx);
                        cx.notify();
                    })),
                }),
                reading: reading.map(|source| topbar::ReadingLink {
                    text: source.text,
                    url: source.url.unwrap_or_default(),
                }),
                today: today.then(|| topbar::ToggleAction {
                    label: format!("Today · {}", model::minutes_label(minutes)),
                    active: self.day_open,
                    on_click: Box::new(cx.listener(|this, _, window, cx| {
                        this.day_open = !this.day_open;
                        if this.day_open && this.layers(window, cx).lab_sheet {
                            this.drawer_run = None;
                        }
                        this.keep_layers_focus(window, cx);
                        cx.notify();
                    })),
                }),
                ask_dean: (recipient.role() != Role::Dean
                    || matches!(recipient, Recipient::Closed(_)))
                .then(|| {
                    Box::new(cx.listener(|this, _, window, cx| {
                        let takes = this.takes_along(window, cx);
                        this.ask_the_dean(takes, window, cx)
                    })) as thread::OnClick
                }),
                back: None,
            },
            p,
        )
    }

    /// What the box's area says while the run the learner was with has closed and they have
    /// not gone on: who closed, who is next, and the one way on.
    fn handoff(&self) -> Option<Handoff> {
        let stay = self.place.stay.as_ref()?;
        let examining = model::room(self.views());
        // An exam opened by a hand-off is where the learner goes next, in its room.
        let exam = examining.clone().filter(|_| self.room().is_none());
        let next = match &exam {
            Some(room) => Recipient::Session(room.examiner.clone()),
            None => model::recipient(
                self.sessions(),
                self.messages(),
                None,
                None,
                examining.map(|room| room.examiner.id).as_deref(),
            ),
        };
        let step = match (&next, self.today.value.as_ref()) {
            (Recipient::NewDean, Some(today)) => {
                model::next_step(today, &self.views(), Local::now()).and_then(|next| {
                    let args = next.step.start.clone()?;
                    Some((next.step.title, args))
                })
            }
            _ => None,
        };
        let stepped_out = model::stepped_out(exam.as_ref(), self.place.exam.as_ref());
        Some(model::handoff(
            stay,
            &next,
            self.messages(),
            step,
            self.today.value.as_ref(),
            exam.is_some().then_some(stepped_out),
        ))
    }

    /// Goes on from a run that closed, where the hand-off's button points, with what the
    /// box holds. An examiner that examines is gone to in its room.
    fn go_on(&mut self, go: Go, window: &mut Window, cx: &mut Context<Self>) {
        let takes = self.takes_along(window, cx);
        match go {
            Go::To(session) => {
                self.taking = takes;
                self.go(Event::GoTo(session), cx);
                self.land_at(Landing::End, cx);
                self.focus_reply_box(window, cx);
            }
            Go::Start(args) => {
                self.start_step(args, takes, window, cx);
                self.focus_reply_box(window, cx);
            }
            Go::Dean => self.ask_the_dean(takes, window, cx),
        }
    }

    /// A control of the thread pressed now takes the box's draft along: the window is the one
    /// in use, and nothing stands over the thread.
    fn takes_along(&self, window: &Window, cx: &App) -> bool {
        self.window_active && !self.layers(window, cx).any_covering()
    }

    /// The hand-off in the box's area: what happened, and its button, which takes the
    /// keyboard's focus when nothing else has it.
    fn handoff_view(&self, handoff: Handoff, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let p = Palette::get(cx);
        let reply = self.reply_box.read(cx).focus_handle(cx);
        let elsewhere = self.page_focus.contains_focused(window, cx)
            && window
                .focused(cx)
                .is_some_and(|focused| focused != reply && focused != self.handoff_focus);
        let typing = self.has_draft(Which::Thread, cx);
        if model::handoff_takes_keys(self.layers(window, cx).any_covering(), typing, elsewhere)
            && !self.handoff_focus.is_focused(window)
        {
            controls::give_focus(&self.handoff_focus, window, cx);
        }
        let on_click = handoff.go.clone();
        let button = controls::with_focus(
            controls::primary_button_on("go-on", &handoff.label, false, p.raised, p)
                .px(px(14.))
                .py(px(9.))
                .text_size(px(13.5))
                .line_height(px(14.)),
            &self.handoff_focus,
            false,
        )
        .on_click(cx.listener(move |this, _, window, cx| this.go_on(on_click.clone(), window, cx)));
        h_flex()
            .w_full()
            .mb(px(10.))
            .gap(px(16.))
            .items_center()
            .justify_between()
            .px(px(16.))
            .py(px(12.))
            .rounded(px(12.))
            .border_1()
            .border_color(p.rule2)
            .bg(p.raised)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(14.))
                    .line_height(relative(1.4))
                    .text_color(p.ink)
                    .child(handoff.words),
            )
            .child(button)
    }

    /// Drops the open-exam card's focus handle and auto-focus state, returning whether it
    /// held focus.
    pub(super) fn drop_exam_focus(&mut self, window: &Window) -> bool {
        self.exam_card_auto = None;
        self.exam_card_focus
            .take()
            .is_some_and(|handle| handle.is_focused(window))
    }

    /// Drops any blocked-terminal focus handles other than `keep`, returning whether one
    /// of the dropped handles held focus.
    fn prune_blocked_focus(&mut self, keep: Option<&str>, window: &Window) -> bool {
        if keep.is_none() {
            self.blocked_auto = None;
        }
        let stale: Vec<String> = self
            .blocked_focus
            .keys()
            .filter(|id| Some(id.as_str()) != keep)
            .cloned()
            .collect();
        let mut was_focused = false;
        for id in stale {
            if let Some(handle) = self.blocked_focus.remove(&id)
                && handle.is_focused(window)
            {
                was_focused = true;
            }
        }
        was_focused
    }

    /// The reply box under the thread, with whom it writes to above it and what came of
    /// the last send and the last Start below it. While a run the learner was with has
    /// closed, the hand-off stands in its place, over the box only when the box holds
    /// words or files written for that run.
    pub(super) fn reply_box_view(
        &mut self,
        recipient: &Recipient,
        measure: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(handoff) = self.handoff() {
            let _ = self.drop_exam_focus(window);
            let _ = self.prune_blocked_focus(None, window);
            let panel = self.handoff_view(handoff, window, cx);
            let draft = self.has_draft(Which::Thread, cx);
            let frame = |inner: Div| {
                h_flex()
                    .flex_none()
                    .w_full()
                    .justify_center()
                    .px(px(24.))
                    .pb(px(16.))
                    .pt(px(8.))
                    .child(inner.w(measure).font_family(SANS))
            };
            if !draft {
                return frame(v_flex().child(panel));
            }
            let reply = self.reply_box_inner(recipient, measure, window, cx);
            return frame(v_flex().child(panel).child(reply));
        }
        let open_room = model::room(self.views()).filter(|_| self.room().is_none());
        let stepped_out = model::stepped_out(open_room.as_ref(), self.place.exam.as_ref());
        let has_exam_row = self.rows.iter().any(|r| matches!(r, Row::Exam { .. }));
        let covered = self.layers(window, cx).any_covering();
        let exam_focus = open_room.as_ref().filter(|_| has_exam_row).map(|room| {
            let key = (room.examiner.id.clone(), room.examiner.run, stepped_out);
            let focus = self
                .exam_card_focus
                .get_or_insert_with(|| controls::tab_handle(cx))
                .clone();
            (key, focus)
        });
        let lost_exam = exam_focus.is_none() && self.drop_exam_focus(window);
        let exam_in_view = model::exam_card_in_view(
            has_exam_row,
            self.exam_card_visible.get(),
            scrolled_up(self.scroller.read(cx)),
        );
        let exam_state = self.row_focus_state(
            exam_focus
                .as_ref()
                .map(|(key, focus)| (self.exam_card_auto.as_ref() != Some(key), focus)),
            covered,
            exam_in_view,
            lost_exam,
            window,
            cx,
        );
        match Row::auto_focus(exam_state) {
            RowFocus::Focus => {
                if let Some((key, focus)) = exam_focus {
                    self.exam_card_auto = Some(key);
                    controls::give_focus(&focus, window, cx);
                }
            }
            RowFocus::RestoreBox => self.focus_reply_box(window, cx),
            RowFocus::Keep => {}
        }
        let inner = self.reply_box_inner(recipient, measure, window, cx);
        h_flex()
            .flex_none()
            .w_full()
            .justify_center()
            .px(px(24.))
            .pb(px(16.))
            .pt(px(8.))
            .child(inner)
    }

    /// Builds `RowFocusState` in one place for every thread row that may claim focus.
    fn row_focus_state(
        &self,
        target: Option<(bool, &FocusHandle)>,
        covered: bool,
        in_view: bool,
        lost_focus: bool,
        window: &Window,
        cx: &App,
    ) -> RowFocusState {
        let Some((first, focus)) = target else {
            return RowFocusState {
                present: false,
                covered,
                lost_focus,
                ..RowFocusState::default()
            };
        };
        let reply_handle = self.reply_box.read(cx).focus_handle(cx);
        RowFocusState {
            present: true,
            first,
            covered,
            typing: self.has_draft(Which::Thread, cx),
            elsewhere: self.page_focus.contains_focused(window, cx)
                && window
                    .focused(cx)
                    .is_some_and(|focused| focused != reply_handle && focused != *focus),
            in_view,
            focused: focus.is_focused(window),
            lost_focus: false,
        }
    }

    /// The box itself: whom it writes to, its files, its field and its notices.
    fn reply_box_inner(
        &mut self,
        recipient: &Recipient,
        measure: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = Palette::get(cx);
        let examining = model::room(self.views()).map(|room| room.examiner.id);
        let question =
            model::answers(recipient, examining.as_deref(), !self.appealing.is_empty()).is_some();
        let working = recipient.session().is_some_and(Session::working);
        let empty = !self.has_draft(Which::Thread, cx);
        let blocked_session = recipient.session().filter(|s| s.blocked());
        let blocked = blocked_session.is_some();
        let blocked_keep = blocked_session
            .filter(|session| {
                self.terminals.get(&session.id) != Some(&model::Terminal::Asking)
                    && self.rows.iter().any(|row| {
                        matches!(
                            row,
                            Row::Blocked {
                                blocked,
                                full: true
                            } if blocked.id == session.id
                        )
                    })
            })
            .map(|session| session.id.as_str());
        let lost_blocked = self.prune_blocked_focus(blocked_keep, window);
        let covered = self.layers(window, cx).any_covering();
        let blocked_target = blocked_session
            .filter(|_| blocked_keep.is_some())
            .map(|session| {
                let focus = self
                    .blocked_focus
                    .entry(session.id.clone())
                    .or_insert_with(|| controls::tab_handle(cx))
                    .clone();
                ((session.id.clone(), session.run), focus)
            });
        let blocked_state = self.row_focus_state(
            blocked_target
                .as_ref()
                .map(|(run, focus)| (self.blocked_auto.as_ref() != Some(run), focus)),
            covered,
            !scrolled_up(self.scroller.read(cx)),
            !blocked && lost_blocked,
            window,
            cx,
        );
        match Row::auto_focus(blocked_state) {
            RowFocus::Focus => {
                if let Some((run, focus)) = blocked_target {
                    self.blocked_auto = Some(run);
                    controls::give_focus(&focus, window, cx);
                }
            }
            RowFocus::RestoreBox => self.focus_reply_box(window, cx),
            RowFocus::Keep => {}
        }
        let gate = self.box_gate(Which::Thread, window, cx);
        let starting = gate.starting;
        let locked = gate.mode() == model::BoxMode::Locked;
        let question_active = question && !blocked && !starting && !locked;
        let wanted = if starting {
            send::STARTING
        } else if blocked {
            BLOCKED_PLACEHOLDER
        } else {
            send::placeholder(recipient, working, question)
        };
        if self.reply_placeholder != wanted {
            self.reply_placeholder = wanted;
            self.reply_box
                .update(cx, |state, cx| state.set_placeholder(wanted, window, cx));
        }
        let scrolled_up = scrolled_up(self.scroller.read(cx));
        let fresh = self.reading_back(cx);
        let subject = model::twin_subject(recipient, self.sessions(), self.today.value.as_ref());
        let (who, state) = model::to_line(recipient, question, fresh, subject.as_deref());
        let to = h_flex()
            .mb(px(8.))
            .gap(px(8.))
            .items_center()
            .text_size(px(13.))
            .line_height(px(13.))
            .text_color(p.muted)
            // While a start is on its way the box writes to whoever starts, so it names
            // nobody yet.
            .when(starting, |el| el.child("Starting…"))
            .when(!starting, |el| {
                el.when(question_active, |el| {
                    el.child(div().size(px(7.)).rounded_full().bg(p.accent))
                })
                .child("To")
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(if blocked { p.muted } else { p.ink })
                        .child(who),
                )
                .when_some(state, |el, state| el.child(format!("· {state}")))
            })
            .when(scrolled_up, |el| {
                el.child(div().flex_1()).child(
                    controls::text_link("jump-to-latest", "Jump to latest ↓", false, p).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.scroller
                                .update(cx, |state, cx| state.scroll_to_end(cx))
                        }),
                    ),
                )
            });
        let tray = self.tray(Which::Thread, "thread-files", cx);
        let send_disabled = !gate.can_send(empty);
        let attach_disabled = !gate.can_attach();
        let send = controls::primary_button_on(
            "send",
            if locked { "Sending…" } else { "Send" },
            send_disabled,
            p.raised,
            p,
        )
        .h(px(files::CONTROL))
        .flex()
        .items_center()
        .pt(px(files::LABEL_DROP))
        .when(!send_disabled, |el| {
            el.on_click(cx.listener(|this, _, window, cx| this.send(window, cx)))
        });
        let focused = self.reply_focused && !locked;
        let focus_border = if question_active { p.accent } else { p.ink2 };
        let halo = if question_active {
            p.accent_soft
        } else {
            p.ink2.opacity(0.12)
        };
        let field = controls::input_frame(
            h_flex()
                .items_end()
                .gap(px(10.))
                .min_h(px(52.))
                .pl(px(if tray.is_some() { 12. } else { 16. }))
                .pr(px(12.))
                .py(px(10.))
                .rounded(px(12.))
                .bg(p.raised),
            focused,
            if question_active { p.accent } else { p.rule2 },
            focus_border,
            halo,
        )
        .children(tray.as_ref().map(|tray| {
            files::beside_line(
                files::attach_button(tray, files::Look::reply(p), attach_disabled),
                1.,
            )
        }))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .pb(px(1.))
                .text_size(px(15.5))
                .text_color(if locked { p.muted } else { p.ink })
                .child(
                    Textarea::new(&self.reply_box)
                        .appearance(false)
                        .disabled(locked),
                ),
        )
        .child(files::beside_line(send, 1.));
        let chips = tray.as_ref().and_then(|tray| {
            files::chips(tray, locked, files::ChipLook::paper(p).without_refused())
        });
        let field = match &tray {
            Some(tray) if !attach_disabled => {
                files::takes_drops(field, tray, p.accent, p.accent_soft)
            }
            _ => field,
        };
        let mut notices = self.notice_text(&[Which::Thread], true);
        if let Some(why) = tray.as_ref().and_then(|tray| tray.draft.refused.as_ref()) {
            notices.push(format!("Not attached: {why}"));
        }
        let appeal_note = (notices.is_empty() && !starting && !blocked && !gate.closed)
            .then(|| model::Results::appeal_drafted(self.appealing.len(), recipient.role()))
            .flatten();
        v_flex()
            .w(measure)
            .font_family(SANS)
            .child(to)
            .children(chips)
            .child(field)
            .children(notices.into_iter().map(|notice| {
                h_flex()
                    .mt(px(8.))
                    .gap(px(8.))
                    .items_start()
                    .px(px(12.))
                    .py(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.accent.opacity(0.4))
                    .bg(p.accent_soft)
                    .text_size(px(13.))
                    .line_height(relative(1.4))
                    .text_color(p.ink)
                    .child(
                        div()
                            .flex_none()
                            .mt(px(6.))
                            .size(px(7.))
                            .rounded_full()
                            .bg(p.accent),
                    )
                    .child(div().flex_1().min_w_0().child(notice))
            }))
            .when_some(appeal_note, |el, note| {
                el.child(
                    div()
                        .mt(px(8.))
                        .px(px(12.))
                        .py(px(8.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(p.rule2)
                        .bg(p.sunk)
                        .text_size(px(13.))
                        .line_height(relative(1.4))
                        .text_color(p.ink)
                        .child(note),
                )
            })
            .child(enter_hint(
                gate.shows_send_hint(self.reply_focused)
                    .then_some(ENTER_SENDS),
                p,
            ))
    }

    /// The thread's rows, with the cards' buttons and the chapters' toggles.
    pub(super) fn list(
        &self,
        measure: Pixels,
        wide: Pixels,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let rows = self.rows.clone();
        let entity = cx.entity();
        let now = Local::now();
        let starting = self.place.starting;
        let appeal_entity = cx.entity();
        let on_appeal: OnAppeal = Rc::new(move |draft, window, cx| {
            appeal_entity.update(cx, |this, cx| this.appeal(draft, window, cx))
        });
        let toggle_entity = cx.entity();
        let on_toggle: controls::OnKey =
            Rc::new(move |key, _, cx| toggle_entity.update(cx, |this, cx| this.toggle(key, cx)));
        let shelf = self.shelf(cx);
        let terminals = self.terminals_view(cx);
        let sessions = self.sessions().to_vec();
        let covered_send = Row::covered_by_notice(&self.rows, self.shown_thread_send_notice());
        let blocked_focus = self.blocked_focus.clone();
        let exam_focus = self.exam_card_focus.clone();
        let open_room = model::room(self.views()).filter(|_| self.room().is_none());
        let stepped_out = model::stepped_out(open_room.as_ref(), self.place.exam.as_ref());
        let exam_label = open_room.as_ref().map_or_else(
            || model::exam_label(stepped_out),
            |r| r.kind.enter_label(stepped_out),
        );
        let list_bounds = self.list_bounds.clone();
        let exam_card_seen = self.exam_card_seen.clone();
        let scroller = MessageScroller::new(
            "thread",
            self.scroller.clone(),
            move |index, _window, cx| {
                let Some(row) = rows.get(index) else {
                    return div().into_any_element();
                };
                let continues = Row::continues(index.checked_sub(1).and_then(|i| rows.get(i)), row);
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
                    Row::Results(_) => Some(None),
                    _ => None,
                };
                let card = next.map(|next| {
                    let entity = entity.clone();
                    let args = next.and_then(|n| n.step.start.clone());
                    Card {
                        starting,
                        on_start: Box::new(move |_, window, cx| {
                            if let Some(args) = args.clone() {
                                entity.update(cx, |this, cx| {
                                    let takes = this.takes_along(window, cx);
                                    this.start_step(args, takes, window, cx)
                                });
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
                    let focus = blocked_focus.get(&blocked.id);
                    return thread::blocked_row(blocked, &terminals, focus, &frame);
                }
                if let Row::Exam {
                    head,
                    status,
                    blocked,
                } = row
                {
                    let entity = entity.clone();
                    let on_enter =
                        Box::new(move |_: &ClickEvent, _window: &mut Window, cx: &mut App| {
                            entity.update(cx, |this, cx| {
                                this.notices.sent = None;
                                this.go(Event::EnterRoom, cx);
                            });
                        });
                    return TrackExamCard {
                        list_bounds: list_bounds.clone(),
                        seen: exam_card_seen.clone(),
                        inner: thread::exam_card(
                            &head.what,
                            status,
                            exam_label,
                            *blocked,
                            exam_focus.as_ref(),
                            on_enter,
                            &frame,
                        ),
                    }
                    .into_any_element();
                }
                let look = RowLook {
                    quiet_note: matches!(
                        row,
                        Row::Message(m) if covered_send.as_deref() == Some(m.id.as_str())
                    ),
                    quiet_question: matches!(
                        row,
                        Row::Message(m) if Blocked::message_blocked(&sessions, m)
                    ),
                };
                thread::row(row, &frame, look, card, &on_toggle)
            },
        )
        .jump_button(false)
        .with_list_style(StyleRefinement::default().pt(px(4.)).pb(px(22.)))
        .with_row_style(StyleRefinement::default().px(px(0.)).pb(px(0.)))
        .size_full();
        TrackListBounds {
            list_bounds: self.list_bounds.clone(),
            seen: self.exam_card_seen.clone(),
            visible: self.exam_card_visible.clone(),
            inner: scroller.into_any_element(),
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
        self.focus_check = true;
        self.rebuild(cx);
    }

    /// Reaches the thread one day further back, and reads more past runs if the last read
    /// may not hold that day's.
    fn show_earlier(&mut self, cx: &mut Context<Self>) {
        if self.days_back >= self.most_days_back {
            return;
        }
        self.days_back += 1;
        self.focus_check = true;
        self.rebuild(cx);
        if self.more_past_runs() {
            self.refresh(cx);
        }
    }

    /// Scrolls the thread list by one page up or down.
    pub(super) fn scroll_thread_page(
        &mut self,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.scroller.update(cx, |state, cx| {
            let count = state.item_count();
            if count == 0 {
                return;
            }
            let top = state.logical_scroll_top();
            if down {
                if !state.is_scrolled_up() || top.item_ix + 2 >= count {
                    state.scroll_to_end(cx);
                } else {
                    state.scroll_to_offset(
                        ListOffset {
                            item_ix: (top.item_ix + 2).min(count - 1),
                            offset_in_item: px(0.),
                        },
                        cx,
                    );
                }
            } else if top.offset_in_item > px(controls::PAGE_STEP) {
                state.scroll_to_offset(
                    ListOffset {
                        item_ix: top.item_ix.min(count - 1),
                        offset_in_item: top.offset_in_item - px(controls::PAGE_STEP),
                    },
                    cx,
                );
            } else if top.offset_in_item > px(40.) {
                state.scroll_to_offset(
                    ListOffset {
                        item_ix: top.item_ix.min(count - 1),
                        offset_in_item: px(0.),
                    },
                    cx,
                );
            } else {
                let target = top.item_ix.min(count - 1).saturating_sub(2);
                state.scroll_to_offset(
                    ListOffset {
                        item_ix: target,
                        offset_in_item: px(0.),
                    },
                    cx,
                );
            }
        });
        window.refresh();
    }

    /// Shows the next earlier day once the learner has scrolled up to its row.
    pub(super) fn reach_back(&mut self, cx: &mut Context<Self>) {
        let state = self.scroller.read(cx);
        let top = state.logical_scroll_top().item_ix;
        if top == 0 && scrolled_up(state) && matches!(self.rows.first(), Some(Row::Earlier(_))) {
            self.show_earlier(cx);
        }
    }

    /// Shows the thread and lands it: at the end, its newest message above the box, or
    /// at a done examined step's results card when `results_of` names its chapter.
    pub(super) fn land(&mut self, results_of: Option<&str>, cx: &mut Context<Self>) {
        let landing = model::landing(&self.rows, results_of);
        self.land_at(landing, cx);
    }

    pub(super) fn land_at(&mut self, landing: Landing, cx: &mut Context<Self>) {
        self.relayout = true;
        self.exam_card_visible.set(None);
        self.scroller.update(cx, |state, cx| match landing {
            Landing::End => state.scroll_to_end(cx),
            Landing::Row(index) => {
                state.scroll_to_item(index, cx);
            }
        });
        cx.notify();
    }

    /// Opens a done examined step's chapter at its results card, reaching back to its day.
    pub(super) fn open_chapter(&mut self, key: &str, cx: &mut Context<Self>) {
        self.show_chapter(key, cx);
        self.land(Some(key), cx);
    }

    /// Shows the thread with the closed chapter `key` names unfolded, reaching back to
    /// its day.
    pub(super) fn show_chapter(&mut self, key: &str, cx: &mut Context<Self>) {
        self.enter_thread();
        self.go(Event::Chapter(key.to_string()), cx);
        let days = model::days_to(self.views(), key, Local::now()).unwrap_or(0);
        if days > self.days_back {
            self.days_back = days;
            self.rebuild(cx);
            if self.more_past_runs() {
                self.refresh(cx);
            }
        }
        let shut = self
            .rows
            .iter()
            .any(|row| matches!(row, Row::Chapter(h) | Row::Struck(h) if h.key == key && !h.open));
        if shut {
            self.toggle(key, cx);
        }
    }

    /// Opens a chapter whose exam has just ended at its results card, unfolding it if the
    /// box's chapter is another's.
    pub(super) fn open_at_results(&mut self, key: &str, cx: &mut Context<Self>) {
        let shut = self
            .rows
            .iter()
            .any(|row| matches!(row, Row::Chapter(h) if h.key == key && !h.open));
        if shut {
            self.toggle(key, cx);
        }
        self.land(Some(key), cx);
    }
}

/// Measures the thread list viewport and updates whether `Row::Exam` intersected it this frame.
struct TrackListBounds {
    list_bounds: Rc<Cell<Bounds<Pixels>>>,
    seen: Rc<Cell<bool>>,
    visible: Rc<Cell<Option<bool>>>,
    inner: AnyElement,
}

impl Element for TrackListBounds {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.list_bounds.set(bounds);
        self.seen.set(false);
        self.inner.prepaint(window, cx);
        let now_visible = Some(self.seen.get());
        if self.visible.get() != now_visible {
            self.visible.set(now_visible);
            window.refresh();
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}

/// Marks `seen` when the rendered exam card intersects the thread list viewport.
struct TrackExamCard {
    list_bounds: Rc<Cell<Bounds<Pixels>>>,
    seen: Rc<Cell<bool>>,
    inner: AnyElement,
}

impl Element for TrackExamCard {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.inner.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.prepaint(window, cx);
        let view = self.list_bounds.get();
        if bounds.bottom() > view.top() && bounds.top() < view.bottom() {
            self.seen.set(true);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner.paint(window, cx);
    }
}
