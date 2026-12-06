//! First open: where the studies live, then which agents run the sessions, and what is
//! sent to opsi to make or ready the vault.

use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::SwitchTheme;
use crate::controls;
use crate::opsi::Opsi;
use crate::setup::{self, Choices, Folder};
use crate::theme::{self, Choice, Palette, SANS};
use crate::views::Config;

use super::agents::AgentsForm;
use super::{FIRST_OPEN_PICKER_ERROR, failure, heading, hint, host_line, one_folder, text_field};

const CHANNEL_LINE: &str = "The app sets up this study folder so it can show lessons and send your answers without a terminal.";

/// What first open does when it is done.
pub enum SetupEvent {
    Open(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Folder,
    Agents,
}

/// First open: where the studies live, then which agents run the sessions.
pub struct Setup {
    step: Step,
    folder: Entity<InputState>,
    config: Option<Result<Config, String>>,
    form: Entity<AgentsForm>,
    busy: bool,
    error: Option<String>,
    theme: Choice,
    focus: FocusHandle,
    scroll: ScrollHandle,
    /// The folder this setup made a vault in before a later step failed: it goes on to
    /// the agents again rather than opening half set up.
    made: Option<PathBuf>,
    /// What the folder typed holds, looked at away from the window.
    seen: Option<(PathBuf, Folder)>,
    /// Last text seen in the folder input, so editing it clears stale errors.
    last_typed: String,
    /// The vault opened last, which is no longer there.
    gone: Option<PathBuf>,
}

impl EventEmitter<SetupEvent> for Setup {}

impl Setup {
    /// First open, with `folder` in the field: the one the learner chose elsewhere, or
    /// the usual one.
    pub fn new(
        folder: Option<PathBuf>,
        gone: Option<PathBuf>,
        theme: Choice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Setup {
        let home = setup::home();
        let shown = setup::shown(
            &folder.unwrap_or_else(|| setup::default_folder(&home)),
            &home,
        );
        let initial_typed = shown.clone();
        let field = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("~/opsimath");
            state.set_value(shown, window, cx);
            state
        });
        let form = cx.new(|cx| AgentsForm::new(window, cx));
        cx.observe(&field, |this: &mut Setup, _, cx| this.look_at_folder(cx))
            .detach();
        cx.subscribe_in(
            &field,
            window,
            |this: &mut Setup, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.next(window, cx),
                InputEvent::Focus | InputEvent::Blur => cx.notify(),
                _ => {}
            },
        )
        .detach();
        let mut setup = Setup {
            step: Step::Folder,
            folder: field,
            config: None,
            form,
            busy: false,
            error: None,
            theme,
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            made: None,
            seen: None,
            last_typed: initial_typed,
            gone,
        };
        setup.read_config(window, cx);
        setup.look_at_folder(cx);
        setup
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.folder.update(cx, |state, cx| state.focus(window, cx));
    }

    fn focus_first_agent(&self, window: &mut Window, cx: &mut Context<Self>) {
        let target = if matches!(self.config, Some(Ok(_))) {
            self.form.read(cx).selected_focus()
        } else {
            self.focus.clone()
        };
        controls::give_focus(&target, window, cx);
    }

    /// Asks opsi, outside any vault, which agents it knows and whether the host is there.
    fn read_config(&self, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let config = cx
                .background_executor()
                .spawn(async move { Opsi::outside().config() })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                match config {
                    Ok(config) => {
                        let first = setup::first_choice(&config);
                        this.form.update(cx, |form, cx| {
                            if let Some(every) = first {
                                let choices = Choices {
                                    every: Some(every),
                                    own: Default::default(),
                                };
                                form.load(&config, &choices, window, cx);
                            }
                            cx.notify();
                        });
                        this.config = Some(Ok(config));
                        if this.step == Step::Agents {
                            this.focus_first_agent(window, cx);
                        }
                    }
                    Err(error) => this.config = Some(Err(format!("{error:#}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn chosen(&self, cx: &App) -> Result<PathBuf, String> {
        setup::typed_folder(&self.folder.read(cx).value(), &setup::home())
    }

    /// Looks at the folder typed, on the background executor, and keeps what it holds
    /// while the field still names it.
    fn look_at_folder(&mut self, cx: &mut Context<Self>) {
        let typed = self.folder.read(cx).value().to_string();
        if typed != self.last_typed {
            self.last_typed = typed;
            self.error = None;
        }
        let Ok(dir) = self.chosen(cx) else {
            self.seen = None;
            cx.notify();
            return;
        };
        if self.seen.as_ref().is_some_and(|(seen, _)| *seen == dir) {
            return;
        }
        cx.spawn(async move |this, cx| {
            let looked = dir.clone();
            let kind = cx
                .background_executor()
                .spawn(async move { setup::folder_kind(&looked) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.chosen(cx).ok() == Some(dir.clone()) {
                    this.seen = Some((dir, kind));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(one_folder());
        cx.spawn_in(window, async move |this, cx| {
            let picked = picked.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match picked {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.into_iter().next() {
                            let shown = setup::shown(&path, &setup::home());
                            this.folder
                                .update(cx, |state, cx| state.set_value(shown, window, cx));
                            this.error = None;
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        eprintln!("folder picker failed: {error:#}");
                        this.error = Some(FIRST_OPEN_PICKER_ERROR.to_string());
                    }
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// From the folder: a vault already there opens, with the channel turned on;
    /// anything else goes on to the agents.
    fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let dir = match self.chosen(cx) {
            Ok(dir) => dir,
            Err(why) => {
                self.error = Some(why);
                cx.notify();
                return;
            }
        };
        self.error = None;
        self.busy = true;
        cx.notify();
        let made = self.made.as_ref() == Some(&dir);
        cx.spawn_in(window, async move |this, cx| {
            let looked = dir.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let kind = setup::folder_kind(&looked);
                    let opened =
                        (kind == Folder::Vault && !made).then(|| setup::ready_to_open(&looked));
                    (kind, opened)
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match outcome {
                    (Folder::File, _) => {
                        this.error = Some(format!(
                            "{} is a file, not a folder. Choose a folder.",
                            setup::shown(&dir, &setup::home())
                        ))
                    }
                    (_, Some(Ok(()))) => cx.emit(SetupEvent::Open(dir)),
                    (_, Some(Err(error))) => this.error = Some(format!("{error:#}")),
                    (_, None) => {
                        this.step = Step::Agents;
                        this.focus_first_agent(window, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Makes the vault with `opsi init` and gives each role its own agent, then opens it.
    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || !matches!(self.config, Some(Ok(_))) {
            return;
        }
        let Ok(dir) = self.chosen(cx) else {
            self.step = Step::Folder;
            cx.notify();
            return;
        };
        let choices = match self.form.update(cx, |form, cx| form.validate(cx)) {
            Ok(choices) => choices,
            Err(why) => {
                self.error = Some(why);
                cx.notify();
                return;
            }
        };
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let made = dir.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let init = Opsi::outside().init(&setup::init_args(&made, &choices));
                    let vault = Opsi::new(made.clone());
                    let left = init
                        .as_ref()
                        .ok()
                        .and_then(|init| setup::current(&init.settings));
                    let result = init
                        .map(|_| setup::finish_steps(left.as_ref(), &choices))
                        .and_then(|steps| steps.iter().try_for_each(|args| vault.configure(args)));
                    (setup::is_vault(&made), result)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                let (made, result) = result;
                match result {
                    Ok(()) => cx.emit(SetupEvent::Open(dir)),
                    Err(error) => {
                        eprintln!("setting up study folder failed: {error:#}");
                        if made {
                            this.made = Some(dir);
                        }
                        this.error = Some(setup::init_failure_message(&format!("{error:#}")));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn switch_theme(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.theme = self.theme.next();
        theme::choose(self.theme, window, cx);
        cx.notify();
    }

    /// The theme in use, which the window carries over to the vault.
    pub fn theme(&self) -> Choice {
        self.theme
    }

    fn folder_step(&self, window: &Window, p: Palette, cx: &mut Context<Self>) -> Div {
        let home = setup::home();
        let dir = self.chosen(cx);
        let seen = match (&dir, &self.seen) {
            (Ok(dir), Some((seen, kind))) if seen == dir => Some(*kind),
            _ => None,
        };
        let file_warning = match (&dir, seen) {
            (Ok(dir), Some(Folder::File)) => Some(format!(
                "{} is a file, not a folder. Choose a folder.",
                setup::shown(dir, &home)
            )),
            _ => None,
        };
        let note = match (&dir, seen) {
            (Err(why), _) => Some(why.clone()),
            (Ok(_), Some(Folder::Vault)) if self.made.as_ref() == dir.as_ref().ok() => {
                Some("Setting up stopped part way here. Continue to finish it.".to_string())
            }
            (Ok(_), Some(Folder::Vault)) => {
                Some("A study folder is already here. It opens as it is.".to_string())
            }
            (Ok(_), Some(Folder::File)) => None,
            (Ok(dir), Some(Folder::Files)) => Some(format!(
                "{} already holds other files. opsimath adds opsimath.toml, AGENTS.md, CLAUDE.md, .gitignore, and a folder for each subject beside them.",
                setup::shown(dir, &home)
            )),
            (Ok(dir), _) => Some(format!(
                "A new study folder is made in {} with opsimath.toml, AGENTS.md, CLAUDE.md, .gitignore, and a folder for each subject.",
                setup::shown(dir, &home)
            )),
        };
        let dark = Palette::is_dark(cx);
        let banner = self.error.as_deref().or(file_warning.as_deref());
        v_flex()
            .children(self.gone.as_ref().map(|gone| {
                failure(
                    &format!(
                        "The study folder you opened last, in {}, is not there any more. Choose where it is now, or make a new one.",
                        setup::shown(gone, &home)
                    ),
                    dark,
                    p,
                )
                .mt(px(0.))
                .mb(px(20.))
            }))
            .child(heading("Where should your studies live?", p))
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(14.5))
                    .line_height(relative(1.5))
                    .text_color(p.ink2)
                    .child("One folder holds your subjects, your record and your notes. You can move it later."),
            )
            .child(
                h_flex()
                    .mt(px(22.))
                    .gap(px(10.))
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(text_field(&self.folder, window, cx, p)),
                    )
                    .child(
                        controls::quiet_button("choose-folder", "Choose a folder…", p)
                            .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
                    ),
            )
            .children(note.map(|note| div().mt(px(8.)).child(hint(&note, p))))
            .children(banner.map(|error| failure(error, dark, p)))
            .child(
                h_flex().mt(px(26.)).child(div().flex_1()).child(
                    controls::primary_button(
                        "next",
                        if self.busy { "Opening…" } else { "Continue" },
                        self.busy,
                        p,
                    )
                    .when(!self.busy, |el| {
                        el.on_click(cx.listener(|this, _, window, cx| this.next(window, cx)))
                    }),
                ),
            )
    }

    fn agents_step(&self, p: Palette, cx: &mut Context<Self>) -> Div {
        let dark = Palette::is_dark(cx);
        let ready = !self.busy && matches!(self.config, Some(Ok(_)));
        let body = match &self.config {
            None => v_flex().child(hint("Checking which agents are installed…", p)),
            Some(Err(error)) => v_flex().child(failure(error, dark, p)),
            Some(Ok(config)) => v_flex()
                .child(self.form.clone())
                .children(host_line(&config.host, dark, p))
                .child(div().mt(px(18.)).child(hint(CHANNEL_LINE, p))),
        };
        let where_ = self
            .chosen(cx)
            .map(|dir| setup::shown(&dir, &setup::home()))
            .unwrap_or_default();
        v_flex()
            .child(heading("Which agent should run your studies?", p))
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(14.5))
                    .line_height(relative(1.5))
                    .text_color(p.ink2)
                    .child(format!(
                        "An agent is an AI coding assistant installed on this computer, run from its command. It runs the dean (plans your studies), the tutor (teaches lessons), and the examiner (grades reviews and exams). Your study folder goes in {where_}."
                    )),
            )
            .child(div().mt(px(20.)).child(body))
            .children(self.error.as_deref().map(|error| failure(error, dark, p)))
            .child(
                h_flex()
                    .mt(px(26.))
                    .gap(px(10.))
                    .child(controls::quiet_button("back", "Back", p).on_click(cx.listener(
                        |this, _, window, cx| {
                            this.step = Step::Folder;
                            this.error = None;
                            this.focus(window, cx);
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1())
                    .child(
                        controls::primary_button(
                            "finish",
                            if self.busy { "Setting up…" } else { "Set up and start" },
                            !ready,
                            p,
                        )
                        .when(ready, |el| {
                            el.on_click(
                                cx.listener(|this, _, window, cx| this.finish(window, cx)),
                            )
                        }),
                    ),
            )
    }
}

impl Render for Setup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let step = match self.step {
            Step::Folder => self.folder_step(window, p, cx),
            Step::Agents => self.agents_step(p, cx),
        };
        let number = match self.step {
            Step::Folder => "Step 1 of 2",
            Step::Agents => "Step 2 of 2",
        };
        let scroll = self.scroll.clone();
        controls::scroll_y(
            self.scroll.clone(),
            div()
                .id("setup")
                .track_focus(&self.focus)
                .size_full()
                .bg(p.paper)
                .text_color(p.ink)
                .font_family(SANS)
                .on_action(
                    cx.listener(|this, _: &SwitchTheme, window, cx| this.switch_theme(window, cx)),
                )
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    if controls::scroll_by_key(&scroll, event, window) {
                        cx.stop_propagation();
                    }
                })
                .overflow_y_scroll()
                .child(
                    v_flex()
                        .w_full()
                        .items_center()
                        .px(px(24.))
                        .py(px(48.))
                        .child(
                            v_flex()
                                .w_full()
                                .max_w(px(620.))
                                .child(
                                    h_flex()
                                        .mb(px(20.))
                                        .gap(px(8.))
                                        .text_size(px(13.))
                                        .text_color(p.muted)
                                        .child(
                                            div()
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(p.ink)
                                                .child("opsimath"),
                                        )
                                        .child("·")
                                        .child(number),
                                )
                                .child(step),
                        ),
                ),
        )
    }
}
