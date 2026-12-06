//! Settings: the open vault's folder, opening another, its agents, the theme and
//! notifications.

use std::path::PathBuf;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::model;
use crate::opsi::Opsi;
use crate::setup::{self, Choices};
use crate::theme::{Callouts, Choice, MONO, Palette};
use crate::thread::OnClick;
use crate::views::Config;

use super::agents::AgentsForm;
use super::{SETTINGS_PICKER_ERROR, failure, heading, hint, host_line, one_folder};

fn section(text: &str, p: Palette) -> Div {
    div()
        .mt(px(26.))
        .mb(px(8.))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.to_string())
}

/// Where the learner asked to go while Settings has unsaved agent changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LeaveTo {
    Back,
    Home,
    Thread,
    ExamRoom,
    AskDean,
    AnotherFolder(PathBuf),
    CloseWindow,
}

/// What the Settings page asks of the window around it.
pub enum SettingsEvent {
    /// The learner picked another folder: open the vault there, readied, or, with false,
    /// set one up there.
    OpenAnother(PathBuf, bool),
}

/// The open study folder's settings: its folder, its agents through `opsi config`, and
/// in-app messages. The theme is drawn by the window, which owns it.
pub struct Settings {
    opsi: Opsi,
    config: Option<Result<Config, String>>,
    form: Entity<AgentsForm>,
    busy: bool,
    error: Option<String>,
    folder_error: Option<String>,
    /// What was last saved; "Saved." shows while the form still holds it.
    saved: Option<Choices>,
    /// The destination waiting for confirmation while agent edits are unsaved.
    pending_leave: Option<LeaveTo>,
    leave_before: Option<FocusHandle>,
    prompt_trap_focus: FocusHandle,
    stay_focus: FocusHandle,
    discard_focus: FocusHandle,
    first_focus: FocusHandle,
    scroll: ScrollHandle,
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Settings {
    pub fn new(opsi: Opsi, window: &mut Window, cx: &mut Context<Self>) -> Settings {
        let settings = Settings {
            opsi,
            config: None,
            form: cx.new(|cx| AgentsForm::new(window, cx)),
            busy: false,
            error: None,
            folder_error: None,
            saved: None,
            pending_leave: None,
            leave_before: None,
            prompt_trap_focus: cx.focus_handle(),
            stay_focus: controls::tab_handle(cx),
            discard_focus: controls::tab_handle(cx),
            first_focus: controls::tab_handle(cx),
            scroll: ScrollHandle::new(),
        };
        cx.observe(&settings.form, |_, _, cx| cx.notify()).detach();
        settings.read(true, window, cx);
        settings
    }

    pub fn scroll(&self) -> ScrollHandle {
        self.scroll.clone()
    }

    /// Whether the agents form currently holds unsaved changes against what was loaded.
    pub fn has_unsaved_changes(&self, cx: &App) -> bool {
        let Some(Ok(config)) = &self.config else {
            return false;
        };
        let Some(now) = setup::current(config) else {
            return false;
        };
        let baseline = setup::initial_baseline(config, &now);
        let form = self.form.read(cx).choices(cx);
        setup::has_unsaved_changes(&baseline, form.as_ref().map_err(String::as_str))
    }

    pub fn pending_leave(&self) -> Option<&LeaveTo> {
        self.pending_leave.as_ref()
    }

    pub fn ask_to_leave(&mut self, to: LeaveTo, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_leave.is_none() {
            let focused = window.focused(cx);
            self.leave_before = focused.filter(|handle| {
                *handle != self.stay_focus
                    && *handle != self.discard_focus
                    && *handle != self.prompt_trap_focus
            });
        }
        self.pending_leave = Some(to);
        controls::focus_layer(Some(&self.stay_focus), &self.prompt_trap_focus, window, cx);
        cx.notify();
    }

    pub fn cancel_leave(&mut self, cx: &mut Context<Self>) -> Option<FocusHandle> {
        let before = self.leave_before.take();
        if self.pending_leave.take().is_some() {
            cx.notify();
        }
        before
    }

    pub fn confirm_leave(&mut self, cx: &mut Context<Self>) -> Option<LeaveTo> {
        self.leave_before = None;
        let target = self.pending_leave.take();
        if target.is_some() {
            cx.notify();
        }
        target
    }

    pub fn prompt_trap_focus(&self) -> &FocusHandle {
        &self.prompt_trap_focus
    }

    pub fn stay_focus(&self) -> &FocusHandle {
        &self.stay_focus
    }

    pub fn discard_focus(&self) -> &FocusHandle {
        &self.discard_focus
    }

    pub fn first_focus(&self) -> &FocusHandle {
        &self.first_focus
    }

    /// Reads the vault's settings; with `form`, shows them in the form too, which
    /// otherwise keeps what the learner has chosen.
    fn read(&self, form: bool, window: &mut Window, cx: &mut Context<Self>) {
        let opsi = self.opsi.clone();
        cx.spawn_in(window, async move |this, cx| {
            let config = cx
                .background_executor()
                .spawn(async move { opsi.config() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match config {
                    Ok(config) => {
                        if let Some(choices) = setup::current(&config).filter(|_| form) {
                            this.form.update(cx, |form, cx| {
                                form.load(&config, &choices, window, cx);
                                cx.notify();
                            });
                        }
                        this.config = Some(Ok(config));
                    }
                    Err(error) => this.config = Some(Err(format!("{error:#}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Sends what changed to `opsi config`, then reads the vault's settings again.
    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(Ok(config)) = &self.config else {
            return;
        };
        let Some(now) = setup::current(config) else {
            return;
        };
        let wanted = match self.form.update(cx, |form, cx| form.validate(cx)) {
            Ok(wanted) => wanted,
            Err(why) => {
                self.error = Some(why);
                cx.notify();
                return;
            }
        };
        let changes = setup::changes(&now, &wanted);
        self.error = None;
        if changes.is_empty() {
            self.saved = Some(wanted);
            cx.notify();
            return;
        }
        self.busy = true;
        self.saved = None;
        cx.notify();
        let opsi = self.opsi.clone();
        let wanted = Some(wanted);
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    for args in changes {
                        opsi.configure(&args)?;
                    }
                    anyhow::Ok(())
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        this.saved = wanted;
                        this.read(true, window, cx);
                    }
                    // Some changes may be written before the one that failed: read what
                    // the study folder holds now, and keep the learner's choices.
                    Err(error) => {
                        eprintln!("saving settings failed: {error:#}");
                        this.error = Some(setup::save_failure_message(&format!("{error:#}")));
                        this.read(false, window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn turn_channel_on(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        let opsi = self.opsi.clone();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { opsi.channel_on() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                if let Err(error) = result {
                    eprintln!("turning in-app messages on failed: {error:#}");
                    this.error = Some(setup::channel_failure_message(&format!("{error:#}")));
                }
                this.read(false, window, cx);
            });
        })
        .detach();
    }

    /// Asks to confirm before touching `dir` when agent edits are unsaved; otherwise
    /// readies and opens `dir` at once.
    fn open_folder(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.has_unsaved_changes(cx) {
            self.ask_to_leave(LeaveTo::AnotherFolder(dir), window, cx);
            return;
        }
        self.ready_and_open_folder(dir, window, cx);
    }

    /// Readies the study folder in `dir`, if it is one, away from the window, then asks
    /// for it to open; another folder goes to first open.
    pub fn ready_and_open_folder(
        &mut self,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A save that started while the picker was open finishes first.
        if self.busy {
            return;
        }
        self.busy = true;
        self.folder_error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let looked = dir.clone();
            let ready = cx
                .background_executor()
                .spawn(
                    async move { setup::is_vault(&looked).then(|| setup::ready_to_open(&looked)) },
                )
                .await;
            let _ = this.update_in(cx, |this, _, cx| {
                this.busy = false;
                match ready {
                    Some(Ok(())) => cx.emit(SettingsEvent::OpenAnother(dir, true)),
                    Some(Err(error)) => {
                        eprintln!("opening study folder failed: {error:#}");
                        this.folder_error =
                            Some(setup::open_folder_failure_message(&format!("{error:#}")));
                    }
                    None => cx.emit(SettingsEvent::OpenAnother(dir, false)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn open_another(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let picked = cx.prompt_for_paths(one_folder());
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.open_folder(path, window, cx);
                        }
                    }
                    Ok(Ok(None)) | Err(_) => {}
                    Ok(Err(error)) => {
                        eprintln!("folder picker failed: {error:#}");
                        this.folder_error = Some(SETTINGS_PICKER_ERROR.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let dark = Palette::is_dark(cx);
        let folder = self
            .opsi
            .vault()
            .map(|vault| setup::shown(vault, &setup::home()))
            .unwrap_or_default();
        let dirty = !self.busy && self.has_unsaved_changes(cx);
        let agents = match &self.config {
            None => v_flex().child(hint("Reading settings…", p)),
            Some(Err(error)) => v_flex().child(failure(error, dark, p)),
            Some(Ok(config)) => {
                let channel = match config.channel {
                    Some(false) => h_flex()
                        .mt(px(16.))
                        .gap(px(12.))
                        .items_center()
                        .child(div().flex_1().min_w_0().child(hint(
                            "In-app messages are off, so this app cannot show lessons or send your answers.",
                            p,
                        )))
                        .child(
                            controls::quiet_button("channel-on", "Turn them on", p).on_click(
                                cx.listener(|this, _, window, cx| this.turn_channel_on(window, cx)),
                            ),
                        ),
                    _ => h_flex().mt(px(16.)).child(hint(
                        "In-app messages are on: lessons and exams show here without a terminal.",
                        p,
                    )),
                };
                v_flex()
                    .child(self.form.clone())
                    .children(host_line(&config.host, dark, p))
                    .children(
                        setup::warnings(config)
                            .into_iter()
                            .map(|line| failure(&line, dark, p)),
                    )
                    .child(channel)
                    .children(self.error.as_deref().map(|error| failure(error, dark, p)))
                    .child(
                        h_flex()
                            .mt(px(18.))
                            .gap(px(12.))
                            .items_center()
                            .child(div().flex_1())
                            .when(dirty, |el| {
                                el.child(
                                    div()
                                        .px(px(9.))
                                        .py(px(4.))
                                        .rounded(px(6.))
                                        .bg(p.callouts.warning.opacity(Callouts::tint(dark)))
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.callouts.warning)
                                        .child("Unsaved changes"),
                                )
                            })
                            .when(
                                !dirty
                                    && !self.busy
                                    && self.saved.is_some()
                                    && self.form.read(cx).choices(cx).ok() == self.saved,
                                |el| el.child(hint("Saved.", p)),
                            )
                            .child(
                                controls::primary_button(
                                    "save-agents",
                                    if self.busy { "Saving…" } else { "Save" },
                                    self.busy,
                                    p,
                                )
                                .when(!self.busy, |el| {
                                    el.on_click(
                                        cx.listener(|this, _, window, cx| this.save(window, cx)),
                                    )
                                }),
                            ),
                    )
            }
        };
        v_flex()
            .child(heading("Settings", p))
            .child(section("Your study folder", p))
            .child(
                h_flex()
                    .gap(px(12.))
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .text_color(p.ink2)
                            .child(folder),
                    )
                    .child(
                        controls::with_focus(
                            controls::quiet_button("open-another", "Open another study folder…", p),
                            &self.first_focus,
                            false,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.open_another(window, cx))),
                    ),
            )
            .children(
                self.folder_error
                    .as_deref()
                    .map(|error| failure(error, dark, p)),
            )
            .child(section("Agents", p))
            .child(agents)
    }
}

/// Sets the theme to one choice.
pub type OnTheme = std::rc::Rc<dyn Fn(Choice, &mut Window, &mut App)>;

/// The theme's three choices, for the Settings page.
pub fn theme_choices(now: Choice, on_choose: OnTheme, p: Palette) -> Div {
    let choices = [
        (Choice::System, "As the system"),
        (Choice::Light, "Light"),
        (Choice::Dark, "Dark"),
    ];
    v_flex()
        .child(section("Theme", p))
        .child(
            h_flex()
                .gap(px(6.))
                .children(choices.into_iter().map(|(choice, label)| {
                    let on_choose = on_choose.clone();
                    controls::choice_chip(
                        SharedString::from(format!("theme-{label}")),
                        label,
                        choice == now,
                        false,
                        p,
                    )
                    .on_click(move |_, window, cx| on_choose(choice, window, cx))
                })),
        )
}

/// Turns notifications on or off.
pub type OnNotifications = std::rc::Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// Whether the app notifies when a session starts to wait for the learner, while its
/// window is not the one in use.
pub fn notification_choice(on: bool, on_set: OnNotifications, p: Palette) -> Div {
    v_flex()
        .mt(px(8.))
        .child(section("Notifications", p))
        .child(
            div()
                .mb(px(8.))
                .text_size(px(13.))
                .text_color(p.ink2)
                .child(
                    "When a lesson, exam or the dean waits for your answer or needs you in its \
                     terminal, and this window is not the one you are using.",
                ),
        )
        .child(
            h_flex()
                .gap(px(6.))
                .children(
                    [(true, "On"), (false, "Off")]
                        .into_iter()
                        .map(|(value, label)| {
                            let on_set = on_set.clone();
                            controls::choice_chip(
                                SharedString::from(format!("notifications-{label}")),
                                label,
                                value == on,
                                false,
                                p,
                            )
                            .on_click(move |_, window, cx| on_set(value, window, cx))
                        }),
                ),
        )
}

/// The keyboard shortcuts the app binds, read from `model::SHORTCUTS`.
pub fn shortcuts_section(p: Palette) -> Div {
    v_flex()
        .mt(px(8.))
        .child(section("Keyboard shortcuts", p))
        .child(div().mb(px(10.)).child(hint(
            "Navigation and theme shortcuts are inactive inside the exam room and while a picture or a confirmation is open.",
            p,
        )))
        .child(
            v_flex()
                .border_t_1()
                .border_color(p.rule)
                .children(model::SHORTCUTS.iter().map(|shortcut| {
                    h_flex()
                        .items_center()
                        .justify_between()
                        .gap(px(16.))
                        .py(px(8.))
                        .border_b_1()
                        .border_color(p.rule)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    div()
                                        .text_size(px(13.5))
                                        .text_color(p.ink2)
                                        .child(shortcut.action),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.))
                                        .text_color(p.muted)
                                        .child(shortcut.scope),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .px(px(8.))
                                .py(px(3.))
                                .rounded(px(5.))
                                .border_1()
                                .border_color(p.rule2)
                                .bg(p.sunk)
                                .font_family(MONO)
                                .text_size(px(12.))
                                .line_height(px(14.))
                                .text_color(p.ink)
                                .child(shortcut.keys),
                        )
                })),
        )
}

/// The confirmation card shown when leaving Settings with unsaved agent edits.
pub fn leave_prompt(
    discard_focus: &FocusHandle,
    stay_focus: &FocusHandle,
    on_stay: OnClick,
    on_discard: OnClick,
    p: Palette,
) -> Div {
    v_flex()
        .w(px(400.))
        .max_w_full()
        .p(px(22.))
        .rounded(px(12.))
        .border_1()
        .border_color(p.rule2)
        .bg(p.raised)
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., 0.28),
            offset: point(px(0.), px(16.)),
            blur_radius: px(40.),
            spread_radius: px(0.),
            inset: false,
        }])
        .child(
            div()
                .text_size(px(17.))
                .line_height(relative(1.3))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.ink)
                .child("Leave without saving?"),
        )
        .child(
            div()
                .mt(px(8.))
                .text_size(px(14.))
                .line_height(relative(1.45))
                .text_color(p.ink2)
                .child("You have unsaved changes to your agents."),
        )
        .child(
            h_flex()
                .mt(px(20.))
                .gap(px(8.))
                .justify_end()
                .child(
                    controls::with_focus(
                        controls::quiet_button("discard-settings", "Discard changes", p),
                        discard_focus,
                        false,
                    )
                    .on_click(on_discard),
                )
                .child(
                    controls::with_focus(
                        controls::primary_button_on(
                            "stay-settings",
                            "Keep editing",
                            false,
                            p.raised,
                            p,
                        ),
                        stay_focus,
                        false,
                    )
                    .on_click(on_stay),
                ),
        )
}
