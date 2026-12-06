//! Settings: the open vault's folder, opening another, its agents, the theme and
//! notifications.

use std::path::PathBuf;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::opsi::Opsi;
use crate::setup::{self, Choices};
use crate::theme::{Choice, Palette};
use crate::views::Config;

use super::agents::AgentsForm;
use super::{failure, heading, hint, host_line, one_folder};

fn section(text: &str, p: Palette) -> Div {
    div()
        .mt(px(26.))
        .mb(px(8.))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.to_string())
}

/// What the Settings page asks of the window around it.
pub enum SettingsEvent {
    /// The learner picked another folder: open the vault there, readied, or, with false,
    /// set one up there.
    OpenAnother(PathBuf, bool),
}

/// The open vault's settings: its folder, its agents through `opsi config`, and the
/// learner channel. The theme is drawn by the window, which owns it.
pub struct Settings {
    opsi: Opsi,
    config: Option<Result<Config, String>>,
    form: Entity<AgentsForm>,
    busy: bool,
    error: Option<String>,
    /// What was last saved; "Saved." shows while the form still holds it.
    saved: Option<Choices>,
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
            saved: None,
        };
        cx.observe(&settings.form, |_, _, cx| cx.notify()).detach();
        settings.read(true, window, cx);
        settings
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
        let wanted = match self.form.read(cx).choices(cx) {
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
        let wanted = self.form.read(cx).choices(cx).ok();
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
                    // the vault holds now, and keep the learner's choices.
                    Err(error) => {
                        this.error = Some(format!("{error:#}"));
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
                    this.error = Some(format!("{error:#}"));
                }
                this.read(false, window, cx);
            });
        })
        .detach();
    }

    /// Readies the vault in `dir`, if it is one, away from the window, then asks for it
    /// to open; another folder goes to first open.
    fn open_folder(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        // A save that started while the picker was open finishes first.
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let looked = dir.clone();
            let ready = cx
                .background_executor()
                .spawn(
                    async move { setup::is_vault(&looked).then(|| setup::ready_to_open(&looked)) },
                )
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match ready {
                    Some(Ok(())) => cx.emit(SettingsEvent::OpenAnother(dir, true)),
                    Some(Err(error)) => this.error = Some(format!("{error:#}")),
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
            let _ = this.update(cx, |this, cx| {
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            this.open_folder(path, cx);
                        }
                    }
                    Ok(Ok(None)) | Err(_) => {}
                    Ok(Err(error)) => {
                        this.error = Some(format!("The folder picker could not open: {error:#}"))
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
        let folder = self
            .opsi
            .vault()
            .map(|vault| setup::shown(vault, &setup::home()))
            .unwrap_or_default();
        let agents = match &self.config {
            None => v_flex().child(hint("Reading the vault's settings…", p)),
            Some(Err(error)) => v_flex().child(failure(error, p)),
            Some(Ok(config)) => {
                let channel = match config.channel {
                    Some(false) => h_flex()
                        .mt(px(16.))
                        .gap(px(12.))
                        .items_center()
                        .child(div().flex_1().min_w_0().child(hint(
                            "The learner channel is off, so the app cannot show what sessions say.",
                            p,
                        )))
                        .child(
                            controls::quiet_button("channel-on", "Turn it on", p).on_click(cx.listener(
                                |this, _, window, cx| this.turn_channel_on(window, cx),
                            )),
                        ),
                    _ => h_flex().mt(px(16.)).child(hint(
                        "The learner channel is on: it is how the app shows what sessions say and sends your answers.",
                        p,
                    )),
                };
                v_flex()
                    .child(self.form.clone())
                    .children(host_line(&config.host, p))
                    .children(
                        setup::warnings(config)
                            .into_iter()
                            .map(|line| failure(&line, p)),
                    )
                    .child(channel)
                    .children(self.error.as_deref().map(|error| failure(error, p)))
                    .child(
                        h_flex()
                            .mt(px(18.))
                            .gap(px(12.))
                            .items_center()
                            .child(div().flex_1())
                            .when(
                                !self.busy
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
            .child(section("Your vault", p))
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
                        controls::quiet_button("open-another", "Open another vault…", p).on_click(
                            cx.listener(|this, _, window, cx| this.open_another(window, cx)),
                        ),
                    ),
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
                    "When a session waits for your answer or needs you in its terminal, and \
                     this window is not the one you are using.",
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
