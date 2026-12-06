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
    picked: Picked,
    model: Entity<InputState>,
    command: Entity<InputState>,
    /// Focus handles for `[Shared, agent_0, ..., agent_n, Command]`.
    chip_handles: Vec<FocusHandle>,
}

/// The agents part of first open and Settings: one agent for every role, and, folded
/// away, an agent or model of its own for any role. The agents come from opsi.
pub(super) struct AgentsForm {
    agents: Vec<KnownAgent>,
    every: Picked,
    model: Entity<InputState>,
    command: Entity<InputState>,
    /// Focus handles for `[agent_0, ..., agent_n, Command]`.
    row_handles: Vec<FocusHandle>,
    own_roles_focus: FocusHandle,
    roles: Vec<RoleRow>,
    open: bool,
}

const COMMAND_HINT: &str = "The whole command, such as my-agent --yes. Put {message} where the first message goes if it takes it through a flag.";

impl AgentsForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> AgentsForm {
        let roles: Vec<RoleRow> = ROLES
            .iter()
            .map(|role| RoleRow {
                role,
                picked: Picked::Shared,
                model: field("the agent's default", window, cx),
                command: field("my-agent --yes {message}", window, cx),
                chip_handles: vec![controls::tab_handle(cx), controls::tab_handle(cx)],
            })
            .collect();
        let form = AgentsForm {
            agents: Vec::new(),
            every: Picked::Command,
            model: field("the agent's default", window, cx),
            command: field("my-agent --yes {message}", window, cx),
            row_handles: vec![controls::tab_handle(cx)],
            own_roles_focus: controls::tab_handle(cx),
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
        self.agents = config.agents.clone();
        let main_count = self.agents.len() + 1;
        while self.row_handles.len() < main_count {
            self.row_handles.push(controls::tab_handle(cx));
        }
        self.row_handles.truncate(main_count);
        let chip_count = self.agents.len() + 2;
        for row in &mut self.roles {
            while row.chip_handles.len() < chip_count {
                row.chip_handles.push(controls::tab_handle(cx));
            }
            row.chip_handles.truncate(chip_count);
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

    /// Moves keyboard focus to the currently chosen shared agent row.
    pub fn focus_selected(&self, window: &mut Window, cx: &mut App) {
        let index = self.selected_main_index().unwrap_or(0);
        if let Some(handle) = self.row_handles.get(index) {
            window.focus(handle, cx);
        }
    }

    fn selected_main_index(&self) -> Option<usize> {
        match &self.every {
            Picked::Known(name) => self.agents.iter().position(|a| &a.name == name),
            Picked::Command => Some(self.agents.len()),
            Picked::Shared => None,
        }
    }

    fn step_main(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let none_installed = !self.agents.iter().any(|agent| agent.installed);
        let mut enabled: Vec<bool> = self
            .agents
            .iter()
            .map(|agent| agent.installed || none_installed)
            .collect();
        enabled.push(true);
        let Some(next) = setup::step_enabled(self.selected_main_index(), &enabled, delta) else {
            return;
        };
        self.every = match self.agents.get(next) {
            Some(agent) => Picked::Known(agent.name.clone()),
            None => Picked::Command,
        };
        if let Some(handle) = self.row_handles.get(next) {
            window.focus(handle, cx);
        }
        cx.notify();
    }

    fn visible_role_options(&self, index: usize) -> Vec<(Picked, usize)> {
        let row = &self.roles[index];
        let mut options = vec![(Picked::Shared, 0)];
        for (agent_index, agent) in self.agents.iter().enumerate() {
            let picked = Picked::Known(agent.name.clone());
            if agent.installed || row.picked == picked {
                options.push((picked, agent_index + 1));
            }
        }
        options.push((Picked::Command, self.agents.len() + 1));
        options
    }

    fn step_role(
        &mut self,
        index: usize,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let options = self.visible_role_options(index);
        let current = options
            .iter()
            .position(|(picked, _)| *picked == self.roles[index].picked);
        let enabled = vec![true; options.len()];
        let Some(next) = setup::step_enabled(current, &enabled, delta) else {
            return;
        };
        let (picked, handle_index) = &options[next];
        self.roles[index].picked = picked.clone();
        if let Some(handle) = self.roles[index].chip_handles.get(*handle_index) {
            window.focus(handle, cx);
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::get(cx);
        let none_installed = !self.agents.iter().any(|agent| agent.installed);
        let rows: Vec<Stateful<Div>> = self
            .agents
            .iter()
            .enumerate()
            .map(|(index, agent)| {
                let on = self.every == Picked::Known(agent.name.clone());
                let name = agent.name.clone();
                // With none installed, any can be chosen, so setup can finish and the
                // learner installs it after.
                let choosable = agent.installed || none_installed;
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
                let row = match self.row_handles.get(index) {
                    Some(handle) if choosable => row.track_focus(handle),
                    _ => row,
                };
                row.when(choosable, |el| {
                    el.on_click(cx.listener(move |this, _, _, cx| {
                        this.every = Picked::Known(name.clone());
                        cx.notify();
                    }))
                })
            })
            .collect();
        let command_row = controls::radio_row(
            "agent-command",
            "A command of your own",
            None,
            None,
            self.every == Picked::Command,
            false,
            p,
        )
        .mx(px(-10.));
        let own_command = match self.row_handles.get(self.agents.len()) {
            Some(handle) => command_row.track_focus(handle),
            None => command_row,
        }
        .on_click(cx.listener(|this, _, _, cx| {
            this.every = Picked::Command;
            cx.notify();
        }));
        let group = v_flex()
            .id("agents-group")
            .role(Role::RadioGroup)
            .gap(px(4.))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                let delta = match event.keystroke.key.as_str() {
                    "up" | "left" => Some(-1),
                    "down" | "right" => Some(1),
                    _ => None,
                };
                if let Some(delta) = delta
                    && !event.keystroke.modifiers.modified()
                {
                    cx.stop_propagation();
                    this.step_main(delta, window, cx);
                }
            }))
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
                .child(
                    div()
                        .w(px(12.))
                        .text_size(px(12.))
                        .child(if self.open { "▾" } else { "▸" }),
                )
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
        .track_focus(&self.own_roles_focus)
        .on_click(cx.listener(|this, _, _, cx| {
            this.open = !this.open;
            cx.notify();
        }));
        v_flex()
            .gap(px(4.))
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
        let make_chip = |id: String, label: &str, on: bool, handle: Option<&FocusHandle>| {
            let chip = controls::choice_chip(SharedString::from(id), label, on, false, p)
                .px(px(9.))
                .py(px(4.))
                .rounded(px(6.))
                .text_size(px(12.5))
                .line_height(px(15.));
            match handle {
                Some(handle) => chip.track_focus(handle),
                None => chip,
            }
        };
        let set = |picked: Picked| {
            cx.listener(move |this: &mut AgentsForm, _: &ClickEvent, _, cx| {
                this.roles[index].picked = picked.clone();
                cx.notify();
            })
        };
        let mut chips = vec![
            make_chip(
                format!("{}-shared", row.role),
                "As every role",
                row.picked == Picked::Shared,
                row.chip_handles.first(),
            )
            .on_click(set(Picked::Shared)),
        ];
        // An agent not installed here still shows while the role runs it, as a vault
        // made on another computer may.
        for (agent_index, agent) in self.agents.iter().enumerate() {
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
                make_chip(
                    format!("{}-{}", row.role, agent.name),
                    &label,
                    on,
                    row.chip_handles.get(agent_index + 1),
                )
                .on_click(set(picked)),
            );
        }
        chips.push(
            make_chip(
                format!("{}-command", row.role),
                "Own command",
                row.picked == Picked::Command,
                row.chip_handles.get(self.agents.len() + 1),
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
            .child(
                h_flex()
                    .id(SharedString::from(format!("role-{}-group", row.role)))
                    .role(Role::RadioGroup)
                    .flex_wrap()
                    .gap(px(5.))
                    .on_key_down(cx.listener(move |this, event: &KeyDownEvent, window, cx| {
                        let delta = match event.keystroke.key.as_str() {
                            "left" | "up" => Some(-1),
                            "right" | "down" => Some(1),
                            _ => None,
                        };
                        if let Some(delta) = delta
                            && !event.keystroke.modifiers.modified()
                        {
                            cx.stop_propagation();
                            this.step_role(index, delta, window, cx);
                        }
                    }))
                    .children(chips),
            )
            .children(self.detail(&row.picked, &row.model, &row.command, window, cx, p))
    }
}
