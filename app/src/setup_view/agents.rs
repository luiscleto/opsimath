//! The agents part of first open and Settings: the agent every role shares, each role's
//! own when it has one, and the model each takes.

use gpui_kit::component::input::InputState;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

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
}

/// The agents part of first open and Settings: one agent for every role, and, folded
/// away, an agent or model of its own for any role. The agents come from opsi.
pub(super) struct AgentsForm {
    agents: Vec<KnownAgent>,
    every: Picked,
    model: Entity<InputState>,
    command: Entity<InputState>,
    roles: Vec<RoleRow>,
    open: bool,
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
    let secondary = if on { p.ink2 } else { p.muted };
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
                .text_color(if enabled { p.ink } else { secondary })
                .child(label.to_string()),
        )
        .when_some(program, |el, program| {
            el.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(secondary)
                    .child(program.to_string()),
            )
        })
        .child(div().flex_1())
        .when_some(note, |el, note| {
            el.child(
                div()
                    .flex_none()
                    .text_size(px(12.5))
                    .text_color(secondary)
                    .child(note.to_string()),
            )
        })
}
