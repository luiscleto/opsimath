//! The agents part of first open and Settings: the agent every role shares, each role's
//! own when it has one, and the model each takes.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::setup::{self, Agent, Choices, Pick, ROLES};
use crate::theme::Palette;
use crate::views::{Config, KnownAgent};

use super::{field, hint, text_field};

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
    loaded_known: Option<String>,
    picked: Picked,
    shared_focus: FocusHandle,
    agent_focus: Vec<FocusHandle>,
    command_focus: FocusHandle,
    model: Entity<InputState>,
    command: Entity<InputState>,
}

/// The agents part of first open and Settings: one agent for every role, and, folded
/// away, an agent or model of its own for any role. The agents come from opsi.
pub(super) struct AgentsForm {
    agents: Vec<KnownAgent>,
    loaded_every: Option<String>,
    every: Picked,
    agent_focus: Vec<FocusHandle>,
    command_focus: FocusHandle,
    model: Entity<InputState>,
    command: Entity<InputState>,
    roles: Vec<RoleRow>,
    open: bool,
}

const COMMAND_HINT: &str = "The whole command, such as my-agent --yes. Put {message} where the first message goes if it takes it through a flag.";

fn arrow_delta(event: &KeyDownEvent) -> Option<isize> {
    if event.keystroke.modifiers.modified() {
        return None;
    }
    match event.keystroke.key.as_str() {
        "up" | "left" => Some(-1),
        "down" | "right" => Some(1),
        _ => None,
    }
}

impl AgentsForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> AgentsForm {
        let roles: Vec<RoleRow> = ROLES
            .iter()
            .map(|role| RoleRow {
                role,
                loaded_known: None,
                picked: Picked::Shared,
                shared_focus: controls::tab_handle(cx),
                agent_focus: Vec::new(),
                command_focus: controls::tab_handle(cx),
                model: field("the agent's default", window, cx),
                command: field("my-agent --yes {message}", window, cx),
            })
            .collect();
        let form = AgentsForm {
            agents: Vec::new(),
            loaded_every: None,
            every: Picked::Command,
            agent_focus: Vec::new(),
            command_focus: controls::tab_handle(cx),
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
            cx.subscribe(field, |_, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Focus | InputEvent::Blur) {
                    cx.notify();
                }
            })
            .detach();
        }
        form
    }

    /// Shows `choices` among the agents `config` knows.
    pub fn load(&mut self, config: &Config, choices: &Choices, window: &mut Window, cx: &mut App) {
        let agent_names_changed = self.agents.len() != config.agents.len()
            || self
                .agents
                .iter()
                .zip(&config.agents)
                .any(|(a, b)| a.name != b.name);
        self.agents = config.agents.clone();
        if agent_names_changed {
            self.agent_focus = self
                .agents
                .iter()
                .map(|_| controls::tab_handle(cx))
                .collect();
            for row in &mut self.roles {
                row.agent_focus = self
                    .agents
                    .iter()
                    .map(|_| controls::tab_handle(cx))
                    .collect();
            }
        }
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
        self.loaded_every = match choices.every.as_ref().map(|p| &p.agent) {
            Some(Agent::Known(name)) => Some(name.clone()),
            _ => None,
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
            row.loaded_known = match choices.own.get(row.role).map(|p| &p.agent) {
                Some(Agent::Known(name)) => Some(name.clone()),
                _ => None,
            };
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

    /// The focus handle of the currently selected main agent choice.
    pub fn selected_focus(&self) -> FocusHandle {
        if let Picked::Known(name) = &self.every
            && let Some(index) = self.agents.iter().position(|a| &a.name == name)
            && let Some(handle) = self.agent_focus.get(index)
        {
            return handle.clone();
        }
        self.command_focus.clone()
    }

    fn main_choosable(&self, index: usize) -> bool {
        let none_installed = !self.agents.iter().any(|agent| agent.installed);
        let agent = &self.agents[index];
        let on = self.every == Picked::Known(agent.name.clone());
        agent.installed
            || none_installed
            || on
            || self.loaded_every.as_deref() == Some(agent.name.as_str())
    }

    fn step_main_from(
        &mut self,
        from: usize,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled: Vec<bool> = (0..self.agents.len())
            .map(|i| self.main_choosable(i))
            .chain(std::iter::once(true))
            .collect();
        let Some(next) = setup::step_enabled(Some(from), &enabled, delta) else {
            return;
        };
        if next < self.agents.len() {
            self.every = Picked::Known(self.agents[next].name.clone());
            controls::give_focus(&self.agent_focus[next], window, cx);
        } else {
            self.every = Picked::Command;
            controls::give_focus(&self.command_focus, window, cx);
        }
        cx.notify();
    }

    fn role_agent_visible(&self, row_index: usize, agent_index: usize) -> bool {
        let agent = &self.agents[agent_index];
        let row = &self.roles[row_index];
        agent.installed
            || row.picked == Picked::Known(agent.name.clone())
            || row.loaded_known.as_deref() == Some(agent.name.as_str())
    }

    fn step_role_from(
        &mut self,
        index: usize,
        from: usize,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let enabled: Vec<bool> = std::iter::once(true)
            .chain((0..self.agents.len()).map(|i| self.role_agent_visible(index, i)))
            .chain(std::iter::once(true))
            .collect();
        let Some(next) = setup::step_enabled(Some(from), &enabled, delta) else {
            return;
        };
        let row = &mut self.roles[index];
        if next == 0 {
            row.picked = Picked::Shared;
            controls::give_focus(&row.shared_focus, window, cx);
        } else if next <= self.agents.len() {
            let agent_index = next - 1;
            row.picked = Picked::Known(self.agents[agent_index].name.clone());
            controls::give_focus(&row.agent_focus[agent_index], window, cx);
        } else {
            row.picked = Picked::Command;
            controls::give_focus(&row.command_focus, window, cx);
        }
        cx.notify();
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

    fn choices_checked(&self, cx: &App) -> Result<Choices, (String, bool)> {
        let every = self.pick(&self.every, &self.model, &self.command, cx);
        let mut own_list: Vec<(&str, Pick)> = Vec::new();
        for row in &self.roles {
            if let Some(pick) = self.pick(&row.picked, &row.model, &row.command, cx) {
                own_list.push((row.role, pick));
            }
        }
        let refs: Vec<(&str, &Pick)> = own_list.iter().map(|(r, p)| (*r, p)).collect();
        setup::validate_choices(every.as_ref(), &refs)?;
        let own = own_list
            .into_iter()
            .map(|(role, pick)| (role.to_string(), pick))
            .collect();
        Ok(Choices { every, own })
    }

    /// What the form holds, or why it cannot be sent yet.
    pub fn choices(&self, cx: &App) -> Result<Choices, String> {
        self.choices_checked(cx).map_err(|(msg, _)| msg)
    }

    /// Validates the form on submit, opening the per-role section if a role override failed.
    pub fn validate(&mut self, cx: &mut Context<Self>) -> Result<Choices, String> {
        match self.choices_checked(cx) {
            Ok(choices) => Ok(choices),
            Err((msg, in_roles)) => {
                if in_roles && !self.open {
                    self.open = true;
                    cx.notify();
                }
                Err(msg)
            }
        }
    }
}

impl Render for AgentsForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let none_installed = !self.agents.is_empty() && !self.agents.iter().any(|a| a.installed);
        let rows: Vec<Stateful<Div>> = self
            .agents
            .iter()
            .enumerate()
            .map(|(index, agent)| {
                let on = self.every == Picked::Known(agent.name.clone());
                let name = agent.name.clone();
                let choosable = self.main_choosable(index);
                let row = controls::radio_row(
                    SharedString::from(format!("agent-{}", agent.name)),
                    &agent.label,
                    Some(&agent.program),
                    (!agent.installed).then_some("not installed"),
                    on,
                    !choosable,
                    p,
                )
                .mx(px(-10.));
                let row = match self.agent_focus.get(index) {
                    Some(handle) => controls::with_focus(row, handle, !choosable),
                    None => row,
                };
                row.when(choosable, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.every = Picked::Known(name.clone());
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(
                        move |this, event: &KeyDownEvent, window, cx| {
                            if let Some(delta) = arrow_delta(event) {
                                cx.stop_propagation();
                                this.step_main_from(index, delta, window, cx);
                            }
                        },
                    ))
                })
            })
            .collect();
        let command_index = self.agents.len();
        let own_command = controls::with_focus(
            controls::radio_row(
                "agent-command",
                "Own command",
                None,
                None,
                self.every == Picked::Command,
                false,
                p,
            )
            .mx(px(-10.)),
            &self.command_focus,
            false,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.every = Picked::Command;
            cx.notify();
        }))
        .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
            if let Some(delta) = arrow_delta(event) {
                cx.stop_propagation();
                this.step_main_from(command_index, delta, window, cx);
            }
        }));
        let group = v_flex()
            .id("agents-group")
            .role(Role::RadioGroup)
            .gap(px(4.))
            .children(rows)
            .child(own_command);
        let detail = self.detail(&self.every, &self.model, &self.command, window, cx, p);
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
                    (0..self.roles.len()).map(|index| self.role_block(index, window, p, cx)),
                )
        });
        let toggle = controls::focusable(
            h_flex()
                .id("own-roles")
                .role(Role::Button)
                .aria_expanded(self.open)
                .mt(px(14.))
                .gap(px(8.))
                .px(px(8.))
                .mx(px(-8.))
                .py(px(6.))
                .rounded(px(7.))
                .text_color(p.muted)
                .cursor_pointer()
                .hover(|el| el.bg(p.hover).text_color(p.ink2))
                .active(|el| el.bg(p.selected).text_color(p.ink2))
                .child(div().w(px(12.)).text_size(px(12.)).child(if self.open {
                    "▾"
                } else {
                    "▸"
                }))
                .child(
                    div()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.ink)
                        .child("Give a role its own agent or model"),
                )
                .child(div().text_size(px(12.5)).child("optional")),
            false,
            p.accent,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.open = !this.open;
            cx.notify();
        }));
        v_flex()
            .gap(px(4.))
            .when(none_installed, |el| {
                el.child(div().mb(px(8.)).child(hint(
                    "No supported agent is installed yet. Pick the one you plan to use; you can finish setting up now and install it before your first lesson.",
                    p,
                )))
            })
            .child(group)
            .children(detail)
            .child(toggle)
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
        window: &Window,
        cx: &App,
        p: Palette,
    ) -> Option<Div> {
        match picked {
            Picked::Shared => None,
            Picked::Command => Some(
                v_flex()
                    .mt(px(6.))
                    .gap(px(5.))
                    .child(text_field(command, window, cx, p))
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
                                .child(text_field(model, window, cx, p)),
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

    fn role_block(&self, index: usize, window: &Window, p: Palette, cx: &mut Context<Self>) -> Div {
        let row = &self.roles[index];
        let (name, does) = role_words(row.role);
        let make_chip =
            |id: String, label: &str, picked: Picked, slot: usize, handle: &FocusHandle| {
                let on = row.picked == picked;
                controls::with_focus(
                    controls::choice_chip(SharedString::from(id), label, on, false, p)
                        .px(px(9.))
                        .py(px(4.))
                        .rounded(px(6.))
                        .text_size(px(12.5))
                        .line_height(px(15.)),
                    handle,
                    false,
                )
                .on_click(
                    cx.listener(move |this: &mut AgentsForm, _: &ClickEvent, _, cx| {
                        this.roles[index].picked = picked.clone();
                        cx.notify();
                    }),
                )
                .on_key_down(cx.listener(
                    move |this: &mut AgentsForm, event: &KeyDownEvent, window, cx| {
                        if let Some(delta) = arrow_delta(event) {
                            cx.stop_propagation();
                            this.step_role_from(index, slot, delta, window, cx);
                        }
                    },
                ))
            };
        let mut chips = vec![make_chip(
            format!("{}-shared", row.role),
            "Same as above",
            Picked::Shared,
            0,
            &row.shared_focus,
        )];
        // An agent not installed here still shows while the role runs it, as a vault
        // made on another computer may.
        for (agent_index, agent) in self.agents.iter().enumerate() {
            if !self.role_agent_visible(index, agent_index) {
                continue;
            }
            let picked = Picked::Known(agent.name.clone());
            let label = if agent.installed {
                agent.label.clone()
            } else {
                format!("{} · not installed", agent.label)
            };
            let handle = row
                .agent_focus
                .get(agent_index)
                .unwrap_or(&row.command_focus);
            chips.push(make_chip(
                format!("{}-{}", row.role, agent.name),
                &label,
                picked,
                agent_index + 1,
                handle,
            ));
        }
        chips.push(make_chip(
            format!("{}-command", row.role),
            "Own command",
            Picked::Command,
            self.agents.len() + 1,
            &row.command_focus,
        ));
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
            .child(
                h_flex()
                    .id(SharedString::from(format!("role-{}-group", row.role)))
                    .role(Role::RadioGroup)
                    .flex_wrap()
                    .gap(px(5.))
                    .children(chips),
            )
            .children(self.detail(&row.picked, &row.model, &row.command, window, cx, p))
    }
}
