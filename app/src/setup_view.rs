//! Draws first open and Settings: where the studies live, which agents run the
//! sessions, and, in Settings, the open vault's folder and the theme. What they send to
//! opsi is worked out in setup.rs.

use std::path::PathBuf;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::SwitchTheme;
use crate::opsi::Opsi;
use crate::setup::{self, Agent, Choices, Folder, Pick, ROLES};
use crate::theme::{self, Choice, Palette, SANS};
use crate::thread::quiet_button;
use crate::views::{Config, Host, KnownAgent};

/// What a role does, for the learner choosing its agent.
fn role_words(role: &str) -> (&'static str, &'static str) {
    match role {
        "dean" => ("Dean", "plans your days and your subjects"),
        "tutor" => ("Tutor", "teaches your lessons"),
        "examiner" => ("Examiner", "gives reviews and exams"),
        "builder" => ("Builder", "makes lessons and labs, without you"),
        _ => ("Scout", "finds reading, without you"),
    }
}

/// Which agent a row of the form has picked.
#[derive(Debug, Clone, PartialEq)]
enum Picked {
    /// For a role: the agent every role shares.
    Shared,
    Known(String),
    Command,
}

/// One role's own choice.
struct RoleRow {
    role: &'static str,
    picked: Picked,
    model: Entity<InputState>,
    command: Entity<InputState>,
}

/// The agents part of first open and Settings: one agent for every role, and, folded
/// away, an agent or model of its own for any role. The agents come from opsi.
pub struct AgentsForm {
    agents: Vec<KnownAgent>,
    every: Picked,
    model: Entity<InputState>,
    command: Entity<InputState>,
    roles: Vec<RoleRow>,
    open: bool,
}

fn field(placeholder: &str, window: &mut Window, cx: &mut App) -> Entity<InputState> {
    let placeholder = placeholder.to_string();
    cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
}

const COMMAND_HINT: &str = "The whole command, such as my-agent --yes. Put {message} where the first message goes if it takes it through a flag.";

impl AgentsForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> AgentsForm {
        let roles = ROLES
            .iter()
            .map(|role| RoleRow {
                role,
                picked: Picked::Shared,
                model: field("the agent's default", window, cx),
                command: field("my-agent --yes {message}", window, cx),
            })
            .collect();
        let form = AgentsForm {
            agents: Vec::new(),
            every: Picked::Command,
            model: field("the agent's default", window, cx),
            command: field("my-agent --yes {message}", window, cx),
            roles,
            open: false,
        };
        let fields = [&form.model, &form.command]
            .into_iter()
            .chain(form.roles.iter().flat_map(|row| [&row.model, &row.command]));
        for field in fields {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        form
    }

    /// Shows `choices` among the agents `config` knows.
    pub fn load(&mut self, config: &Config, choices: &Choices, window: &mut Window, cx: &mut App) {
        self.agents = config.agents.clone();
        let show = |pick: &Pick,
                    model: &Entity<InputState>,
                    command: &Entity<InputState>,
                    window: &mut Window,
                    cx: &mut App| {
            let (picked, text) = match &pick.agent {
                Agent::Known(name) => (Picked::Known(name.clone()), String::new()),
                Agent::Command(text) => (Picked::Command, text.clone()),
            };
            let chosen = pick.model.clone();
            model.update(cx, |state, cx| state.set_value(chosen, window, cx));
            command.update(cx, |state, cx| state.set_value(text, window, cx));
            picked
        };
        self.every = match &choices.every {
            Some(every) => show(every, &self.model, &self.command, window, cx),
            // A vault with no agent set yet offers the first one installed.
            None => setup::first_choice(config)
                .map(|first| show(&first, &self.model, &self.command, window, cx))
                .unwrap_or(Picked::Command),
        };
        let empty = Pick {
            agent: Agent::Command(String::new()),
            model: String::new(),
        };
        for row in &mut self.roles {
            row.picked = match choices.own.get(row.role) {
                Some(pick) => show(pick, &row.model, &row.command, window, cx),
                None => {
                    show(&empty, &row.model, &row.command, window, cx);
                    Picked::Shared
                }
            };
        }
        self.open = self.open || !choices.own.is_empty();
    }

    fn names_model(&self, name: &str) -> bool {
        self.agents
            .iter()
            .any(|agent| agent.name == name && agent.names_model)
    }

    fn pick(
        &self,
        picked: &Picked,
        model: &Entity<InputState>,
        command: &Entity<InputState>,
        cx: &App,
    ) -> Option<Pick> {
        let model = model.read(cx).value().to_string();
        match picked {
            Picked::Shared => None,
            Picked::Known(name) => Some(Pick::new(
                Agent::Known(name.clone()),
                &model,
                self.names_model(name),
            )),
            Picked::Command => Some(Pick::new(
                Agent::Command(command.read(cx).value().to_string()),
                &model,
                false,
            )),
        }
    }

    /// What the form holds, or why it cannot be sent yet.
    pub fn choices(&self, cx: &App) -> Result<Choices, String> {
        let every = self
            .pick(&self.every, &self.model, &self.command, cx)
            .ok_or("Choose the agent every role runs.")?;
        let mut own = std::collections::BTreeMap::new();
        for row in &self.roles {
            if let Some(pick) = self.pick(&row.picked, &row.model, &row.command, cx) {
                own.insert(row.role.to_string(), pick);
            }
        }
        let empty = std::iter::once(&every)
            .chain(own.values())
            .any(|pick| pick.agent == Agent::Command(String::new()));
        if empty {
            return Err("Write the command, or choose an agent.".into());
        }
        for pick in std::iter::once(&every).chain(own.values()) {
            pick.check()?;
        }
        Ok(Choices {
            every: Some(every),
            own,
        })
    }
}

impl Render for AgentsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let none_installed = !self.agents.iter().any(|agent| agent.installed);
        let rows = self.agents.iter().map(|agent| {
            let on = self.every == Picked::Known(agent.name.clone());
            let name = agent.name.clone();
            // With none installed, any can be chosen, so setup can finish and the
            // learner installs it after.
            let choosable = agent.installed || none_installed;
            choice_row(
                SharedString::from(format!("agent-{}", agent.name)),
                on,
                choosable,
                &agent.label,
                Some(&agent.program),
                (!agent.installed).then_some("not installed"),
                p,
            )
            .when(choosable, |el| {
                el.on_click(cx.listener(move |this, _, _, cx| {
                    this.every = Picked::Known(name.clone());
                    cx.notify();
                }))
            })
        });
        let rows: Vec<Stateful<Div>> = rows.collect();
        let own_command = choice_row(
            "agent-command".into(),
            self.every == Picked::Command,
            true,
            "A command of your own",
            None,
            None,
            p,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.every = Picked::Command;
            cx.notify();
        }));
        let detail = self.detail(&self.every, &self.model, &self.command, p);
        let roles = self.open.then(|| {
            v_flex()
                .mt(px(10.))
                .gap(px(14.))
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(relative(1.45))
                        .text_color(p.ink2)
                        .child(
                            "A different model for the examiner than for the tutor keeps grading independent.",
                        ),
                )
                .children(
                    (0..self.roles.len()).map(|index| self.role_block(index, p, cx)),
                )
        });
        v_flex()
            .gap(px(4.))
            .children(rows)
            .child(own_command)
            .children(detail)
            .child(
                h_flex()
                    .id("own-roles")
                    .mt(px(14.))
                    .gap(px(8.))
                    .px(px(8.))
                    .mx(px(-8.))
                    .py(px(6.))
                    .rounded(px(7.))
                    .cursor_pointer()
                    .hover(|el| el.bg(p.hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open = !this.open;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(12.))
                            .text_size(px(12.))
                            .text_color(p.muted)
                            .child(if self.open { "▾" } else { "▸" }),
                    )
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Give a role its own agent or model"),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .text_color(p.muted)
                            .child("optional"),
                    ),
            )
            .children(roles)
    }
}

impl AgentsForm {
    /// Under a choice: the model field for an agent that takes one, the command field
    /// for a command of the learner's, or a line saying where the model is set.
    fn detail(
        &self,
        picked: &Picked,
        model: &Entity<InputState>,
        command: &Entity<InputState>,
        p: Palette,
    ) -> Option<Div> {
        match picked {
            Picked::Shared => None,
            Picked::Command => Some(
                v_flex()
                    .mt(px(6.))
                    .gap(px(5.))
                    .child(text_field(command, p))
                    .child(hint(COMMAND_HINT, p)),
            ),
            Picked::Known(name) => {
                let agent = self.agents.iter().find(|a| &a.name == name)?;
                Some(if agent.names_model {
                    h_flex()
                        .mt(px(6.))
                        .gap(px(10.))
                        .items_center()
                        .child(
                            div()
                                .flex_none()
                                .w(px(52.))
                                .text_size(px(13.))
                                .text_color(p.ink2)
                                .child("Model"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .max_w(px(320.))
                                .child(text_field(model, p)),
                        )
                } else {
                    h_flex().mt(px(6.)).child(hint(
                        &format!("{} takes its model from its own settings.", agent.label),
                        p,
                    ))
                })
            }
        }
    }

    fn role_block(&self, index: usize, p: Palette, cx: &mut Context<Self>) -> Div {
        let row = &self.roles[index];
        let (name, does) = role_words(row.role);
        let chip = |id: String, label: &str, on: bool| {
            div()
                .id(SharedString::from(id))
                .flex_none()
                .px(px(9.))
                .py(px(4.))
                .rounded(px(6.))
                .border_1()
                .border_color(if on { p.ink2 } else { p.rule2 })
                .text_size(px(12.5))
                .line_height(px(15.))
                .text_color(p.ink)
                .when(on, |el| el.bg(p.selected))
                .when(!on, |el| {
                    el.cursor_pointer()
                        .hover(|el| el.bg(p.hover))
                        .active(|el| el.bg(p.selected))
                })
                .child(label.to_string())
        };
        let set = |picked: Picked| {
            cx.listener(move |this: &mut AgentsForm, _: &ClickEvent, _, cx| {
                this.roles[index].picked = picked.clone();
                cx.notify();
            })
        };
        let mut chips = vec![
            chip(
                format!("{}-shared", row.role),
                "As every role",
                row.picked == Picked::Shared,
            )
            .on_click(set(Picked::Shared)),
        ];
        // An agent not installed here still shows while the role runs it, as a vault
        // made on another computer may.
        for agent in &self.agents {
            let picked = Picked::Known(agent.name.clone());
            let on = row.picked == picked;
            if !agent.installed && !on {
                continue;
            }
            let label = if agent.installed {
                agent.label.clone()
            } else {
                format!("{} · not installed", agent.label)
            };
            chips.push(
                chip(format!("{}-{}", row.role, agent.name), &label, on).on_click(set(picked)),
            );
        }
        chips.push(
            chip(
                format!("{}-command", row.role),
                "Own command",
                row.picked == Picked::Command,
            )
            .on_click(set(Picked::Command)),
        );
        v_flex()
            .gap(px(6.))
            .child(
                h_flex()
                    .gap(px(6.))
                    .items_baseline()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(name),
                    )
                    .child(div().text_size(px(13.)).text_color(p.muted).child(does)),
            )
            .child(h_flex().flex_wrap().gap(px(5.)).children(chips))
            .children(self.detail(&row.picked, &row.model, &row.command, p))
    }
}

/// A row to pick one of several: a round mark, the name, and quiet words after it.
fn choice_row(
    id: SharedString,
    on: bool,
    enabled: bool,
    label: &str,
    program: Option<&str>,
    note: Option<&str>,
    p: Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .gap(px(10.))
        .items_center()
        .px(px(10.))
        .mx(px(-10.))
        .py(px(7.))
        .rounded(px(8.))
        .when(on, |el| el.bg(p.selected))
        .when(enabled && !on, |el| {
            el.cursor_pointer()
                .hover(|el| el.bg(p.hover))
                .active(|el| el.bg(p.selected))
        })
        .child(
            div()
                .flex_none()
                .size(px(14.))
                .rounded_full()
                .border_1()
                .border_color(if enabled { p.ink2 } else { p.rule2 })
                .flex()
                .items_center()
                .justify_center()
                .when(on, |el| {
                    el.child(div().size(px(6.)).rounded_full().bg(p.ink))
                }),
        )
        .child(
            div()
                .min_w_0()
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(if enabled { p.ink } else { p.muted })
                .child(label.to_string()),
        )
        .when_some(program, |el, program| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(program.to_string()),
            )
        })
        .child(div().flex_1())
        .when_some(note, |el, note| {
            el.child(
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .text_color(p.muted)
                    .child(note.to_string()),
            )
        })
}

fn text_field(state: &Entity<InputState>, p: Palette) -> Div {
    div()
        .px(px(2.))
        .rounded(px(7.))
        .border_1()
        .border_color(p.rule2)
        .bg(p.raised)
        .text_size(px(13.5))
        .text_color(p.ink)
        .child(Input::new(state).appearance(false))
}

fn hint(text: &str, p: Palette) -> Div {
    div()
        .text_size(px(12.5))
        .line_height(relative(1.45))
        .text_color(p.muted)
        .child(text.to_string())
}

fn heading(text: &str, p: Palette) -> Div {
    div()
        .text_size(px(22.))
        .line_height(relative(1.25))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.to_string())
}

fn section(text: &str, p: Palette) -> Div {
    div()
        .mt(px(26.))
        .mb(px(8.))
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.ink)
        .child(text.to_string())
}

fn primary(id: &'static str, label: &str, busy: bool, p: Palette) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px(px(16.))
        .py(px(9.))
        .rounded(px(8.))
        .bg(p.ink)
        .text_color(p.paper)
        .text_size(px(14.))
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .when(busy, |el| el.opacity(0.6))
        .when(!busy, |el| el.cursor_pointer())
        .child(label.to_string())
}

/// opsi's words when something failed.
fn failure(text: &str, p: Palette) -> Div {
    div()
        .mt(px(12.))
        .px(px(12.))
        .py(px(9.))
        .rounded(px(8.))
        .border_1()
        .border_color(p.rule2)
        .text_size(px(13.5))
        .line_height(relative(1.45))
        .text_color(p.ink2)
        .child(text.to_string())
}

/// What the app says about the session host when opsi finds it missing.
fn host_line(host: &Host, p: Palette) -> Option<Div> {
    if host.present {
        return None;
    }
    let missing = host.missing.as_deref().unwrap_or("the session host");
    Some(failure(
        &format!(
            "{missing} is not installed. Sessions cannot start until it is; you can still finish setting up."
        ),
        p,
    ))
}

const CHANNEL_LINE: &str = "The app turns on the learner channel for this vault: it is how the app shows what sessions say and sends your answers.";

/// The system's folder picker, for one folder.
fn one_folder() -> PathPromptOptions {
    PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose".into()),
    }
}

/// The learner's home, which `~` stands for; an empty or missing HOME falls back to
/// the working folder, never to a relative path that would land in another folder.
fn home() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Readies an existing vault for the app: turns the learner channel on unless it is,
/// so a vault the app cannot write to but that has it on still opens.
fn ready_to_open(dir: &std::path::Path) -> anyhow::Result<()> {
    let vault = Opsi::new(dir.to_path_buf());
    if vault.config()?.channel != Some(true) {
        vault.channel_on()?;
    }
    Ok(())
}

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
    /// The folder this setup made a vault in before a later step failed: it goes on to
    /// the agents again rather than opening half set up.
    made: Option<PathBuf>,
    /// What the folder typed holds, looked at away from the window.
    seen: Option<(PathBuf, Folder)>,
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
        let home = home();
        let shown = setup::shown(
            &folder.unwrap_or_else(|| setup::default_folder(&home)),
            &home,
        );
        let field = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder("~/opsimath");
            state.set_value(shown, window, cx);
            state
        });
        let form = cx.new(|cx| AgentsForm::new(window, cx));
        cx.observe(&field, |this: &mut Setup, _, cx| this.look_at_folder(cx))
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
            made: None,
            seen: None,
            gone,
        };
        setup.read_config(window, cx);
        setup.look_at_folder(cx);
        setup
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.folder.update(cx, |state, cx| state.focus(window, cx));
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
                    }
                    Err(error) => this.config = Some(Err(format!("{error:#}"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn chosen(&self, cx: &App) -> Result<PathBuf, String> {
        setup::typed_folder(&self.folder.read(cx).value(), &home())
    }

    /// Looks at the folder typed, on the background executor, and keeps what it holds
    /// while the field still names it.
    fn look_at_folder(&mut self, cx: &mut Context<Self>) {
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
                            let shown = setup::shown(&path, &home());
                            this.folder
                                .update(cx, |state, cx| state.set_value(shown, window, cx));
                            this.error = None;
                        }
                    }
                    Ok(Ok(None)) => {}
                    Ok(Err(error)) => {
                        this.error = Some(format!(
                            "The folder picker could not open: {}. Type the folder's path instead.",
                            format!("{error:#}").trim_end_matches('.')
                        ))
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
                    let opened = (kind == Folder::Vault && !made).then(|| ready_to_open(&looked));
                    (kind, opened)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match outcome {
                    (Folder::File, _) => {
                        this.error = Some(format!(
                            "{} is a file, not a folder. Choose a folder.",
                            setup::shown(&dir, &home())
                        ))
                    }
                    (_, Some(Ok(()))) => cx.emit(SetupEvent::Open(dir)),
                    (_, Some(Err(error))) => this.error = Some(format!("{error:#}")),
                    (_, None) => this.step = Step::Agents,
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
        let choices = match self.form.read(cx).choices(cx) {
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
                        if made {
                            this.made = Some(dir);
                        }
                        this.error = Some(format!("{error:#}"))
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

    fn folder_step(&self, p: Palette, cx: &mut Context<Self>) -> Div {
        let home = home();
        let dir = self.chosen(cx);
        let seen = match (&dir, &self.seen) {
            (Ok(dir), Some((seen, kind))) if seen == dir => Some(*kind),
            _ => None,
        };
        let note = match (&dir, seen) {
            (Err(why), _) => why.clone(),
            (Ok(_), Some(Folder::Vault)) if self.made.as_ref() == dir.as_ref().ok() => {
                "Setting up stopped part way here. Continue to finish it.".to_string()
            }
            (Ok(_), Some(Folder::Vault)) => {
                "A vault is already here. It opens as it is.".to_string()
            }
            (Ok(dir), Some(Folder::File)) => format!(
                "{} is a file, not a folder. Choose a folder.",
                setup::shown(dir, &home)
            ),
            (Ok(dir), Some(Folder::Files)) => format!(
                "{} already holds other files. opsimath adds its own beside them: opsimath.toml, AGENTS.md, CLAUDE.md and .gitignore, and its subjects in folders of their own.",
                setup::shown(dir, &home)
            ),
            (Ok(dir), _) => format!(
                "A new vault is made in {} when you finish setting up.",
                setup::shown(dir, &home)
            ),
        };
        v_flex()
            .children(self.gone.as_ref().map(|gone| {
                failure(
                    &format!(
                        "The vault you opened last, in {}, is not there any more. Choose it where it is now, or make a new one.",
                        setup::shown(gone, &home)
                    ),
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
                    .child(div().flex_1().min_w_0().child(text_field(&self.folder, p)))
                    .child(
                        quiet_button("choose-folder", "Choose a folder…", p)
                            .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
                    ),
            )
            .child(div().mt(px(8.)).child(hint(&note, p)))
            .children(self.error.as_deref().map(|error| failure(error, p)))
            .child(
                h_flex().mt(px(26.)).child(div().flex_1()).child(
                    primary(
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
        let ready = !self.busy && matches!(self.config, Some(Ok(_)));
        let body = match &self.config {
            None => v_flex().child(hint("Asking opsi which agents it knows…", p)),
            Some(Err(error)) => v_flex().child(failure(error, p)),
            Some(Ok(config)) => v_flex()
                .child(self.form.clone())
                .children(host_line(&config.host, p))
                .child(div().mt(px(18.)).child(hint(CHANNEL_LINE, p))),
        };
        let where_ = self
            .chosen(cx)
            .map(|dir| setup::shown(&dir, &home()))
            .unwrap_or_default();
        v_flex()
            .child(heading("Which agent runs your sessions?", p))
            .child(
                div()
                    .mt(px(8.))
                    .text_size(px(14.5))
                    .line_height(relative(1.5))
                    .text_color(p.ink2)
                    .child(format!(
                        "The dean, the tutor and the examiner are sessions of an agent on this computer. Your vault goes in {where_}."
                    )),
            )
            .child(div().mt(px(20.)).child(body))
            .children(self.error.as_deref().map(|error| failure(error, p)))
            .child(
                h_flex()
                    .mt(px(26.))
                    .gap(px(10.))
                    .child(quiet_button("back", "Back", p).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.step = Step::Folder;
                            this.error = None;
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1())
                    .child(
                        primary(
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let step = match self.step {
            Step::Folder => self.folder_step(p, cx),
            Step::Agents => self.agents_step(p, cx),
        };
        let number = match self.step {
            Step::Folder => "Step 1 of 2",
            Step::Agents => "Step 2 of 2",
        };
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
            )
    }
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
                .spawn(async move { setup::is_vault(&looked).then(|| ready_to_open(&looked)) })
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
            .map(|vault| setup::shown(vault, &home()))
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
                            quiet_button("channel-on", "Turn it on", p).on_click(cx.listener(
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
                                primary(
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
                        quiet_button("open-another", "Open another vault…", p).on_click(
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
                    chip(("theme", label), label, choice == now, p)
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
                            chip(("notifications", label), label, value == on, p)
                                .on_click(move |_, window, cx| on_set(value, window, cx))
                        }),
                ),
        )
}

/// One of a few choices, filled when it is the one chosen.
fn chip(
    id: (&'static str, &'static str),
    label: &'static str,
    on: bool,
    p: Palette,
) -> Stateful<Div> {
    div()
        .id(SharedString::from(format!("{}-{}", id.0, id.1)))
        .px(px(12.))
        .py(px(6.))
        .rounded(px(7.))
        .border_1()
        .border_color(if on { p.ink2 } else { p.rule2 })
        .text_size(px(13.))
        .text_color(p.ink)
        .when(on, |el| el.bg(p.selected))
        .when(!on, |el| el.cursor_pointer().hover(|el| el.bg(p.hover)))
        .child(label)
}
