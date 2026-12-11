//! The `opsi` command line: argument parsing and one function per command.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use chrono::NaiveDate;
use clap::{Args, CommandFactory, Parser, Subcommand};
use serde::Serialize;

use crate::agent;
use crate::appeal;
use crate::attach;
use crate::channel;
use crate::clock::{self, Time};
use crate::config::{self, Change, Config};
use crate::evidence::{self, Grade, Grader, Kind, Record, Ruling};
use crate::graph::{self, Graph, Hold};
use crate::guard;
use crate::host::{self, Host, Live, NewSession, Opened, Registered, Showed, herdr};
use crate::instructions;
use crate::lab;
use crate::note;
use crate::pace;
use crate::plan;
use crate::record::{self, Outcome, Request, Source};
use crate::registry::{self, Entry, Held, Sessions};
use crate::render;
use crate::resources;
use crate::runs;
use crate::session::{self, Decision};
use crate::setup;
use crate::state;
use crate::strike;
use crate::vault::{self, Scaffold, Topic, Vault};

const ENVIRONMENT_HELP: &str = "\
Environment:
  OPSI_VAULT    the vault directory, unless --vault names one; otherwise the
                nearest opsimath.toml upward
  OPSI_ROLE     the agent role recording evidence, in a session opsi did not
                start; refused when it differs in one it did
  OPSI_SESSION  the session id on records, in a session opsi did not start;
                otherwise the id of the session opsi runs in, else \"manual\";
                refused when it differs in one opsi started
  OPSI_NOW      an RFC 3339 time to use as now, for tests";

#[derive(Parser)]
#[command(
    name = "opsi",
    version,
    about = "Learner state for LLM-guided learning"
)]
#[command(
    after_help = ENVIRONMENT_HELP,
    arg_required_else_help = true
)]
struct Cli {
    /// Print the manual for agents
    #[arg(long, exclusive = true)]
    skill: bool,
    /// The vault to use, ahead of OPSI_VAULT and the working directory
    #[arg(long, global = true, value_name = "DIR")]
    vault: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Create a vault in DIR (default: the current directory)
    Init {
        dir: Option<PathBuf>,
        /// Start the dean session without asking
        #[arg(long, conflicts_with = "json")]
        start: bool,
        /// The agent CLI that starts sessions: a known name or a command. Nothing is asked
        #[arg(long)]
        agent: Option<String>,
        /// The model, for a known agent whose model flag opsi knows
        #[arg(long, requires = "agent")]
        model: Option<String>,
        /// Turn the learner channel on
        #[arg(long)]
        channel: bool,
        /// Print what was created and the settings, and ask nothing
        #[arg(long)]
        json: bool,
    },
    /// Manage topics
    #[command(subcommand)]
    Topic(TopicCommand),
    /// Check prerequisite graphs
    #[command(subcommand)]
    Graph(GraphCommand),
    /// Show levels for one topic or all
    Map {
        topic: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Plan today's session
    Today {
        /// The minutes for today, 1 to 1440; they hold for the rest of the day
        #[arg(long, conflicts_with = "hours")]
        minutes: Option<u32>,
        /// The same in hours, such as 1.5
        #[arg(long)]
        hours: Option<f64>,
        /// Minutes the learner has from now: the day becomes the minutes done, plus what
        /// lessons under way have already used of their charge, plus these
        #[arg(long, conflicts_with_all = ["minutes", "hours"])]
        more: Option<u32>,
        #[arg(long)]
        json: bool,
    },
    /// Show this week's study slots
    Week {
        #[arg(long)]
        json: bool,
    },
    /// List the sources in resources.md for one node or all
    Resources {
        topic: String,
        node: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// List nodes due for review
    Due {
        #[arg(long)]
        json: bool,
    },
    /// Append one evidence record
    Record(RecordArgs),
    /// Run a node's check_cmd in its lab and record the result, unless its open tutor records it
    Check {
        topic: String,
        node: String,
        #[arg(long)]
        assisted: bool,
        /// Print the verdict and append nothing
        #[arg(long)]
        no_record: bool,
        /// Print the outcome as JSON, with the checker's output on standard error
        #[arg(long)]
        json: bool,
    },
    /// Show a lesson's lab: its task, worked example, folder and last check
    Lab {
        topic: String,
        node: String,
        #[arg(long)]
        json: bool,
    },
    /// Set a node's level by hand
    Override {
        topic: String,
        node: String,
        level: u8,
        #[arg(long)]
        note: String,
    },
    /// File the learner's objection to a lesson's latest exam, review or teach-back grade
    Appeal {
        topic: String,
        node: String,
        /// The learner's objection, in their words; read from stdin when left out
        #[arg(allow_hyphen_values = true)]
        objection: Option<String>,
    },
    /// Rule on a lesson's open appeal: upheld, regraded or set-aside (the dean only)
    Rule {
        topic: String,
        node: String,
        /// upheld (the grade stands), regraded (it counts as a pass) or set-aside (it
        /// counts for nothing)
        ruling: String,
        /// Why, in words the learner is told
        #[arg(long)]
        reason: Option<String>,
    },
    /// Show recent evidence
    Log {
        topic: Option<String>,
        #[arg(short = 'n', default_value_t = 20)]
        n: usize,
        #[arg(long)]
        json: bool,
    },
    /// Write the resume note, this session's note, or a misconception
    #[command(subcommand)]
    Note(NoteCommand),
    /// Tell the learner something, from an agent session; prints the message id
    Say {
        /// The text; read from stdin when left out
        #[arg(allow_hyphen_values = true)]
        text: Option<String>,
        /// The examiner's feedback on its questions, which ends the exam
        #[arg(long)]
        results: bool,
        /// A file to show the learner, copied into the vault; give one per file. A line
        /// `![caption](name)` in the text places it there
        #[arg(long, value_name = "PATH", allow_hyphen_values = true)]
        attach: Vec<PathBuf>,
    },
    /// Ask the learner a question, from an agent session; prints the question's id
    Ask {
        /// The question; read from stdin when left out
        #[arg(allow_hyphen_values = true)]
        text: Option<String>,
        /// A file to show the learner, copied into the vault; give one per file. A line
        /// `![caption](name)` in the text places it there
        #[arg(long, value_name = "PATH", allow_hyphen_values = true)]
        attach: Vec<PathBuf>,
    },
    /// Deliver the learner's answer to the session that asked; for surfaces
    Reply {
        /// The id `opsi ask` printed
        ask: String,
        /// The answer; read from stdin when left out
        #[arg(allow_hyphen_values = true)]
        text: Option<String>,
        /// A file to send with it, copied into the vault for the session to read; give
        /// one per file. With files, the text may be left out
        #[arg(long, value_name = "PATH", allow_hyphen_values = true)]
        attach: Vec<PathBuf>,
        /// While the session is still working, wait up to this long for it to stop. opsi
        /// answers within this plus 18 seconds, whatever the session does
        #[arg(long, value_name = "SECONDS", default_value_t = 0)]
        wait: u64,
        #[arg(long)]
        json: bool,
    },
    /// Show what sessions told and asked the learner, and the replies
    Messages {
        /// Only this session's messages, by id
        #[arg(long)]
        session: Option<String>,
        /// Only messages after this one, and any earlier message, this one too, with a
        /// newer line since, such as a send's outcome; replace messages by id
        #[arg(long)]
        after: Option<String>,
        /// From a dean or tutor: the last 30 messages of the earlier session this one takes
        /// over from; 2 goes back to the session before that, and so on
        #[arg(
            long,
            value_name = "N",
            num_args = 0..=1,
            default_missing_value = "1",
            value_parser = clap::value_parser!(u32).range(1..),
            conflicts_with_all = ["session", "after", "json"]
        )]
        previous: Option<u32>,
        /// With --previous, every message of that session
        #[arg(long, requires = "previous")]
        all: bool,
        #[arg(long)]
        json: bool,
    },
    /// Ask an idle session, by id or name, to report through say or ask; answers within
    /// 18 seconds
    Poke { session: String },
    /// Deliver what the learner says unasked to a session, by id or name; for surfaces
    Tell {
        session: String,
        /// The message; read from stdin when left out
        #[arg(allow_hyphen_values = true)]
        text: Option<String>,
        /// A file to send with it, copied into the vault for the session to read; give
        /// one per file. With files, the text may be left out
        #[arg(long, value_name = "PATH", allow_hyphen_values = true)]
        attach: Vec<PathBuf>,
        /// While the session is still working, wait up to this long for it to stop. opsi
        /// answers within this plus 18 seconds, whatever the session does
        #[arg(long, value_name = "SECONDS", default_value_t = 0)]
        wait: u64,
        /// The run the message is for, by its start as `opsi sessions --json` gives it; a
        /// later run under the same id or name does not get it
        #[arg(long, value_name = "TIME")]
        run: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Queue a review lesson for a later sitting, or drop queued requests
    Recap {
        /// Subject to review
        topic: Option<String>,
        /// Lessons to go over
        nodes: Vec<String>,
        /// Remove queued review lessons (for this subject, or all when no subject is given)
        #[arg(long)]
        drop: bool,
    },
    /// Show a tutor briefing for a lesson or review sitting, without exam notes or rubrics
    Brief {
        /// Subject
        topic: String,
        /// One lesson, or several for a review lesson; defaults to the subject's next lesson
        nodes: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Write .opsimath/state.json
    State {
        #[arg(long)]
        json: bool,
    },
    /// Read the role prompts
    #[command(subcommand)]
    Role(RoleCommand),
    /// Install herdr-core templates for the roles
    #[command(subcommand)]
    Roles(RolesCommand),
    /// Start an agent session through hc; the dean takes a topic only for a placement check,
    /// and the examiner needs none
    Start {
        role: String,
        /// The subject; the examiner may take none: it takes every subject's queue. The dean
        /// takes one only with a lesson whose part's placement check the learner asks for
        topic: Option<String>,
        /// The lesson for a tutor, builder, or the dean's placement check; for a scout, the
        /// module to draft
        node: Option<String>,
        /// For a subject tutor (review lesson), the lessons to go over
        #[arg(long, num_args = 1..)]
        about: Vec<String>,
        #[arg(long)]
        dry_run: bool,
        /// Start this one session with another agent: a known name or a command
        #[arg(long)]
        with: Option<String>,
        /// Print the session and whether it was started or shown, or why not
        #[arg(long, conflicts_with = "dry_run")]
        json: bool,
    },
    /// Choose the agent CLIs that start sessions; without a terminal, show them
    #[command(name = "config")]
    Settings {
        #[command(subcommand)]
        command: Option<ConfigCommand>,
    },
    /// End this session, for a builder or scout whose session note is written
    End,
    /// Strike a session: none of its records count, and its notes are taken back (the dean)
    Strike {
        /// The session's id, or the name of an open one
        session: String,
        /// A time inside the run to strike, to the minute or second, when its id ran more
        /// than once
        #[arg(long)]
        since: Option<String>,
        /// Why, in words the learner is told
        #[arg(long)]
        reason: Option<String>,
    },
    /// List the live agent sessions of this vault
    Sessions {
        #[command(subcommand)]
        command: Option<SessionsCommand>,
        /// Recent sessions, closed ones too, with what each recorded
        #[arg(long)]
        past: bool,
        /// How many past sessions to list
        #[arg(short = 'n', default_value_t = 20, requires = "past")]
        n: usize,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum SessionsCommand {
    /// Bring a session of this vault to the front, by id or name
    Focus {
        session: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    /// Print the command line each role starts with, the learner channel and the host;
    /// outside a vault, the known agents
    Show {
        #[arg(long)]
        json: bool,
    },
    /// Set the agent CLI for every role: a known name or a command
    Agent {
        agent: String,
        /// The model, for a known agent whose model flag opsi knows
        #[arg(long)]
        model: Option<String>,
    },
    /// Set one role's own command or agent, or remove it with --default
    Role {
        role: String,
        command: Option<String>,
        /// A known agent, whose command opsi builds
        #[arg(long, conflicts_with_all = ["command", "default"])]
        agent: Option<String>,
        /// The model, with --agent
        #[arg(long, requires = "agent")]
        model: Option<String>,
        #[arg(long, conflicts_with = "command")]
        default: bool,
    },
    /// Turn the learner channel on or off; without either, say what it is
    Channel {
        state: Option<Switch>,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Clone, Copy, clap::ValueEnum)]
enum Switch {
    On,
    Off,
}

#[derive(Subcommand)]
enum NoteCommand {
    /// Replace <topic>/resume.md with the note on stdin, at most 8 lines
    Resume { topic: String },
    /// Write this session's note in <topic>/sessions/ from stdin, replacing its earlier version
    Session {
        topic: String,
        /// The node or module id in the file name
        #[arg(long)]
        name: Option<String>,
    },
    /// Append the learner's words to <topic>/misconceptions.md
    Misconception {
        topic: String,
        node: String,
        #[arg(required = true, num_args = 1..)]
        words: Vec<String>,
    },
}

#[derive(Subcommand)]
enum TopicCommand {
    /// Create a topic from the templates
    New {
        name: String,
        /// What to show the topic as, where its name would read badly; sets it on an
        /// existing topic too
        #[arg(long)]
        title: Option<String>,
    },
    /// Keep a topic out of the learner's days: for today, until a day, or until resumed
    Hold {
        name: String,
        /// Until tomorrow
        #[arg(long, conflicts_with = "until")]
        today: bool,
        /// The day the topic comes back, such as 2026-12-01
        #[arg(long)]
        until: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// End a topic's hold
    Resume {
        name: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum GraphCommand {
    /// Report errors and warnings in graph.toml
    Lint { topic: Option<String> },
}

#[derive(Subcommand)]
enum RoleCommand {
    /// List the roles
    List,
    /// Print a role prompt, or with `drawing`, how to render a picture
    Show { role: String },
    /// Make the calling agent session the dean
    Claim { role: String },
    /// Stop being the dean; the session's terminal stays open
    Release,
}

#[derive(Subcommand)]
enum RolesCommand {
    /// Write ~/.config/herdr-core/templates/opsi-<role>.md (no template for dean)
    Install {
        #[arg(long)]
        dry_run: bool,
        #[arg(long)]
        overwrite: bool,
    },
}

#[derive(Args)]
struct RecordArgs {
    topic: String,
    node: String,
    /// diagnostic, lesson, practice, lab, review, gate or teach
    kind: String,
    /// again, hard, good, easy, pass or fail
    grade: Option<String>,
    #[arg(long)]
    level: Option<u8>,
    #[arg(long)]
    assisted: bool,
    /// dean, examiner, tutor or learner
    #[arg(long)]
    grader: Option<String>,
    #[arg(long)]
    question: Option<String>,
    #[arg(long)]
    note: Option<String>,
    /// Print the record's outcome as JSON
    #[arg(long)]
    json: bool,
}

/// The agent manual `opsi --skill` prints.
const SKILL: &str = include_str!("../skills/opsimath/SKILL.md");

pub fn run() -> Result<i32> {
    let cli = Cli::parse();
    if let Some(root) = cli.vault {
        vault::choose(root);
    }
    if cli.skill && cli.command.is_some() {
        bail!("--skill takes no command: run `opsi --skill` on its own");
    }
    let Some(command) = cli.command else {
        if cli.skill {
            print!("{SKILL}");
            return Ok(0);
        }
        Cli::command().print_help().context("printing help")?;
        return Ok(2);
    };
    let reads_instructions = matches!(command, Command::Role(RoleCommand::Show { .. }));
    let code = match command {
        Command::Init {
            dir,
            start,
            agent,
            model,
            channel,
            json,
        } => init(
            dir,
            start,
            Choice {
                agent: agent.as_deref(),
                model: model.as_deref(),
                channel,
            },
            json,
        ),
        Command::Topic(TopicCommand::New { name, title }) => topic_new(&name, title.as_deref()),
        Command::Topic(TopicCommand::Hold {
            name,
            today,
            until,
            json,
        }) => topic_hold(&name, today, until.as_deref(), json),
        Command::Topic(TopicCommand::Resume { name, json }) => topic_resume(&name, json),
        Command::Graph(GraphCommand::Lint { topic }) => lint(topic.as_deref()),
        Command::Map { topic, json } => map(topic.as_deref(), json),
        Command::Today {
            minutes,
            hours,
            more,
            json,
        } => today(minutes, hours, more, json),
        Command::Week { json } => week(json),
        Command::Due { json } => due(json),
        Command::Resources { topic, node, json } => resources(&topic, node.as_deref(), json),
        Command::Record(args) => record_command(args),
        Command::Check {
            topic,
            node,
            assisted,
            no_record,
            json,
        } => check(&topic, &node, assisted, no_record, json),
        Command::Lab { topic, node, json } => lab(&topic, &node, json),
        Command::Override {
            topic,
            node,
            level,
            note,
        } => override_level(topic, node, level, note),
        Command::Appeal {
            topic,
            node,
            objection,
        } => appeal_command(&topic, &node, objection),
        Command::Rule {
            topic,
            node,
            ruling,
            reason,
        } => rule_command(&topic, &node, &ruling, reason),
        Command::Log { topic, n, json } => log(topic.as_deref(), n, json),
        Command::Note(command) => note_command(command),
        Command::Say {
            text,
            results,
            attach,
        } => post(channel::Kind::Say, results, text, &attach),
        Command::Ask { text, attach } => post(channel::Kind::Ask, false, text, &attach),
        Command::Reply {
            ask,
            text,
            attach,
            wait,
            json,
        } => reply(&ask, text, &attach, wait, json),
        Command::Messages {
            previous: Some(back),
            all,
            ..
        } => previous_messages(back, all),
        Command::Messages {
            session,
            after,
            json,
            ..
        } => messages(session.as_deref(), after.as_deref(), json),
        Command::Poke { session } => poke(&session),
        Command::Tell {
            session,
            text,
            attach,
            wait,
            run,
            json,
        } => tell(&session, run.as_deref(), text, &attach, wait, json),
        Command::Recap { topic, nodes, drop } => recap_command(topic.as_deref(), &nodes, drop),
        Command::Brief { topic, nodes, json } => brief_command(&topic, &nodes, json),
        Command::State { json } => state_command(json),
        Command::Role(RoleCommand::List) => role_list(),
        Command::Role(RoleCommand::Show { role }) => role_show(&role),
        Command::Role(RoleCommand::Claim { role }) => role_claim(&role),
        Command::Role(RoleCommand::Release) => role_release(),
        Command::Roles(RolesCommand::Install { dry_run, overwrite }) => {
            roles_install(dry_run, overwrite)
        }
        Command::Start {
            role,
            topic,
            node,
            about,
            dry_run,
            with,
            json,
        } => {
            let started = Vault::find().and_then(|vault| {
                start(
                    &vault,
                    &role,
                    topic.as_deref(),
                    node.as_deref(),
                    &about,
                    dry_run,
                    with.as_deref(),
                    json,
                )
            });
            match started {
                Err(err) if json => {
                    let lesson = session::lesson(&role, node.as_deref());
                    let mut view = StartView::new(&role, topic.as_deref(), lesson);
                    view.reason = Some(format!("{err:#}"));
                    print_json(&view)?;
                    Ok(1)
                }
                other => other,
            }
        }
        Command::Settings { command } => match command {
            None => config_wizard(),
            Some(ConfigCommand::Show { json }) => config_show(Vault::find_if_any()?.as_ref(), json),
            Some(ConfigCommand::Agent { agent, model }) => config_agent(&agent, model.as_deref()),
            Some(ConfigCommand::Role {
                role,
                command,
                agent,
                model,
                default,
            }) => {
                let command = match agent {
                    Some(name) => RoleSetting::Agent(name, model),
                    None if default => RoleSetting::Default,
                    None => RoleSetting::Own(command),
                };
                config_role(&role, command)
            }
            Some(ConfigCommand::Channel { state, json }) => config_channel(state, json),
        },
        Command::End => end_session(),
        Command::Strike {
            session,
            since,
            reason,
        } => strike_command(&session, since.as_deref(), reason),
        Command::Sessions {
            command,
            past,
            n,
            json,
        } => match command {
            Some(_) if past => bail!("--past lists past sessions, so it takes no subcommand"),
            None if past => past_sessions(n, json),
            None => sessions(json),
            Some(SessionsCommand::Focus { session, json }) => focus(&session, json),
        },
    }?;
    if code == 0
        && !reads_instructions
        && let Some(line) = instructions::notice()
    {
        eprintln!("{line}");
    }
    Ok(code)
}

fn print_json<T: Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn print_scaffold(scaffold: &Scaffold) {
    for path in &scaffold.created {
        println!("created {}", path.display());
    }
    for path in &scaffold.kept {
        println!("kept    {}", path.display());
    }
}

/// What `opsi init` is told to set, so that it need not ask.
struct Choice<'a> {
    agent: Option<&'a str>,
    model: Option<&'a str>,
    channel: bool,
}

/// What `opsi init --json` prints.
#[derive(Serialize)]
struct InitView {
    /// The folder held `opsimath.toml` before: init kept every file in it.
    existed: bool,
    created: Vec<PathBuf>,
    kept: Vec<PathBuf>,
    /// A known agent picked because it is the only one on PATH, when no agent was given.
    picked: Option<String>,
    settings: setup::View,
}

fn init(dir: Option<PathBuf>, start_dean: bool, choice: Choice, json: bool) -> Result<i32> {
    let dir = match (dir, vault::chosen()) {
        (Some(dir), Some(chosen)) if !same_dir(&dir, chosen) => bail!(
            "--vault names {} but init was given {}; give one of them",
            chosen.display(),
            dir.display()
        ),
        (Some(dir), _) => dir,
        (None, Some(chosen)) => chosen.to_path_buf(),
        (None, None) => PathBuf::from("."),
    };
    let path = dir.join(vault::CONFIG_FILE);
    let existed = path.is_file();
    // Checked before anything is written, so a refused model leaves no half-made vault.
    let agent_change = match choice.agent {
        Some(name) => {
            let (command, unattended) = agent::choice_with_model(name, choice.model)?;
            Some(Change::Agent {
                command,
                unattended,
            })
        }
        None => None,
    };
    let scaffold = vault::init(&dir)?;
    if !json {
        print_scaffold(&scaffold);
        if existed {
            println!("{} is a vault already; init kept its files.", dir.display());
        }
    }
    // Asking needs a person at a terminal, and one who has not given the agent already.
    let interactive = !json
        && choice.agent.is_none()
        && std::io::stdin().is_terminal()
        && std::io::stdout().is_terminal();
    let config = Vault::open(&dir)?.config;
    let mut changes = Vec::new();
    if choice.channel {
        changes.push(Change::Channel(true));
    }
    let mut picked = None;
    if let Some(change) = agent_change {
        changes.push(change);
    } else if config.agent.command.is_none() {
        if interactive {
            println!();
            changes.extend(setup::wizard(
                &mut std::io::stdin().lock(),
                &mut std::io::stdout(),
                &config,
                session::on_path,
            )?);
        } else if let Some(known) = only_installed_agent() {
            changes.push(Change::Agent {
                command: known.command.to_string(),
                unattended: known.unattended.to_string(),
            });
            picked = Some(known);
        }
    }
    config::save(&path, &changes)?;
    let vault = Vault::open(&dir)?;

    if json {
        print_json(&InitView {
            existed,
            created: scaffold.created,
            kept: scaffold.kept,
            picked: picked.map(|known| known.name.to_string()),
            settings: setup::view(Some(&vault), session::on_path),
        })?;
        return Ok(0);
    }
    if choice.agent.is_some() {
        print!(
            "{}",
            setup::show_text(&setup::role_lines(&vault.config, session::on_path))
        );
    } else if let Some(known) = picked {
        println!(
            "\nSessions start with {} (`{}`), the only known agent CLI on PATH. `opsi config` changes it.",
            known.label, known.name
        );
    } else if vault.config.agent.command.is_none() && !interactive {
        println!(
            "\nNo agent CLI is set. Run `opsi config agent <name>` with one of {} (or a command) before sessions can start.",
            agent::known_names()
        );
    }
    if choice.channel {
        println!("The learner channel is {}.", setup::channel_text(true));
    }
    let start_now = if start_dean {
        true
    } else if interactive && host::find().is_some() {
        ask("Start the dean session now? [Y/n] ")?
    } else {
        false
    };
    if start_now {
        return start(&vault, session::DEAN, None, None, &[], false, None, false);
    }
    println!(
        "\nNext: in {}, run `opsi start dean`, or open any agent there, which claims the dean role.",
        dir.display()
    );
    Ok(0)
}

/// The one known agent on PATH, if there is exactly one.
fn only_installed_agent() -> Option<&'static agent::Known> {
    let mut installed = Vec::new();
    for known in &agent::KNOWN {
        if let Some(program) = agent::program(known.command)
            && session::on_path(&program)
        {
            installed.push(known);
        }
    }
    match installed.as_slice() {
        [known] => Some(known),
        _ => None,
    }
}

fn config_wizard() -> Result<i32> {
    let vault = Vault::find()?;
    let interactive = std::io::stdin().is_terminal() && std::io::stdout().is_terminal();
    if !interactive {
        return config_show(Some(&vault), false);
    }
    let changes = setup::wizard(
        &mut std::io::stdin().lock(),
        &mut std::io::stdout(),
        &vault.config,
        session::on_path,
    )?;
    if changes.is_empty() {
        println!("Nothing changed.");
        return Ok(0);
    }
    let path = vault.root.join(vault::CONFIG_FILE);
    config::save(&path, &changes)?;
    println!("Saved to {}.", path.display());
    Ok(0)
}

fn config_show(vault: Option<&Vault>, json: bool) -> Result<i32> {
    let view = setup::view(vault, session::on_path);
    if json {
        print_json(&view)?;
    } else {
        print!("{}", setup::view_text(&view));
    }
    Ok(0)
}

fn config_agent(choice: &str, model: Option<&str>) -> Result<i32> {
    let vault = Vault::find()?;
    let (command, unattended) = agent::choice_with_model(choice, model)?;
    save_and_show(
        &vault.root.join(vault::CONFIG_FILE),
        &[Change::Agent {
            command,
            unattended,
        }],
    )?;
    Ok(0)
}

/// What `opsi config role` sets a role to.
enum RoleSetting {
    /// A command as typed, or None when none was given.
    Own(Option<String>),
    /// A known agent, with a model or without.
    Agent(String, Option<String>),
    /// Back to the vault's default.
    Default,
}

fn config_role(role: &str, choice: RoleSetting) -> Result<i32> {
    let vault = Vault::find()?;
    if !config::ROLE_NAMES.contains(&role) {
        bail!(
            "no role {role:?}; the roles are {}",
            config::ROLE_NAMES.join(", ")
        );
    }
    let command = match choice {
        RoleSetting::Default => None,
        RoleSetting::Own(Some(command)) => {
            if agent::split(&command)?.is_empty() {
                bail!("the command is empty");
            }
            Some(command)
        }
        RoleSetting::Own(None) => bail!(
            "give the command, quoted, or --agent <name>, or --default to remove the role's own"
        ),
        RoleSetting::Agent(name, model) => {
            let (command, unattended) = agent::commands(name.trim(), model.as_deref())?;
            if config::UNATTENDED_ROLES.contains(&role) {
                Some(unattended)
            } else {
                Some(command)
            }
        }
    };
    let change = Change::Role {
        role: role.to_string(),
        command,
    };
    save_and_show(&vault.root.join(vault::CONFIG_FILE), &[change])?;
    Ok(0)
}

fn config_channel(state: Option<Switch>, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let path = vault.root.join(vault::CONFIG_FILE);
    let on = match state {
        Some(state) => {
            let on = matches!(state, Switch::On);
            config::save(&path, &[Change::Channel(on)])?;
            Config::load(&path)?.learner.channel
        }
        None => vault.config.learner.channel,
    };
    if json {
        print_json(&serde_json::json!({ "channel": on }))?;
    } else {
        println!("The learner channel is {}.", setup::channel_text(on));
    }
    Ok(0)
}

/// Saves the changes, then prints what `opsi config show` prints for the saved file.
fn save_and_show(path: &Path, changes: &[Change]) -> Result<()> {
    config::save(path, changes)?;
    let config = Config::load(path)?;
    print!(
        "{}",
        setup::show_text(&setup::role_lines(&config, session::on_path))
    );
    Ok(())
}

/// Asks a yes/no question where yes is the default.
fn ask(question: &str) -> Result<bool> {
    print!("{question}");
    std::io::stdout().flush().context("writing to stdout")?;
    let mut answer = String::new();
    let read = std::io::stdin()
        .read_line(&mut answer)
        .context("reading the answer")?;
    if read == 0 {
        return Ok(false);
    }
    let answer = answer.trim().to_ascii_lowercase();
    Ok(answer.is_empty() || answer == "y" || answer == "yes")
}

fn topic_new(name: &str, title: Option<&str>) -> Result<i32> {
    let vault = Vault::find()?;
    print_scaffold(&vault.create_topic(name, title)?);
    if let Some(title) = title {
        println!("{name} shows as {}", title.trim());
    }
    Ok(0)
}

/// What `topic hold` and `topic resume` left.
#[derive(Serialize)]
struct HoldView {
    topic: String,
    title: String,
    held: bool,
    until: Option<NaiveDate>,
}

fn topic_hold(name: &str, today: bool, until: Option<&str>, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let until = match (today, until) {
        (true, _) => now.date_naive().succ_opt(),
        (false, Some(text)) => {
            let day = NaiveDate::parse_from_str(text, "%Y-%m-%d")
                .with_context(|| format!("--until takes a day such as 2026-12-01, not {text:?}"))?;
            if day <= now.date_naive() {
                bail!("{day} is not after today; the subject comes back on the day given");
            }
            Some(day)
        }
        (false, None) => None,
    };
    vault.set_hold(name, Some(&Hold { until }))?;
    print_hold(&vault, name, now, json)
}

fn topic_resume(name: &str, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    vault.set_hold(name, None)?;
    print_hold(&vault, name, clock::now()?, json)
}

fn print_hold(vault: &Vault, name: &str, now: Time, json: bool) -> Result<i32> {
    let topic = vault.load_topic(name)?;
    let hold = topic.hold(now);
    let view = HoldView {
        topic: topic.name.clone(),
        title: topic.title().to_string(),
        held: hold.is_some(),
        until: hold.and_then(|hold| hold.until),
    };
    if json {
        print_json(&view)?;
    } else if let Some(hold) = hold {
        println!(
            "{} is on hold {}",
            view.title,
            render::hold_text(hold.until)
        );
    } else {
        println!("{} is back", view.title);
    }
    Ok(0)
}

fn lint(only: Option<&str>) -> Result<i32> {
    let vault = Vault::find()?;
    let topics = vault.load_topics()?;
    let graphs: BTreeMap<&str, &Graph> = topics
        .iter()
        .map(|topic| (topic.name.as_str(), &topic.graph))
        .collect();
    let selected = select(&topics, only)?;
    let mut errors = 0;
    let mut warnings = 0;
    for topic in selected {
        let mut result = graph::lint(&topic.name, &graphs);
        let mut orphans = BTreeSet::new();
        for record in &topic.records {
            if topic.graph.node(&record.node).is_none() {
                orphans.insert(record.node.as_str());
            }
        }
        for orphan in orphans {
            result.warnings.push(format!(
                "log.jsonl has records for {orphan}, which is not in the graph"
            ));
        }
        let listed = resources::read(topic)?;
        for heading in resources::unknown_headings(&topic.name, &topic.graph, &listed) {
            result.warnings.push(format!(
                "resources.md has a section for {heading}, which is not in the graph"
            ));
        }
        for error in &result.errors {
            println!("{}: error: {error}", topic.name);
        }
        for warning in &result.warnings {
            println!("{}: warning: {warning}", topic.name);
        }
        errors += result.errors.len();
        warnings += result.warnings.len();
    }
    println!(
        "{}, {}",
        render::count(errors, "error"),
        render::count(warnings, "warning")
    );
    Ok(if errors > 0 { 1 } else { 0 })
}

fn select<'a>(topics: &'a [Topic], only: Option<&str>) -> Result<Vec<&'a Topic>> {
    if let Some(name) = only {
        vault::check_topic_name(name)?;
    }
    let mut selected = Vec::new();
    for topic in topics {
        if only.is_none_or(|name| name == topic.name) {
            selected.push(topic);
        }
    }
    if let Some(name) = only
        && selected.is_empty()
    {
        bail!("no subject {name:?} in this vault");
    }
    Ok(selected)
}

struct Loaded {
    vault: Vault,
    topics: Vec<Topic>,
    state: state::State,
    now: Time,
}

fn load() -> Result<Loaded> {
    let vault = Vault::find()?;
    let topics = vault.load_topics()?;
    let now = clock::now()?;
    let state = state::derive(&topics, &vault.config, now);
    Ok(Loaded {
        vault,
        topics,
        state,
        now,
    })
}

fn map(only: Option<&str>, json: bool) -> Result<i32> {
    let loaded = load()?;
    let mut views = Vec::new();
    for topic in select(&loaded.topics, only)? {
        views.push(render::topic_view(
            topic,
            &loaded.state,
            &loaded.vault.config,
            loaded.now,
        ));
    }
    if json {
        print_json(&views)?;
        return Ok(0);
    }
    if views.is_empty() {
        println!("No subjects yet. `opsi topic new <name>` creates one.");
    }
    for (index, view) in views.iter().enumerate() {
        if index > 0 {
            println!();
        }
        print!("{}", render::map_text(view));
    }
    Ok(0)
}

fn today(minutes: Option<u32>, hours: Option<f64>, more: Option<u32>, json: bool) -> Result<i32> {
    let loaded = load()?;
    let config = &loaded.vault.config;
    let keys = plan::lessons_to_measure(&loaded.topics, &loaded.state, config, loaded.now);
    // The plan stands without what lessons have taken, so a runs or messages file that
    // cannot be read leaves every lesson its whole estimate.
    let taken = pace::taken(&loaded.vault, &loaded.topics, &keys, loaded.now).unwrap_or_default();
    let examiner_minutes =
        pace::examiner_today(&loaded.vault, &loaded.topics, loaded.now).unwrap_or(None);
    let mut requested = minutes;
    if let Some(more) = more {
        if !(1..=1440).contains(&more) {
            bail!("--more takes from 1 minute to 24 hours: 1 to 1440");
        }
        let done = plan::today(
            &loaded.topics,
            &loaded.state,
            config,
            loaded.now,
            0,
            &taken,
            examiner_minutes,
        )?;
        // A lesson under way has used part of what the day charges it, so the minutes from
        // now leave it only what is left of it.
        let used = done.minutes_done + done.minutes_under_way;
        if used + more > 1440 {
            bail!(
                "{}",
                more_refusal(done.minutes_done, done.minutes_under_way)
            );
        }
        requested = Some(used + more);
    }
    if let Some(hours) = hours {
        // NaN fails both comparisons, so it is refused too.
        if !(hours * 60.0 >= 0.5 && hours <= 24.0) {
            bail!("--hours takes from 1 minute to 24 hours, such as 1.5");
        }
        requested = Some((hours * 60.0).round() as u32);
    }
    if minutes.is_some_and(|minutes| !(1..=1440).contains(&minutes)) {
        bail!("--minutes takes from 1 minute to 24 hours: 1 to 1440");
    }
    if let Some(minutes) = requested {
        loaded.vault.set_day(&plan::Day {
            date: loaded.now.date_naive(),
            minutes,
        })?;
    }
    let day = loaded.vault.day();
    let requests = loaded.vault.recap_requests();
    let budget = plan::day_budget(config, loaded.now, requested, day.as_ref())?;
    let today = plan::today_with_requests(
        &loaded.topics,
        &loaded.state,
        config,
        loaded.now,
        budget,
        &taken,
        examiner_minutes,
        &requests,
    )?;
    if json {
        print_json(&today)?;
    } else {
        print!("{}", render::today_text(&today));
    }
    Ok(0)
}

fn recap_command(topic: Option<&str>, nodes: &[String], drop: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let mut requests = Vec::new();
    for req in vault.recap_requests() {
        let Ok(loaded) = vault.load_topic(&req.topic) else {
            continue;
        };
        let remaining: Vec<String> = plan::open_recap_nodes(&loaded, &req)
            .into_iter()
            .map(|key| {
                key.split_once('/')
                    .map_or(key.clone(), |(_, id)| id.to_string())
            })
            .collect();
        if !remaining.is_empty() {
            requests.push(plan::RecapRequest {
                topic: req.topic,
                nodes: remaining,
                requested_at: req.requested_at,
            });
        }
    }
    if drop {
        let before = requests.clone();
        if let Some(topic) = topic {
            if nodes.is_empty() {
                requests.retain(|r| r.topic != topic);
            } else {
                for request in &mut requests {
                    if request.topic == topic {
                        request.nodes.retain(|id| !nodes.contains(id));
                    }
                }
                requests.retain(|r| !r.nodes.is_empty());
            }
        } else {
            requests.clear();
        }
        vault.set_recap_requests(&requests)?;
        if requests == before {
            println!("No review lessons queued.");
        } else {
            println!("Dropped queued review lessons.");
        }
        return Ok(0);
    }
    let Some(topic_name) = topic else {
        if requests.is_empty() {
            println!("No review lessons queued.");
        } else {
            for req in &requests {
                println!("{}  {}", req.topic, req.nodes.join(" "));
            }
        }
        return Ok(0);
    };
    if nodes.is_empty() {
        bail!("give at least one lesson: `opsi recap <topic> <node>...`");
    }
    let loaded = vault.load_topic(topic_name)?;
    let mut unique = Vec::new();
    for id in nodes {
        if loaded.graph.node(id).is_none() {
            bail!(
                "subject {topic_name} has no lesson {id:?}; `opsi map {topic_name}` lists its \
                 lessons"
            );
        }
        if !unique.contains(id) {
            unique.push(id.clone());
        }
    }
    for request in &mut requests {
        if request.topic == topic_name {
            request.nodes.retain(|id| !unique.contains(id));
        }
    }
    requests.retain(|r| !r.nodes.is_empty());
    requests.push(plan::RecapRequest {
        topic: topic_name.to_string(),
        nodes: unique.clone(),
        requested_at: now,
    });
    vault.set_recap_requests(&requests)?;
    println!(
        "Queued review lesson for {topic_name}: {}",
        unique.join(", ")
    );
    Ok(0)
}

fn brief_command(topic: &str, nodes: &[String], json: bool) -> Result<i32> {
    let loaded = load()?;
    let brief = crate::brief::build(
        &loaded.vault,
        &loaded.topics,
        &loaded.state,
        &loaded.vault.config,
        loaded.now,
        topic,
        nodes,
    )?;
    if json {
        print_json(&brief)?;
    } else {
        print!("{}", crate::brief::text(&brief));
    }
    Ok(0)
}

fn week(json: bool) -> Result<i32> {
    let loaded = load()?;
    let week = plan::week(
        &loaded.topics,
        &loaded.state,
        &loaded.vault.config,
        loaded.now,
    )?;
    if json {
        print_json(&week)?;
    } else {
        print!("{}", render::week_text(&week));
    }
    Ok(0)
}

fn due(json: bool) -> Result<i32> {
    let loaded = load()?;
    let items = render::due_items(&loaded.topics, &loaded.state, loaded.now);
    if json {
        print_json(&items)?;
    } else {
        print!("{}", render::due_text(&items));
    }
    Ok(0)
}

fn resources(topic_name: &str, node: Option<&str>, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let topic = vault.load_topic(topic_name)?;
    if let Some(node) = node
        && topic.graph.node(node).is_none()
    {
        bail!("subject {topic_name} has no lesson {node:?}");
    }
    let listed = resources::read(&topic)?;
    let sections = resources::sections(&topic.name, &topic.graph, &listed, node);
    if json {
        print_json(&sections)?;
    } else {
        print!("{}", resources::text(&sections));
    }
    Ok(0)
}

fn record_command(args: RecordArgs) -> Result<i32> {
    let kind = Kind::parse(&args.kind)?;
    if kind == Kind::Override {
        bail!("use `opsi override <topic> <node> <level> --note TEXT` to set a level by hand");
    }
    let grade = match &args.grade {
        Some(text) => Some(Grade::parse(text)?),
        None => None,
    };
    let grader = match &args.grader {
        Some(text) => Some(Grader::parse(text)?),
        None => None,
    };
    if grader == Some(Grader::Machine) {
        bail!(
            "only `opsi check` records a machine grade, because it runs the checker. Run \
             `opsi check {} {}`, or record the lab with the grade you saw",
            args.topic,
            args.node
        );
    }
    let request = Request {
        topic: args.topic,
        node: args.node,
        kind,
        grade,
        level: args.level,
        assisted: args.assisted,
        grader,
        question: args.question,
        note: args.note,
    };
    append(request, args.json)
}

fn override_level(topic: String, node: String, level: u8, note: String) -> Result<i32> {
    let request = Request {
        topic,
        node,
        kind: Kind::Override,
        grade: None,
        level: Some(level),
        assisted: false,
        grader: Some(Grader::Learner),
        question: None,
        note: Some(note),
    };
    append(request, false)
}

/// What `opsi record --json` prints.
#[derive(Serialize)]
struct RecordView {
    /// The lesson, as a `topic/id` key.
    node: String,
    outcome: lab::LevelLine,
    notes: Vec<String>,
    warnings: Vec<String>,
}

fn append(request: Request, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let topic = request.topic.clone();
    let source = source(&vault)?;
    let record = record::build(request, &source, now);
    let outcome = record::append(&vault, &topic, &record, now, source.run.as_ref())?;
    if json {
        print_json(&RecordView {
            node: outcome.key.clone(),
            outcome: outcome.level_line(),
            notes: outcome.notes.clone(),
            warnings: outcome.warnings.clone(),
        })?;
    } else {
        print_outcome(&outcome);
    }
    let told = tutor_lines(&vault, &topic, &record, &outcome, source.run.as_ref(), now);
    tell_tutor(&told);
    Ok(0)
}

/// What a tutor is told after it recorded `record`: what its lesson has taken and missed.
/// The record is in whatever this finds, so a failure here changes nothing the command did.
fn tutor_lines(
    vault: &Vault,
    topic: &str,
    record: &Record,
    outcome: &Outcome,
    run: Option<&Entry>,
    now: Time,
) -> Vec<String> {
    let messages = outcome.messages.as_deref().unwrap_or_default();
    pace::lines(vault, &outcome.topics, messages, topic, record, run, now).unwrap_or_default()
}

/// Writes the lines on stderr, after the command's own output.
fn tell_tutor(lines: &[String]) {
    for line in lines {
        eprintln!("{line}");
    }
}

fn appeal_command(topic: &str, node: &str, objection: Option<String>) -> Result<i32> {
    let vault = Vault::find()?;
    let records = vault.load_topic(topic)?.records;
    let objection = text_or_stdin(objection, "objection")?;
    let now = clock::now()?;
    let source = source(&vault)?;
    let latest = appeal::latest_exam(&records, node);
    let record = Record {
        ts: now,
        node: node.to_string(),
        kind: Kind::Appeal,
        grade: None,
        level: None,
        assisted: false,
        grader: Grader::Learner,
        session: source.session.clone(),
        role: source.role.clone(),
        question: None,
        note: Some(objection.trim().to_string()),
        of: latest.map(|record| record.ts),
        ruling: None,
        struck: None,
        message: None,
        since: None,
        until: None,
        run: source.run.as_ref().map(|run| run.started),
    };
    let outcome = record::append(&vault, topic, &record, now, source.run.as_ref())?;
    for warning in &outcome.warnings {
        eprintln!("warning: {warning}");
    }
    if let Some(latest) = latest {
        println!(
            "{}: the {} of {}, graded {}, is under appeal; the dean rules on it",
            outcome.key,
            latest.kind.word(),
            record::when(latest.ts, now),
            latest.grade.map_or("-", Grade::name)
        );
    }
    Ok(0)
}

fn rule_command(topic: &str, node: &str, ruling: &str, reason: Option<String>) -> Result<i32> {
    let ruling = Ruling::parse(ruling)?;
    let vault = Vault::find()?;
    let records = vault.load_topic(topic)?.records;
    let now = clock::now()?;
    let source = source(&vault)?;
    let open = appeal::open_on(&records, node);
    let record = Record {
        ts: now,
        node: node.to_string(),
        kind: Kind::Ruling,
        grade: None,
        level: None,
        assisted: false,
        grader: Grader::Dean,
        session: source.session.clone(),
        role: source.role.clone(),
        question: None,
        note: reason.map(|reason| reason.trim().to_string()),
        of: open.map(|open| open.of.ts),
        ruling: Some(ruling),
        struck: None,
        message: None,
        since: None,
        until: None,
        run: source.run.as_ref().map(|run| run.started),
    };
    let outcome = record::append(&vault, topic, &record, now, source.run.as_ref())?;
    if let Some(open) = open {
        let effect = match ruling {
            Ruling::Upheld => "stands as graded",
            Ruling::Regraded => "counts as passed",
            Ruling::SetAside => "counts for nothing",
        };
        println!(
            "{}: appeal {}; the {} of {} {effect}",
            outcome.key,
            ruling.word(),
            open.of.kind.word(),
            record::when(open.of.ts, now)
        );
    }
    print_outcome(&outcome);
    Ok(0)
}

fn print_outcome(outcome: &Outcome) {
    for note in &outcome.notes {
        eprintln!("note: {note}");
    }
    for warning in &outcome.warnings {
        eprintln!("warning: {warning}");
    }
    println!("{}", outcome.line());
}

fn check(topic: &str, node: &str, assisted: bool, no_record: bool, json: bool) -> Result<i32> {
    let mut view = lab::CheckView::new(topic, node, assisted);
    let checked = run_check(&mut view, topic, node, no_record, json);
    if !json {
        return checked;
    }
    let code = match checked {
        Ok(_) if view.passed => 0,
        Ok(_) => 1,
        Err(err) => {
            view.error = Some(format!("{err:#}"));
            view.unrecorded.get_or_insert(lab::Unrecorded::CouldNotRun);
            2
        }
    };
    print_json(&view)?;
    Ok(code)
}

/// Runs the check of `view`'s lesson and records it, filling `view` as it goes, and gives
/// the checker's exit code. On an error, `view` holds how far the check got.
fn run_check(
    view: &mut lab::CheckView,
    topic_name: &str,
    node_id: &str,
    no_record: bool,
    json: bool,
) -> Result<i32> {
    let assisted = view.assisted;
    let vault = Vault::find()?;
    let topics = vault.load_topics()?;
    let Some(topic) = topics.iter().find(|t| t.name == topic_name) else {
        bail!("no subject {topic_name:?} in this vault");
    };
    let Some(node) = topic.graph.node(node_id) else {
        bail!("subject {topic_name} has no lesson {node_id:?}");
    };
    if !graph::is_slug(node_id) {
        bail!(
            "lesson id {node_id:?} cannot name a lab folder: {}. Fix it in graph.toml; \
             `opsi graph lint {topic_name}` lists what else needs fixing",
            graph::SLUG_RULE
        );
    }
    let Some(command) = node.check_cmd.clone() else {
        bail!("{topic_name}/{node_id} has no check_cmd in graph.toml");
    };
    let folder = topic.dir.join("labs").join(node_id);
    if !folder.is_dir() {
        bail!(
            "{} does not exist; the builder creates the lab",
            folder.display()
        );
    }

    let now = clock::now()?;
    let source = source(&vault)?;
    let draft = |grade: Grade, now: Time| {
        let request = Request {
            topic: topic_name.to_string(),
            node: node_id.to_string(),
            kind: Kind::Lab,
            grade: Some(grade),
            level: None,
            assisted,
            grader: Some(Grader::Machine),
            question: None,
            note: Some(format!("check_cmd: {command}")),
        };
        record::build(request, &source, now)
    };
    if !no_record {
        let state = state::derive(&topics, &vault.config, now);
        let record = draft(Grade::Good, now);
        let allowed = record::validate(
            &topics,
            &state,
            &vault.config,
            topic_name,
            &record,
            source.run.as_ref(),
        )
        .and_then(|_| match &source.run {
            Some(run) => record::check_own_lesson(run, topic_name, &record),
            None => Ok(()),
        });
        if let Err(err) = allowed {
            view.unrecorded = Some(lab::Unrecorded::Refused);
            return Err(err);
        }
    }

    let (status, output) = lab::run(&command, &folder, json)?;
    view.exit = status.code();
    view.passed = status.success();
    let Some(code) = status.code() else {
        bail!(
            "the checker was stopped by a signal before it finished: `{command}` in {}. \
             Run the check again; nothing was recorded",
            folder.display()
        );
    };
    // sh exits 126 when the command is not executable and 127 when it is not found.
    if code == 126 || code == 127 {
        let reason = if code == 126 {
            "not executable"
        } else {
            "not found"
        };
        bail!(
            "the checker could not run: `{command}` in {} exited {code} ({reason}). \
             Fix check_cmd or the lab; nothing was recorded",
            folder.display()
        );
    }
    view.ran = true;
    let grade = if status.success() {
        say(json, "check passed");
        Grade::Good
    } else {
        say(json, &format!("check failed (exit {code})"));
        Grade::Again
    };

    let now = clock::now()?;
    let mut outcome = None;
    let mut told = Vec::new();
    let mut held = None;
    let mut failure = None;
    if no_record {
        view.unrecorded = Some(lab::Unrecorded::NoRecord);
    } else {
        let record = draft(grade, now);
        match record::append(&vault, topic_name, &record, now, source.run.as_ref()) {
            Ok(appended) => {
                view.recorded = true;
                told = tutor_lines(
                    &vault,
                    topic_name,
                    &record,
                    &appended,
                    source.run.as_ref(),
                    now,
                );
                outcome = Some(appended);
            }
            Err(err) => match err.downcast::<record::TutorOpen>() {
                Ok(open) => {
                    view.unrecorded = Some(lab::Unrecorded::Tutor);
                    view.tutor = Some(open.tutor.clone());
                    held = Some(open);
                }
                Err(err) => {
                    view.unrecorded = Some(match err.is::<record::Refusal>() {
                        true => lab::Unrecorded::Refused,
                        false => lab::Unrecorded::Failed,
                    });
                    failure = Some(err);
                }
            },
        }
    }
    let last = lab::LastCheck {
        at: now,
        passed: status.success(),
        exit: code,
        output,
        recorded: view.recorded,
        assisted,
        unrecorded: view.unrecorded,
    };
    // The kept check is not evidence: a failure to keep it changes nothing recorded.
    if let Err(err) = lab::keep(&vault.root, topic_name, node_id, &last) {
        let warning = format!("could not keep the last check: {err:#}");
        match json {
            true => view.warnings.push(warning),
            false => eprintln!("warning: {warning}"),
        }
    }
    if let Some(err) = failure {
        return Err(err);
    }
    match outcome {
        Some(outcome) if json => {
            view.outcome = Some(outcome.level_line());
            view.notes = outcome.notes;
            view.warnings.extend(outcome.warnings);
        }
        Some(outcome) => print_outcome(&outcome),
        None => {}
    }
    if let Some(open) = held
        && !json
    {
        println!("not recorded: {open}");
    }
    tell_tutor(&told);
    Ok(code)
}

fn lab(topic_name: &str, node_id: &str, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let topic = vault.load_topic(topic_name)?;
    let Some(node) = topic.graph.node(node_id) else {
        bail!("subject {topic_name} has no lesson {node_id:?}");
    };
    if !graph::is_slug(node_id) {
        bail!(
            "lesson id {node_id:?} cannot name a lab folder: {}. Fix it in graph.toml; \
             `opsi graph lint {topic_name}` lists what else needs fixing",
            graph::SLUG_RULE
        );
    }
    let view = lab::view(&vault.root, &topic, node, clock::now()?)?;
    if json {
        print_json(&view)?;
    } else {
        print!("{}", lab::text(&view));
    }
    Ok(0)
}

fn log(only: Option<&str>, count: usize, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let topics = vault.load_topics()?;
    let now = clock::now()?;
    let mut entries = Vec::new();
    for topic in select(&topics, only)? {
        for record in &topic.log {
            entries.push((topic.name.clone(), record.clone()));
        }
    }
    entries.sort_by_key(|entry| entry.1.ts);
    let skip = entries.len().saturating_sub(count);
    let entries = render::log_entries(&entries, &topics, skip, now);
    if json {
        print_json(&entries)?;
    } else {
        print!("{}", render::log_text(&entries));
    }
    Ok(0)
}

fn note_command(command: NoteCommand) -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let who = source(&vault)?;
    // The guards read the learner channel, so they hold only for a registered run with it on.
    let guarded = who.run.as_ref().filter(|_| vault.config.learner.channel);
    match command {
        NoteCommand::Resume { topic } => {
            let topic = vault.load_topic(&topic)?;
            note::check_resume_role(who.role.as_deref(), &topic.name)?;
            let text = note::resume_text(&read_stdin("note")?)?;
            let _lock = vault::lock(&vault.root, "notes")?;
            if let Some(run) = guarded {
                guard::check_resume(&channel::read(&vault.root)?, run)?;
            }
            let path = topic.dir.join("resume.md");
            let replaced = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(_) => vault::RESUME_TEMPLATE.to_string(),
            };
            // Recorded before the file changes: a crash between the two leaves a write the
            // file does not hold, which a strike reports, never a note nobody recorded.
            let mut written = note::Written::new(now, &who.session, &topic.name, "resume.md");
            written.run = who.run.as_ref().map(|run| run.started);
            written.role = who.role.clone();
            written.replaced = Some(replaced);
            written.hash = Some(note::hash(&text));
            warn(note::track(&vault.root, &written)?);
            vault::write_atomic(&path, &text)?;
            println!("wrote {}/resume.md", topic.name);
        }
        NoteCommand::Session { topic, name } => {
            let topic = vault.load_topic(&topic)?;
            let writer = note::Writer::resolve(
                who.run.as_ref(),
                who.current.as_deref(),
                who.role.clone(),
                name,
                &who.session,
                now,
            )?;
            let text = note::session_text(&read_stdin("note")?)?;
            let file = writer.file_name();
            let _lock = vault::lock(&vault.root, "notes")?;
            let tracked = format!("{}{file}", note::SESSIONS);
            let mut written = note::Written::new(now, &who.session, &topic.name, &tracked);
            written.run = who.run.as_ref().map(|run| run.started);
            written.role = who.role.clone();
            written.hash = Some(note::hash(&text));
            warn(note::track(&vault.root, &written)?);
            vault::write_atomic(&topic.dir.join("sessions").join(&file), &text)?;
            println!("wrote {}/sessions/{file}", topic.name);
        }
        NoteCommand::Misconception { topic, node, words } => {
            if let Some(role @ ("builder" | "scout")) = who.role.as_deref() {
                bail!(
                    "a {role} works without the learner, so it has no words of theirs to note; \
                     put what you saw in your session note"
                );
            }
            let topic = vault.load_topic(&topic)?;
            if topic.graph.node(&node).is_none() {
                bail!("subject {} has no lesson {node:?}", topic.name);
            }
            let line = note::misconception_line(now, &node, &words.join(" "))?;
            // The append reads the file's end first, so two at once could join lines, and
            // the record of who wrote it is appended under the same lock.
            let _lock = vault::lock(&vault.root, "notes")?;
            if let Some(run) = guarded {
                guard::check_misconception(&channel::read(&vault.root)?, run)?;
            }
            let mut written =
                note::Written::new(now, &who.session, &topic.name, "misconceptions.md");
            written.run = who.run.as_ref().map(|run| run.started);
            written.role = who.role.clone();
            written.line = Some(line.trim_end().to_string());
            warn(note::track(&vault.root, &written)?);
            note::append_line(&topic.dir.join("misconceptions.md"), &line)?;
            println!("added a misconception for {}/{node}", topic.name);
        }
    }
    Ok(0)
}

/// Prints a warning, if there is one, on standard error.
fn warn(warning: Option<String>) {
    if let Some(warning) = warning {
        eprintln!("warning: {warning}");
    }
}

/// The text given as an argument, else on stdin.
fn text_or_stdin(text: Option<String>, what: &str) -> Result<String> {
    match text {
        Some(text) => Ok(text),
        None => read_stdin(what),
    }
}

/// Why the learner's messages do not go through opsi while `[learner] channel` is off.
const CHANNEL_OFF: &str = "the learner channel is off, so sessions talk to you in their own \
     terminals; `[learner] channel = true` in opsimath.toml turns it on";

fn post(
    kind: channel::Kind,
    results: bool,
    text: Option<String>,
    files: &[PathBuf],
) -> Result<i32> {
    let vault = Vault::find()?;
    if !vault.config.learner.channel {
        bail!(
            "the learner channel is off, so the learner reads your terminal: write to them \
             there, not with opsi {}",
            kind.name()
        );
    }
    let text = text_or_stdin(text, "message")?;
    let limits = vault.config.learner.attachment_limits();
    let attached = match attach::stage(&vault.root, files, limits, attach::Sender::Session)? {
        Ok(attached) => attached,
        Err(reason) => bail!("{reason}"),
    };
    let host = host::find();
    let now = clock::now()?;
    let message = match results {
        true => channel::post_results(&vault.root, host.as_deref(), &text, attached, now)?,
        false => channel::post(&vault.root, host.as_deref(), kind, &text, attached, now)?,
    };
    println!("{}", message.id);
    Ok(0)
}

fn reply(ask: &str, text: Option<String>, files: &[PathBuf], wait: u64, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    if !vault.config.learner.channel {
        return print_delivery(&channel_off(), json);
    }
    let text = learner_text(text, files, "reply")?;
    let limits = vault.config.learner.attachment_limits();
    let attached = match attach::stage(&vault.root, files, limits, attach::Sender::Learner)? {
        Ok(attached) => attached,
        Err(reason) => return print_delivery(&not_attached(reason), json),
    };
    let host = host::find();
    let wait = std::time::Duration::from_secs(wait);
    let now = clock::now()?;
    let delivery = channel::reply(
        &vault.root,
        host.as_deref(),
        ask,
        &text,
        attached,
        wait,
        now,
    )?;
    print_delivery(&delivery, json)
}

fn tell(
    session: &str,
    run: Option<&str>,
    text: Option<String>,
    files: &[PathBuf],
    wait: u64,
    json: bool,
) -> Result<i32> {
    let run = run
        .map(|run| {
            chrono::DateTime::parse_from_rfc3339(run.trim()).with_context(|| {
                format!(
                    "--run takes the start of a run as `opsi sessions --json` gives it, like \
                     2026-11-14T18:00:00Z, not {run:?}"
                )
            })
        })
        .transpose()?;
    let target = channel::Target { session, run };
    let vault = Vault::find()?;
    let delivery = if vault.config.learner.channel {
        let text = learner_text(text, files, "message")?;
        let limits = vault.config.learner.attachment_limits();
        let attached = match attach::stage(&vault.root, files, limits, attach::Sender::Learner)? {
            Ok(attached) => attached,
            Err(reason) => return print_delivery(&not_attached(reason), json),
        };
        let host = host::find();
        let wait = std::time::Duration::from_secs(wait);
        let now = clock::now()?;
        channel::tell(
            &vault.root,
            host.as_deref(),
            target,
            &text,
            attached,
            wait,
            now,
        )?
    } else {
        channel_off()
    };
    print_delivery(&delivery, json)
}

/// A message refused for its files before anything was sent or logged.
fn not_attached(reason: String) -> channel::Delivery {
    channel::Delivery {
        delivered: false,
        reason: Some(reason),
    }
}

/// The learner's text, from the argument or stdin. With files attached it may be empty, and
/// a terminal on stdin then gives none rather than waiting for one.
fn learner_text(text: Option<String>, files: &[PathBuf], what: &str) -> Result<String> {
    if text.is_none() && !files.is_empty() && std::io::stdin().is_terminal() {
        return Ok(String::new());
    }
    text_or_stdin(text, what)
}

fn channel_off() -> channel::Delivery {
    channel::Delivery {
        delivered: false,
        reason: Some(CHANNEL_OFF.to_string()),
    }
}

fn print_delivery(delivery: &channel::Delivery, json: bool) -> Result<i32> {
    if json {
        print_json(delivery)?;
    } else if delivery.delivered {
        println!("delivered");
    } else if let Some(reason) = &delivery.reason {
        eprintln!("not delivered: {reason}");
    }
    Ok(if delivery.delivered { 0 } else { 1 })
}

fn messages(session: Option<&str>, after: Option<&str>, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let log = channel::read(&vault.root)?;
    let host = host::find();
    let reachable = channel::reachable(&vault.root, host.as_deref())?;
    let strikes = strike::struck_in_logs(&vault)?;
    // A strike changes messages sent before it, so a reader past them sees them again.
    let cursor = after.and_then(|after| log.iter().find(|message| message.id == after));
    let mut again = Vec::new();
    if let Some(cursor) = cursor {
        for message in &log {
            let struck_since = strikes
                .iter()
                .any(|strike| strike.at >= cursor.ts && strike.covers(message));
            if struck_since && !again.contains(&message.id) {
                again.push(message.id.clone());
            }
        }
    }
    let mut views = channel::select(&log, session, after, &again, reachable.as_deref())?;
    // Struck by the run a message names; then a message from before messages named their
    // run gets the one opsi knows its time falls in.
    channel::mark_struck(&mut views, &strikes);
    let runs = runs::all(&vault.root)?;
    for view in &mut views {
        let message = &view.message;
        let known = || runs::of(&runs, &message.session, message.ts).map(|run| run.entry.started);
        view.run = view.run.or_else(known);
    }
    if json {
        print_json(&views)?;
    } else {
        print!("{}", channel::messages_text(&views, clock::now()?));
    }
    Ok(0)
}

/// How many of an earlier session's messages `opsi messages --previous` shows without `--all`.
const PREVIOUS_SHOWN: usize = 30;

/// Prints the conversation of the run `back` steps up the chain of runs the calling session
/// follows, and whether that one follows another.
fn previous_messages(back: u32, all: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let Some(entry) = here(&vault)?.1 else {
        bail!(
            "this is not a session opsi started or that claimed the dean, so it takes over \
             from no earlier session"
        );
    };
    let runs = runs::all(&vault.root)?;
    let Some(mut run) = runs.iter().rfind(|run| run.is(&entry)) else {
        bail!("opsi has no run of this session");
    };
    for step in 1..=back {
        let Some(follows) = &run.follows else {
            match step {
                1 => println!("This session takes over from no earlier session."),
                _ => println!(
                    "This session goes back only {}; the earliest takes over from no earlier \
                     session.",
                    render::count(step as usize - 1, "session")
                ),
            }
            return Ok(0);
        };
        let Some(earlier) = runs::named(&runs, follows) else {
            println!(
                "The session before takes over from session {} of {}, which opsi has no \
                 record of.",
                follows.id,
                record::when(follows.run, now)
            );
            return Ok(0);
        };
        run = earlier;
    }

    let log = channel::read(&vault.root)?;
    let host = host::find();
    let reachable = channel::reachable(&vault.root, host.as_deref())?;
    let session = run.entry.id.as_str();
    let mut views = channel::select(&log, Some(session), None, &[], reachable.as_deref())?;
    views.retain(|view| runs::of_line(&runs, session, view.run, view.message.ts) == Some(run));
    for view in &mut views {
        view.run = Some(run.entry.started);
    }
    let strikes = strike::struck_in_logs(&vault)?;
    channel::mark_struck(&mut views, &strikes);

    let entry = &run.entry;
    let place = match (&entry.topic, &entry.node) {
        (Some(topic), Some(node)) => format!(" of {topic}/{node}"),
        _ => String::new(),
    };
    let ended = match runs::end(&runs, run) {
        Some(end) => format!("to {}", record::when(end, now)),
        None => "still open".to_string(),
    };
    println!(
        "The earlier {} session {}{place}, from {} {ended}.",
        entry.role,
        entry.id,
        record::when(entry.started, now)
    );
    if strikes.iter().any(|strike| strike.takes_run(entry)) {
        println!("The dean struck it, so what it recorded counts for nothing.");
    }
    let total = views.len();
    if !all && total > PREVIOUS_SHOWN {
        views.drain(..total - PREVIOUS_SHOWN);
        let again = match back {
            1 => "opsi messages --previous --all".to_string(),
            _ => format!("opsi messages --previous {back} --all"),
        };
        println!("Its last {PREVIOUS_SHOWN} of {total} messages; `{again}` shows every one.");
    }
    print!("{}", channel::messages_text(&views, now));
    if let Some(follows) = &run.follows {
        let ended = match runs::named(&runs, follows).and_then(|earlier| runs::end(&runs, earlier))
        {
            Some(end) => format!(", which ended {}", record::when(end, now)),
            None => String::new(),
        };
        println!(
            "It took over from an earlier {} session itself{ended}; `opsi messages --previous \
             {}` shows that one.",
            entry.role,
            back + 1
        );
    }
    Ok(0)
}

fn poke(target: &str) -> Result<i32> {
    let vault = Vault::find()?;
    if !vault.config.learner.channel {
        bail!("{CHANNEL_OFF}");
    }
    let host = host::find();
    let message = channel::poke(&vault.root, host.as_deref(), target, clock::now()?)?;
    println!("poked {target} ({})", message.id);
    Ok(0)
}

fn read_stdin(what: &str) -> Result<String> {
    let mut stdin = std::io::stdin();
    if stdin.is_terminal() {
        bail!("give the {what} on stdin, for example with a here-document");
    }
    let mut text = String::new();
    stdin
        .read_to_string(&mut text)
        .with_context(|| format!("reading the {what} from stdin"))?;
    Ok(text)
}

/// The session opsi runs in: the host's id for it, and its registry entry if opsi
/// started it or it claimed a role. The host is asked once.
fn here(vault: &Vault) -> Result<(Option<String>, Option<Entry>)> {
    let Some(host) = host::find() else {
        return Ok((None, None));
    };
    let Some(terminal) = host.current()? else {
        return Ok((None, None));
    };
    let entry = registry::caller(&vault.root, host.name(), &terminal)?;
    Ok((Some(terminal.id), entry))
}

/// Why `--more` cannot be given, when `done` minutes are done today and lessons under way
/// have used `under_way` more: what it takes at most, or that the day has none left.
fn more_refusal(done: u32, under_way: u32) -> String {
    let minutes = |count: u32| match count {
        1 => "1 minute".to_string(),
        count => format!("{count} minutes"),
    };
    let done_text = match done {
        1 => "1 minute is done today".to_string(),
        done => format!("{done} minutes are done today"),
    };
    let used_text = match (done, under_way) {
        (_, 0) => done_text,
        (0, under_way) => format!(
            "lessons under way have used {} of today",
            minutes(under_way)
        ),
        (_, under_way) => {
            format!("{done_text} and lessons under way have used {under_way} more")
        }
    };
    match 1440_u32.saturating_sub(done + under_way) {
        0 => format!("{used_text}, so the day has no time left for --more: a day is 24 hours"),
        left => format!("{used_text}, so --more takes at most {left}: a day is 24 hours"),
    }
}

fn state_command(json: bool) -> Result<i32> {
    let loaded = load()?;
    let file = render::write_state(&loaded.vault, &loaded.topics, &loaded.state, loaded.now)?;
    if json {
        print_json(&file)?;
    } else {
        println!("wrote {}", loaded.vault.state_path().display());
    }
    Ok(0)
}

fn role_list() -> Result<i32> {
    for role in session::role_names() {
        println!("{role:<10} {}", session::role_description(role)?);
    }
    Ok(0)
}

fn role_show(role: &str) -> Result<i32> {
    if role == "drawing" {
        print!("{}", session::DRAWING_TEXT);
        return Ok(0);
    }
    let vault = Vault::find().ok();
    let channel = vault
        .as_ref()
        .is_some_and(|vault| vault.config.learner.channel);
    let text = instructions::text(role, channel)?;
    print!("{text}");
    if let Some(vault) = vault {
        // What is not recorded is asked for again on the session's next command.
        let _ = instructions::shown(&vault.root, role, &text);
    }
    Ok(0)
}

fn roles_install(dry_run: bool, overwrite: bool) -> Result<i32> {
    let vault = Vault::find().context(
        "roles install takes each role's command from a vault; run it inside one, or pass --vault",
    )?;
    let dir = herdr::templates_dir()?;
    for (path, action) in herdr::install(&dir, &vault.config, dry_run, overwrite)? {
        let path = path.display();
        match action {
            herdr::Install::Created if dry_run => println!("would create {path}"),
            herdr::Install::Created => println!("created {path}"),
            herdr::Install::Replaced if dry_run => println!("would replace {path}"),
            herdr::Install::Replaced => println!("replaced {path}"),
            herdr::Install::Unchanged => println!("unchanged {path}"),
            herdr::Install::Kept => println!("kept {path}: it differs; --overwrite replaces it"),
        }
    }
    Ok(0)
}

/// Who is running this command: the registered run, or the session and role from
/// `OPSI_SESSION` and `OPSI_ROLE`. Resolve it once per command, first.
fn source(vault: &Vault) -> Result<Source> {
    let (current, registered) = here(vault)?;
    Source::resolve(
        std::env::var("OPSI_SESSION").ok(),
        std::env::var("OPSI_ROLE").ok(),
        current,
        registered.as_ref(),
    )
}

fn role_claim(role: &str) -> Result<i32> {
    session::role_text(role)?;
    if role != session::DEAN {
        bail!(
            "only the dean can be claimed; the other roles are started with `{}`",
            match role {
                session::EXAMINER => "opsi start examiner".to_string(),
                _ => format!("opsi start {role} <topic>"),
            }
        );
    }
    let vault = Vault::find()?;
    let now = clock::now()?;
    let host = host::find();
    let current = match host.as_deref() {
        Some(host) => host.current()?.map(|terminal| (host, terminal)),
        None => None,
    };
    let Some((host, terminal)) = current else {
        println!("Not in a session opsi can see. Put this before every opsi command you run:");
        println!(
            "OPSI_ROLE=dean OPSI_SESSION=dean-{}",
            now.format("%Y%m%d-%H%M")
        );
        return Ok(0);
    };
    let sessions = Sessions::load(&vault.root, host)?;
    let held = registry::hold(&vault.root)?;
    sessions.drop_gone(&held, now)?;
    let id = terminal.id.clone();
    // A session that holds the role already keeps its run.
    let registered = registry::caller(&vault.root, host.name(), &terminal)?;
    if registered.is_some_and(|entry| entry.role == session::DEAN) {
        println!("this session is the dean already");
        for dean in session::other_deans(&sessions.entries, &id) {
            println!("another dean session is open: {}", dean.name);
        }
        return Ok(0);
    }
    let listed = sessions.live(&id).unwrap_or(&terminal);
    let entry = Entry {
        id: id.clone(),
        host: host.name().to_string(),
        name: listed.name.clone().unwrap_or_else(|| id.clone()),
        role: session::DEAN.to_string(),
        topic: None,
        node: None,
        started: now,
        instance: listed.instance.clone(),
        claimed: true,
    };
    let runs = runs::all(&vault.root)?;
    let followed = followed(&vault, &runs, session::DEAN, None, None);
    registry::add(&held, entry, followed.map(runs::Run::named))?;
    drop(held);
    if host.name() == herdr::NAME {
        herdr::remember_space_of(&vault.root, &id);
    }
    println!("this session is now the dean");
    for dean in session::other_deans(&sessions.entries, &id) {
        println!("another dean session is open: {}", dean.name);
    }
    if let Some(run) = followed {
        let ended = runs::end(&runs, run);
        let channel = vault.config.learner.channel;
        let line = session::takeover_line(session::DEAN, None, channel, ended, now);
        println!("{line}");
    }
    Ok(0)
}

/// Takes the calling session out of the registry and closes its run. The host keeps the
/// terminal: a dean that claimed the role in place has other work to go back to.
fn role_release() -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let host = host::find();
    let current = match host.as_deref() {
        Some(host) => host.current()?.map(|terminal| (host, terminal)),
        None => None,
    };
    let Some((host, terminal)) = current else {
        bail!("not in a session opsi can see, so there is no role to release");
    };
    let held = registry::hold(&vault.root)?;
    let registered = registry::caller(&vault.root, host.name(), &terminal)?;
    let Some(entry) = registered.filter(|entry| entry.role == session::DEAN) else {
        bail!("this session is not the dean");
    };
    registry::close(&held, &entry, now)?;
    println!("this session is no longer the dean");
    Ok(0)
}

/// What `opsi start --json` prints.
#[derive(Serialize)]
struct StartView {
    id: Option<String>,
    /// Which run of the id it is, by its start, as `sessions --json` gives it.
    run: Option<Time>,
    name: Option<String>,
    role: String,
    title: String,
    /// A new session, rather than one already open.
    started: bool,
    /// It came to the front.
    shown: bool,
    /// Sessions the new one replaced.
    closed: Vec<String>,
    reason: Option<String>,
    /// What went wrong after the session started or was shown, which leaves it open: a
    /// session it replaces, or the caller, that could not be closed.
    warnings: Vec<String>,
}

impl StartView {
    fn new(role: &str, topic: Option<&str>, node: Option<&str>) -> StartView {
        StartView {
            id: None,
            run: None,
            name: None,
            role: role.to_string(),
            title: session::tab_title(role, topic, node),
            started: false,
            shown: false,
            closed: Vec::new(),
            reason: None,
            warnings: Vec::new(),
        }
    }

    /// Notes a warning: in the view, and with `--json` off, on stderr.
    fn warn(&mut self, json: bool, warning: String) {
        if !json {
            eprintln!("warning: {warning}");
        }
        self.warnings.push(warning);
    }
}

/// The placement check `opsi start dean <topic> <node>` asks for, if the day lists one for
/// that lesson's part now. Any other lesson asks for nothing, as `opsi start dean` does.
fn asked_placement(
    vault: &Vault,
    topic: Option<&str>,
    node: Option<&str>,
    now: Time,
) -> Result<Option<session::Placement>> {
    let Some(topic) = topic else {
        return Ok(None);
    };
    let Some(node) = node else {
        bail!(
            "the dean takes a subject only with a lesson whose placement check the learner asks \
             for: `opsi start dean <topic> <node>`, or `opsi start dean`"
        );
    };
    let named = vault.load_topic(topic)?;
    let Some(lesson) = named.graph.node(node) else {
        bail!("subject {topic} has no lesson {node:?}");
    };
    let topics = vault.load_topics()?;
    let state = state::derive(&topics, &vault.config, now);
    let key = graph::node_key(topic, node);
    if !plan::placement_listed(&topics, &state, &vault.config, now, &key) {
        return Ok(None);
    }
    let module_title = named
        .graph
        .modules
        .iter()
        .find(|module| module.id == lesson.module)
        .map(|module| module.title.trim())
        .filter(|title| !title.is_empty())
        .unwrap_or(&lesson.module);
    Ok(Some(session::Placement {
        topic: topic.to_string(),
        topic_title: named.title().to_string(),
        module: lesson.module.clone(),
        module_title: module_title.to_string(),
        node: node.to_string(),
    }))
}

/// Refuses to start a session with the learner on a topic that is on hold.
fn refuse_held(topic: &Topic, now: Time) -> Result<()> {
    if let Some(hold) = topic.hold(now) {
        let until = match hold.until {
            Some(_) => format!(" {}", render::hold_text(hold.until)),
            None => String::new(),
        };
        bail!("{} is on hold{until}; resume it first", topic.title());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn start(
    vault: &Vault,
    role: &str,
    topic: Option<&str>,
    node: Option<&str>,
    about: &[String],
    dry_run: bool,
    with: Option<&str>,
    json: bool,
) -> Result<i32> {
    session::role_text(role)?;
    let mut config = vault.config.clone();
    if let Some(with) = with {
        let (command, unattended) = agent::choice(with)?;
        config.apply(&[
            Change::Agent {
                command,
                unattended,
            },
            Change::Role {
                role: role.to_string(),
                command: None,
            },
        ]);
    }
    config.command_for(role)?;
    let now = clock::now()?;
    let mut placement = None;
    if !about.is_empty() {
        if role != session::TUTOR {
            bail!(
                "--about is only for a tutor review lesson: `opsi start tutor <topic> --about <node>...`"
            );
        }
        if node.is_some() {
            bail!("pass either a single lesson or --about <node>..., not both");
        }
    }
    if role == session::DEAN {
        placement = asked_placement(vault, topic, node, now)?;
    } else if role == session::EXAMINER {
        // Held subjects drop out of the examiner's queue; only a queue left empty by
        // holds refuses.
        let named = match topic {
            Some(topic) => vec![vault.load_topic(topic)?],
            None => vault.load_topics()?,
        };
        if let [one] = named.as_slice() {
            refuse_held(one, now)?;
        } else if !named.is_empty() && named.iter().all(|topic| topic.hold(now).is_some()) {
            bail!("every subject is on hold; resume one first");
        }
        if let (Some(topic), Some(node)) = (topic, node)
            && named[0].graph.node(node).is_none()
        {
            bail!("subject {topic} has no lesson {node:?}");
        }
    } else {
        let Some(topic) = topic else {
            bail!("{role} needs a subject: `opsi start {role} <topic> [node]`");
        };
        let loaded_topic = vault.load_topic(topic)?;
        if session::talks_to_learner(role) {
            refuse_held(&loaded_topic, now)?;
        }
        match node {
            Some(module) if role == "scout" => {
                if !graph::is_slug(module) {
                    bail!(
                        "module {module:?} cannot be a module id: {}",
                        graph::SLUG_RULE
                    );
                }
            }
            Some(node) if loaded_topic.graph.node(node).is_none() => {
                bail!("subject {topic} has no lesson {node:?}");
            }
            _ => {}
        }
        for id in about {
            if loaded_topic.graph.node(id).is_none() {
                bail!("subject {topic} has no lesson {id:?}");
            }
        }
    }
    // The dean is the vault's whatever check it is asked for, so it keeps no subject.
    let (topic, node) = if role == session::DEAN {
        (None, None)
    } else {
        (topic, node)
    };
    let root = absolute(&vault.root)?;
    let mut message = session::first_message_about(role, topic, node, placement.as_ref(), about);
    let lesson = session::lesson(role, node);

    let Some(host) = host::find() else {
        if json {
            bail!("{}, so opsi cannot start sessions", host::MISSING);
        }
        let argv = session::argv(&config, role, &message)?;
        println!(
            "{}. Start the agent by hand with this first message:\n",
            host::MISSING
        );
        println!("{message}\n");
        println!(
            "cd {} && {}",
            session::shell_line(&[root.display().to_string()]),
            session::shell_line(&session::by_hand(role, topic, now, &argv))
        );
        return Ok(0);
    };
    let host = host.as_ref();
    let caller = host.current()?.map(|terminal| terminal.id);
    let learner_facing = session::talks_to_learner(role);
    let channel = vault.config.learner.channel;
    // Where a new session would open takes the host a while to find, so it is found before
    // the lock, and only when a look finds no open session to show instead.
    let mut looked = Sessions::load(&vault.root, host)?;
    let registered = looked
        .entries
        .iter()
        .find(|entry| Some(&entry.id) == caller.as_ref());
    if let Some(entry) = registered {
        instructions::found(&vault.root, entry);
    }
    let mut place = None;
    let (held, sessions, retire, place) = loop {
        let done = finished(&vault.root, &looked.entries)?;
        let first = session::decide(
            role,
            topic,
            lesson,
            &looked.entries,
            &done,
            caller.as_deref(),
        );
        if place.is_none() && matches!(first, Decision::Start(_)) {
            // Only sessions that talk to the learner open in a space, so they are asked
            // about first.
            let mut newest = looked.entries.clone();
            newest.sort_by_key(|entry| {
                let background = !session::talks_to_learner(&entry.role);
                (background, std::cmp::Reverse(entry.started))
            });
            let beside: Vec<String> = newest.into_iter().map(|entry| entry.id).collect();
            place = Some(host.place(&root, learner_facing, &beside));
        }
        // Whether to start, and under what name, is decided under the lock, so two starts at
        // once cannot both open a session of one kind or take one name.
        let (held, sessions) = if dry_run {
            (None, looked)
        } else {
            let held = registry::hold(&vault.root)?;
            let sessions = Sessions::load(&vault.root, host)?;
            sessions.drop_gone(&held, now)?;
            (Some(held), sessions)
        };
        let done = finished(&vault.root, &sessions.entries)?;
        let decision = session::decide(
            role,
            topic,
            lesson,
            &sessions.entries,
            &done,
            caller.as_deref(),
        );
        match (decision, place.take()) {
            (
                Decision::Show {
                    open,
                    caller: handing_off,
                },
                _,
            ) => {
                drop(held);
                let shown = Shown {
                    to_front: !channel,
                    dry_run,
                    json,
                    // Only a press on a surface, outside any session, is the learner's.
                    placement: placement.as_ref().filter(|_| channel && caller.is_none()),
                };
                return show_open(&vault.root, host, &open, handing_off.as_ref(), shown, now);
            }
            (Decision::Start(retire), Some(place)) => break (held, sessions, retire, place),
            // What was open at the first look has closed since.
            (Decision::Start(_), None) => {
                drop(held);
                looked = sessions;
            }
        }
    };
    let to_front = !channel;
    let runs = runs::all(&vault.root)?;
    let followed = followed(vault, &runs, role, topic, lesson);
    if let Some(run) = followed {
        // The earlier session closes as this one starts, when it is the caller or replaced.
        let closing = retire
            .replaced
            .iter()
            .chain(retire.caller.iter())
            .any(|entry| run.is(entry));
        let ended = if closing {
            Some(now)
        } else {
            runs::end(&runs, run)
        };
        message.push(' ');
        message.push_str(&session::takeover_line(role, topic, channel, ended, now));
    }
    let argv = session::argv(&config, role, &message)?;
    let name = session::free_name(&session::base_name(role, topic), &sessions.taken_names());
    let title = session::tab_title(role, topic, lesson);
    let new = NewSession {
        name: &name,
        cwd: &root,
        argv: &argv,
        learner_facing,
        to_front,
        title: &title,
    };

    let Some(held) = held else {
        println!("{}", session::shell_line(&host.command(&new, &place)));
        for entry in retire.replaced.iter().chain(retire.caller.iter()) {
            println!("would close {}", entry.name);
        }
        return Ok(0);
    };
    // A send must not find the new terminal under an id the registry still gives an earlier
    // session, so the two change together.
    let started = match host.start(&new, &place) {
        Ok(started) => started,
        Err(err) => {
            drop(held);
            let outcome = close_unstarted(&root, host, &name, now);
            return Err(err.context(format!("{name} did not start, {outcome}")));
        }
    };
    let entry = Entry {
        id: started.id.clone(),
        host: host.name().to_string(),
        name: name.clone(),
        role: role.to_string(),
        topic: topic.map(str::to_string),
        node: lesson.map(str::to_string),
        started: now,
        instance: started.instance.clone(),
        claimed: false,
    };
    let registered = match registry::add(&held, entry, followed.map(runs::Run::named)) {
        Ok(registered) => registered,
        Err(err) => {
            // Closing it may take as long again as starting it, so the lock is let go of
            // first, to keep how long anything holds it bounded.
            drop(held);
            let opened = Registered {
                id: &started.id,
                name: &name,
                instance: started.instance.as_deref(),
            };
            let closed = registry::hold(&vault.root).and_then(|_held| host.close(opened));
            let outcome = match closed {
                Ok(true) => "so it was closed".to_string(),
                Ok(false) => format!("and {name} was not there to close"),
                Err(close) => {
                    format!("and {name} could not be closed, so close it by hand: {close:#}")
                }
            };
            return Err(err.context(format!("registering {name} failed, {outcome}")));
        }
    };
    drop(held);
    let opened = host.present(&new, &started);
    let mut view = StartView::new(role, topic, lesson);
    view.id = Some(started.id.clone());
    view.run = registered
        .iter()
        .find(|entry| entry.id == started.id && entry.host == host.name())
        .map(|entry| entry.started);
    view.name = Some(name.clone());
    view.started = true;
    view.shown = opened == Opened::Tab;
    say(json, &session::started_line(&title, &name, &opened));
    // From here the start has succeeded: what fails is a warning, never an error.
    // A replaced session that died may have given its id to the one just started.
    for entry in retire
        .replaced
        .iter()
        .filter(|entry| entry.id != started.id)
    {
        let closing =
            registry::hold(&vault.root).and_then(|held| close_registered(&held, host, entry, now));
        match closing {
            Ok(Closing::Closed) => {
                say(json, &format!("closed {} (replaced)", entry.name));
                view.closed.push(entry.name.clone());
            }
            Ok(Closing::Gone) => say(json, &format!("{} had closed already", entry.name)),
            Ok(Closing::Failed(err)) => view.warn(
                json,
                format!("could not close {}, which stays open: {err:#}", entry.name),
            ),
            Err(err) => view.warn(json, format!("could not close {}: {err:#}", entry.name)),
        }
    }
    // Without a tab the learner reaches the new session only through the attach line,
    // which the caller must still be open to pass on.
    let leaving = if matches!(opened, Opened::Attach(_)) && retire.caller.is_some() {
        say(
            json,
            "this session stays open to pass the line above on to the learner",
        );
        None
    } else {
        caller_leaving(&vault.root, retire.caller.as_ref(), now, &mut view, json)
    };
    if json {
        print_json(&view)?;
    }
    if let Some((caller, held)) = leaving {
        close_caller(host, caller, held, json);
    }
    Ok(0)
}

/// The examiners among `entries` that have sent their results, so their exam is over.
fn finished(root: &Path, entries: &[Entry]) -> Result<Vec<Entry>> {
    let examiners: Vec<&Entry> = entries
        .iter()
        .filter(|entry| entry.role == session::EXAMINER)
        .collect();
    if examiners.is_empty() {
        return Ok(Vec::new());
    }
    let log = channel::read(root)?;
    Ok(examiners
        .into_iter()
        .filter(|entry| channel::posted_results(&log, entry))
        .cloned()
        .collect())
}

/// What became of the terminal a failed start may have opened under `name`, for the end of
/// its error. hc names no vault in a terminal's name, so another vault's session may hold the
/// same name: only a terminal that is plainly the one asked for is closed, one the host lists
/// under that name, in the vault's folder, made since the start `began`, that no registered
/// session holds. Any other under that name stays open and is named.
fn close_unstarted(root: &Path, host: &dyn Host, name: &str, began: Time) -> String {
    let looked = registry::hold(root).and_then(|_held| {
        let live = host.live()?;
        let entries = registry::read(root)?;
        let (mut asked, mut doubtful): (Vec<Live>, Vec<Live>) = live
            .into_iter()
            .filter(|terminal| {
                terminal.name.as_deref() == Some(name)
                    && !entries.iter().any(|entry| entry.terminal().holds(terminal))
            })
            .partition(|terminal| asked_for(terminal, root, began));
        // One `hc run` opens one terminal, so two that fit cannot both be its own.
        if asked.len() > 1 {
            doubtful.append(&mut asked);
        }
        let closed = asked.first().map(|opened| {
            host.close(Registered {
                id: &opened.id,
                name,
                instance: opened.instance.as_deref(),
            })
        });
        let doubtful: Vec<String> = doubtful.into_iter().map(|terminal| terminal.id).collect();
        Ok((closed, doubtful))
    });
    let (closed, doubtful) = match looked {
        Ok(found) => found,
        Err(err) => {
            return format!("and opsi could not look for a terminal it may have opened: {err:#}");
        }
    };
    let own = match closed {
        Some(Ok(true)) => "but its terminal had opened, so it was closed".to_string(),
        Some(Err(err)) => format!(
            "but its terminal had opened and could not be closed, so close it by hand: {err:#}"
        ),
        None | Some(Ok(false)) if doubtful.is_empty() => {
            format!("and left no terminal named {name} open")
        }
        None | Some(Ok(false)) => "and no terminal is plainly the one it opened".to_string(),
    };
    if doubtful.is_empty() {
        return own;
    }
    format!(
        "{own}; it left open {}, which hc also names {name} but which may be another vault's \
         session: close it by hand if it is this start's",
        doubtful.join(", ")
    )
}

/// Whether a live terminal is plainly the one a start that `began` then asked the host for
/// in the vault at `root`: opened in that folder, and made since. One the host says neither
/// of is not.
fn asked_for(terminal: &Live, root: &Path, began: Time) -> bool {
    let made_since = terminal.made.is_some_and(|made| made >= began);
    let here = terminal
        .cwd
        .as_deref()
        .is_some_and(|cwd| cwd == root || std::fs::canonicalize(cwd).is_ok_and(|cwd| cwd == root));
    made_since && here
}

/// How closing a registered session went.
enum Closing {
    Closed,
    /// Its terminal had ended, or is another one now.
    Gone,
    /// Its terminal stays open, and so does its registration.
    Failed(anyhow::Error),
}

/// Closes the session `entry` registers, if its terminal is still the one registered, and
/// takes its run out of the registry unless the terminal stays open.
fn close_registered(held: &Held, host: &dyn Host, entry: &Entry, now: Time) -> Result<Closing> {
    let closing = match host.close(entry.terminal()) {
        Ok(true) => Closing::Closed,
        Ok(false) => Closing::Gone,
        // A terminal that exited just before it was killed is gone all the same.
        Err(err) => match host.live() {
            Ok(live) if entry.terminal().in_list(&live).is_none() => Closing::Gone,
            _ => Closing::Failed(err),
        },
    };
    if !matches!(closing, Closing::Failed(_)) {
        registry::close(held, entry, now)?;
    }
    Ok(closing)
}

/// The run a new dean or tutor takes over from. Strikes that cannot be read leave it
/// following none, since a struck run is never followed.
fn followed<'a>(
    vault: &Vault,
    runs: &'a [runs::Run],
    role: &str,
    topic: Option<&str>,
    node: Option<&str>,
) -> Option<&'a runs::Run> {
    if !session::continues(role) {
        return None;
    }
    match strike::struck_in_logs(vault) {
        Ok(strikes) => runs::followed(runs, &strikes, role, topic, node),
        Err(err) => {
            eprintln!(
                "warning: the strikes cannot be read, so this session takes over from no \
                 earlier one: {err:#}"
            );
            None
        }
    }
}

/// Prints a line of plain output, which `--json` replaces.
fn say(json: bool, line: &str) {
    if !json {
        println!("{line}");
    }
}

/// How `show_open` shows the work: to the front or not, for real or as a dry run, in what
/// output, and the placement check the learner asks the dean for through the channel.
struct Shown<'a> {
    to_front: bool,
    dry_run: bool,
    json: bool,
    placement: Option<&'a session::Placement>,
}

/// The work is open already: brings its session to the front, unless the learner talks
/// to sessions through a surface, and hands off to it.
fn show_open(
    root: &Path,
    host: &dyn Host,
    open: &Entry,
    caller: Option<&Entry>,
    shown: Shown,
    now: Time,
) -> Result<i32> {
    let Shown {
        to_front,
        dry_run,
        json,
        placement,
    } = shown;
    say(
        json,
        &format!("{} is already open: {}", open.role, open.name),
    );
    if dry_run {
        if let Some(placement) = placement {
            println!("would tell {}: {}", open.name, placement.request());
        }
        if let Some(caller) = caller {
            println!("would close {}", caller.name);
        }
        return Ok(0);
    }
    let mut view = StartView::new(&open.role, open.topic.as_deref(), open.node.as_deref());
    view.id = Some(open.id.clone());
    view.run = Some(open.started);
    view.name = Some(open.name.clone());
    if to_front {
        match host.show(open.terminal()) {
            Ok(Showed::Front) => view.shown = true,
            Ok(Showed::Gone) => {
                let reason = format!("{} has just closed; start it again", open.name);
                undone(reason, &mut view, json);
            }
            Ok(Showed::Nowhere) => say(
                json,
                &format!(
                    "could not bring {} to the front; open it in herdr-app or with `hc attach {}`",
                    open.name, open.name
                ),
            ),
            Err(err) => eprintln!("could not show {}: {err:#}", open.name),
        }
    } else {
        say(
            json,
            &format!(
                "it stays behind the learner's tab; they reach it through the channel, or with \
                 `opsi sessions focus {}`",
                open.name
            ),
        );
    }
    if let Some(placement) = placement {
        ask_for_placement(root, host, open, placement, &mut view, json)?;
    }
    let leaving = if view.shown || !to_front {
        caller_leaving(root, caller, now, &mut view, json)
    } else {
        None
    };
    if json {
        print_json(&view)?;
    }
    if let Some((caller, held)) = leaving {
        close_caller(host, caller, held, json);
    }
    Ok(0)
}

/// How long a start waits for an open dean that is working to stop, before it gives up
/// passing on the learner's request: short enough that the start, with all else it may wait
/// for, stays within the 90 s a surface allows it.
const PLACEMENT_WAIT: std::time::Duration = std::time::Duration::from_secs(15);

/// The session the start found open has gone, so the start did not work.
fn undone(reason: String, view: &mut StartView, json: bool) {
    say(json, &reason);
    view.reason = Some(reason);
}

/// Asks the open dean, in the learner's words and as a tell from them, for the placement
/// check. A dean that has closed since it was found leaves the start undone; one that is
/// open but does not take the request leaves it succeeded, with a warning.
fn ask_for_placement(
    root: &Path,
    host: &dyn Host,
    dean: &Entry,
    placement: &session::Placement,
    view: &mut StartView,
    json: bool,
) -> Result<()> {
    let target = channel::Target {
        session: &dean.id,
        run: Some(dean.started),
    };
    let request = placement.request();
    // Another start may have opened the dean since this command began. Timed from then, the
    // dean would seem to start in the future, and so would not count as still starting.
    let now = clock::now()?;
    let told = channel::tell_for_start(root, host, target, &request, PLACEMENT_WAIT, now);
    let failed = |why: String| {
        format!(
            "{} did not get your request to start the placement check for {} in {}: {why}",
            channel::who(&dean.role),
            placement.module_title,
            placement.topic_title
        )
    };
    match told {
        Ok(delivery) if delivery.delivered => {
            say(
                json,
                &format!("told {}: {request}", channel::who(&dean.role)),
            );
        }
        Ok(delivery) if delivery.found_closed(&dean.role) => {
            let reason = format!(
                "{} has just closed; press Start again",
                channel::who(&dean.role)
            );
            undone(reason, view, json);
        }
        Ok(delivery) => {
            let why = delivery
                .reason
                .unwrap_or_else(|| "opsi gave no reason".to_string());
            view.warn(json, failed(why));
        }
        Err(err) => view.warn(json, failed(format!("{err:#}"))),
    }
    Ok(())
}

fn strike_command(target: &str, since: Option<&str>, reason: Option<String>) -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let by = source(&vault)?;
    if by.role.as_deref() != Some("dean") {
        bail!("only the dean strikes a session, and never its own");
    }
    let Some(reason) = reason.map(|reason| reason.trim().to_string()) else {
        bail!("a strike needs --reason, which the learner is told");
    };
    if reason.is_empty() {
        bail!("a strike needs --reason, which the learner is told");
    }
    if target == record::MANUAL_SESSION {
        bail!(
            "manual records are the learner's own, not a session's, so they cannot be struck; \
             a level set by hand changes with `opsi override`"
        );
    }
    let since = since
        .map(|since| strike::parse_time(since, now))
        .transpose()?;
    let host = host::find();
    let live = match host.as_deref() {
        Some(host) => Sessions::load(&vault.root, host)?.entries,
        None => Vec::new(),
    };
    let runs = runs::all(&vault.root)?;
    let topics = vault.load_topics()?;
    // A name stands for the open session that holds it; ids are reused, names more so.
    let named = live
        .iter()
        .find(|entry| entry.name == target && entry.id != target);
    let target = match named {
        Some(_) if since.is_some() => bail!(
            "a name names the open session, so it takes no --since; give the id with --since \
             to name another run of it"
        ),
        Some(entry) => {
            let run = runs::Run {
                entry: entry.clone(),
                closed: None,
                follows: None,
            };
            strike::Target::of_run(&runs, &run)
        }
        None => {
            let closed_name = runs
                .iter()
                .any(|run| run.entry.name == target && run.entry.id != target);
            if closed_name {
                bail!(
                    "{target} is not open; name a closed session by its id, which \
                     `opsi sessions --past` lists"
                );
            }
            strike::resolve(&topics, &runs, target, since, now)?
        }
    };
    // Which run the target is was decided once, by `strike::resolve`; these only ask it.
    let own = match &by.run {
        Some(run) => target.run.as_ref().is_some_and(|target| target.is(run)),
        None => by.session == target.session,
    };
    if own {
        bail!("only the dean strikes a session, and never its own");
    }
    let what = target.describe(now);
    let found = strike::find(&topics, &target, now);
    if found.is_empty() {
        bail!(
            "{what} recorded nothing in this vault, so there is nothing to strike; its messages \
             and notes stand"
        );
    }
    // Struck already: a strike that stopped before taking its notes back is finished.
    let already = |found: &[strike::Found]| {
        found
            .iter()
            .all(|found| found.counted == 0 && found.stand == 0)
    };

    // A session still open would go on writing after the strike, so it closes first.
    let still_open = target
        .run
        .as_ref()
        .and_then(|run| live.iter().find(|entry| run.is(entry)));
    if let (Some(host), Some(entry)) = (host.as_deref(), still_open) {
        let held = registry::hold(&vault.root)?;
        match close_registered(&held, host, entry, now)? {
            Closing::Closed => println!("closed {}, which was still open", entry.name),
            Closing::Gone => println!("{} had closed already", entry.name),
            Closing::Failed(err) => {
                return Err(err.context(format!("closing {} before striking it", entry.name)));
            }
        }
    }
    // A struck run the host no longer lists has ended too, so its registration goes, and it
    // holds back no check when the host cannot be asked.
    let gone = match &target.run {
        Some(run) if still_open.is_none() => registry::read(&vault.root)?
            .into_iter()
            .find(|entry| run.is(entry)),
        _ => None,
    };
    if let Some(entry) = gone {
        registry::close(&registry::hold(&vault.root)?, &entry, now)?;
    }

    let lock = vault::lock(&vault.root, "log")?;
    let topics = vault.load_topics()?;
    let found = strike::find(&topics, &target, now);
    if already(&found) {
        println!("{what} was struck already; taking back what is left of its notes");
    } else {
        println!("struck {what}");
    }
    for found in found
        .iter()
        .filter(|found| found.counted > 0 || found.stand > 0)
    {
        let path = vault.root.join(&found.topic).join("log.jsonl");
        if let Some(repaired) = evidence::append(&path, &strike::line(&target, &reason, &by, now))?
        {
            eprintln!("warning: {repaired}");
        }
        if found.counted > 0 {
            let verb = if found.counted == 1 {
                "counts"
            } else {
                "count"
            };
            println!(
                "{} in {} no longer {verb}",
                render::count(found.counted, "record"),
                found.topic
            );
        }
        if found.stand > 0 {
            let (appeals, stand) = match found.stand {
                1 => ("its appeal", "stands"),
                _ => ("its appeals", "stand"),
            };
            println!(
                "{appeals} in {} {stand}, since the dean ruled on {}",
                found.topic,
                if found.stand == 1 { "it" } else { "them" }
            );
        }
    }
    drop(lock);

    let notes = vault::lock(&vault.root, "notes")?;
    for line in strike::take_back(&vault, &topics, &target, now, &by)? {
        println!("{line}");
    }
    drop(notes);
    let topics = vault.load_topics()?;
    let state = state::derive(&topics, &vault.config, now);
    if let Err(err) = render::write_state(&vault, &topics, &state, now) {
        eprintln!("warning: could not write the state file: {err:#}");
    }
    Ok(0)
}

/// A builder or scout works in the background and nobody hands off from it, so it ends
/// its own session once the note the dean reads is written.
fn end_session() -> Result<i32> {
    let vault = Vault::find()?;
    let Some(host) = host::find() else {
        bail!(
            "{}, so opsi cannot end this session; exit the agent instead",
            host::MISSING
        );
    };
    let Some(terminal) = host.current()? else {
        bail!("this process does not run in a session opsi can see");
    };
    let Some(entry) = registry::caller(&vault.root, host.name(), &terminal)? else {
        bail!(
            "this session ({}) is not a session of this vault",
            terminal.id
        );
    };
    if !matches!(entry.role.as_str(), "builder" | "scout") {
        bail!(
            "only a builder or scout ends its own session; a {} hands off with `opsi start`",
            entry.role
        );
    }
    let topic = entry.topic.as_deref().unwrap_or_default();
    // Only a note of this run counts: the host may have given its id to an earlier one. The
    // run a note records says so; a note from before notes recorded it goes by its time.
    let written = note::written(&vault.root)?.into_iter().any(|written| {
        written.session == entry.id
            && written.topic == topic
            && written.file.starts_with(note::SESSIONS)
            && match written.run {
                Some(run) => run == entry.started,
                None => written.ts >= entry.started,
            }
    });
    if !written {
        let name = match entry.node.as_deref() {
            Some(_) => String::new(),
            None => " --name <module>".to_string(),
        };
        bail!(
            "write your session note first, with `opsi note session {topic}{name}`: the dean \
             reads it to know what you did"
        );
    }
    let held = unregister_caller(&vault.root, &entry, clock::now()?)?;
    close_caller(host.as_ref(), &entry, held, false);
    Ok(0)
}

/// Takes the session opsi runs in out of the registry, and holds the sends lock until its
/// terminal is closed. Closing the terminal may end this process, so it leaves the registry
/// first, and its terminal closes last, after all output.
fn unregister_caller(root: &Path, caller: &Entry, now: Time) -> Result<Held> {
    let held = registry::hold(root)?;
    registry::close(&held, caller, now)?;
    Ok(held)
}

/// The caller, once it has left the registry, to close after the view is out. One that cannot
/// leave stays open, and the view says so.
fn caller_leaving<'e>(
    root: &Path,
    caller: Option<&'e Entry>,
    now: Time,
    view: &mut StartView,
    json: bool,
) -> Option<(&'e Entry, Held)> {
    let caller = caller?;
    match unregister_caller(root, caller, now) {
        Ok(held) => Some((caller, held)),
        Err(err) => {
            let warning = format!("could not close {}, which stays open: {err:#}", caller.name);
            view.warn(json, warning);
            None
        }
    }
}

/// Closes the terminal of the session opsi runs in, which has left the registry under `held`.
fn close_caller(host: &dyn Host, caller: &Entry, held: Held, json: bool) {
    say(json, "this session closes now");
    // This process may end with the terminal, so what it printed goes out first.
    let _ = std::io::stdout().flush();
    match host.close(caller.terminal()) {
        Ok(true) => {}
        Ok(false) => eprintln!(
            "{} was not there to close: its terminal has ended or holds another session now",
            caller.name
        ),
        Err(err) => eprintln!(
            "could not close {}, which opsi no longer counts as open: {err:#}",
            caller.name
        ),
    }
    drop(held);
}

fn sessions(json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let Some(host) = host::find() else {
        let message = format!("{}, so opsi cannot see live sessions", host::MISSING);
        if json {
            eprintln!("{message}");
            println!("[]");
        } else {
            println!("{message}");
        }
        return Ok(0);
    };
    let sessions = Sessions::load(&vault.root, host.as_ref())?;
    let mut views = session::session_views(&sessions.entries, &sessions.live, host.as_ref());
    let log = channel::read(&vault.root)?;
    let runs = runs::all(&vault.root)?;
    for (view, entry) in views.iter_mut().zip(session::sorted(&sessions.entries)) {
        view.question = channel::open_question(&log, &entry);
        let run = runs.iter().rfind(|run| run.is(&entry));
        view.follows = run.and_then(|run| run.follows.clone());
        // With the channel off no results can be sent, so no surface follows the exam.
        if entry.role == "examiner" && vault.config.learner.channel {
            view.examining = Some(!channel::posted_results(&log, &entry));
        }
    }
    if json {
        print_json(&views)?;
    } else {
        print!("{}", session::sessions_text(&views));
    }
    Ok(0)
}

/// A session as `opsi sessions --past` lists it: one run, from its start to its close.
#[derive(Serialize)]
struct PastRun {
    id: String,
    name: String,
    role: String,
    topic: Option<String>,
    node: Option<String>,
    /// Its start, which names the run, as `run` does in `opsi messages`.
    run: Time,
    /// When opsi closed it or saw it gone; None when it did not see it end.
    closed: Option<Time>,
    /// The host lists it as live now.
    open: bool,
    /// The earlier run it took over from.
    #[serde(skip_serializing_if = "Option::is_none")]
    follows: Option<runs::Follows>,
    /// Records it left that still count, by subject.
    records: BTreeMap<String, usize>,
    /// Records it left that a strike took out, by subject.
    struck: BTreeMap<String, usize>,
    messages: usize,
    /// The exams, reviews and teach-backs it graded that still count, oldest first, as
    /// `opsi today` gives the day's results.
    results: Vec<plan::GradedResult>,
}

fn past_sessions(count: usize, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let now = clock::now()?;
    let runs = runs::all(&vault.root)?;
    let topics = vault.load_topics()?;
    let state = state::derive(&topics, &vault.config, now);
    let log = channel::read(&vault.root)?;
    // A run opsi did not see end is open only while the host lists it; without a host,
    // opsi cannot tell, and says open.
    let live = host::find().and_then(|host| host.live().ok());
    let mut views = Vec::new();
    for run in runs.iter().rev().take(count) {
        let entry = &run.entry;
        let ours = |session: &str, line_run: Option<Time>, ts: Time| {
            session == entry.id && runs::of_line(&runs, session, line_run, ts) == Some(run)
        };
        let mut view = PastRun {
            id: entry.id.clone(),
            name: entry.name.clone(),
            role: entry.role.clone(),
            topic: entry.topic.clone(),
            node: entry.node.clone(),
            run: entry.started.with_timezone(now.offset()),
            closed: run.closed.map(|closed| closed.with_timezone(now.offset())),
            open: run.closed.is_none()
                && runs::latest(&runs, run)
                && live
                    .as_ref()
                    .is_none_or(|live| entry.terminal().in_list(live).is_some()),
            follows: run.follows.clone(),
            records: BTreeMap::new(),
            struck: BTreeMap::new(),
            messages: 0,
            results: Vec::new(),
        };
        for topic in &topics {
            for record in topic
                .log
                .iter()
                .filter(|record| record.kind != Kind::Strike)
            {
                if !ours(&record.session, record.run, record.ts) {
                    continue;
                }
                let taken = evidence::is_struck(&topic.log, record)
                    && !evidence::ruled_on(&topic.log, record);
                let tally = match taken {
                    true => &mut view.struck,
                    false => &mut view.records,
                };
                *tally.entry(topic.name.clone()).or_default() += 1;
            }
            // A lesson gone from the graph is gone from every view, as derivation ignores it.
            for record in &topic.records {
                if record.kind.is_exam()
                    && topic.graph.node(&record.node).is_some()
                    && ours(&record.session, record.run, record.ts)
                {
                    let result = plan::graded_result(topic, record, &state, &vault.config, now);
                    view.results.push(result);
                }
            }
        }
        view.results.sort_by_key(|result| result.at);
        let mut seen = Vec::new();
        for message in &log {
            if ours(&message.session, message.run, message.ts) && !seen.contains(&&message.id) {
                seen.push(&message.id);
            }
        }
        view.messages = seen.len();
        views.push(view);
    }
    if json {
        print_json(&views)?;
        return Ok(0);
    }
    if views.is_empty() {
        println!("no sessions yet");
    }
    for view in &views {
        let place = match (&view.topic, &view.node) {
            (Some(topic), Some(node)) => format!("{topic}/{node}"),
            (Some(topic), None) => topic.clone(),
            _ => "-".to_string(),
        };
        let closed = match view.closed {
            Some(closed) if closed.date_naive() == view.run.date_naive() => {
                format!("closed {}", closed.format("%H:%M"))
            }
            Some(closed) => format!("closed {}", record::when(closed, now)),
            None if view.open => "open".to_string(),
            None => "ended".to_string(),
        };
        let mut what = Vec::new();
        for (topic, count) in &view.records {
            what.push(format!("{} in {topic}", render::count(*count, "record")));
        }
        for (topic, count) in &view.struck {
            what.push(format!(
                "{} struck in {topic}",
                render::count(*count, "record")
            ));
        }
        what.push(render::count(view.messages, "message"));
        println!(
            "{:<6} {:<9} {:<14} {}, {closed}: {}",
            view.id,
            view.role,
            place,
            record::when(view.run, now),
            what.join(", ")
        );
    }
    Ok(0)
}

/// What `opsi sessions focus` did.
#[derive(Serialize)]
struct Focused {
    shown: bool,
    id: Option<String>,
    name: Option<String>,
    reason: Option<String>,
    /// The command that puts a terminal on the session, while it is live.
    attach: Option<Vec<String>>,
}

fn focus(target: &str, json: bool) -> Result<i32> {
    let vault = Vault::find()?;
    let focused = match host::find() {
        Some(host) => show_session(&vault, host.as_ref(), target)?,
        None => Focused {
            shown: false,
            id: None,
            name: None,
            reason: Some(format!("no session can be shown here: {}", host::MISSING)),
            attach: None,
        },
    };
    if json {
        print_json(&focused)?;
    } else if focused.shown {
        println!("showed {}", focused.name.as_deref().unwrap_or(target));
    } else if let Some(reason) = &focused.reason {
        eprintln!("{reason}");
    }
    Ok(if focused.shown { 0 } else { 1 })
}

/// Shows the vault's session with this id or name, or says why not.
fn show_session(vault: &Vault, host: &dyn Host, target: &str) -> Result<Focused> {
    let sessions = Sessions::load(&vault.root, host)?;
    let Some(entry) = sessions.find(target).cloned() else {
        return Ok(Focused {
            shown: false,
            id: None,
            name: None,
            reason: Some("there is no such session".to_string()),
            attach: None,
        });
    };
    let who = channel::who(&entry.role);
    let mut focused = Focused {
        shown: false,
        id: Some(entry.id.clone()),
        name: Some(entry.name.clone()),
        reason: None,
        attach: None,
    };
    if !sessions.is_open(&entry) {
        focused.reason = Some(format!("{who} has closed"));
        return Ok(focused);
    }
    focused.attach = Some(host.attach(&entry.id));
    match host.show(entry.terminal()) {
        Ok(Showed::Front) => focused.shown = true,
        Ok(Showed::Gone) => {
            focused.attach = None;
            focused.reason = Some(format!("{who} has closed"));
        }
        Ok(Showed::Nowhere) => {
            focused.reason = Some(format!(
                "{who} is not open in a tab of your window, so it cannot be shown"
            ))
        }
        Err(_) => focused.reason = Some(format!("{who} could not be shown; try again shortly")),
    }
    Ok(focused)
}

/// Whether two paths name one directory, which need not exist yet.
fn same_dir(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => std::path::absolute(a).ok() == std::path::absolute(b).ok(),
    }
}

fn absolute(path: &Path) -> Result<PathBuf> {
    std::fs::canonicalize(path).with_context(|| format!("resolving {}", path.display()))
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use chrono::DateTime;

    use super::{Closing, close_registered, close_unstarted, more_refusal};
    use crate::clock::Time;
    use crate::host::fake::{FakeHost, on_herdr};
    use crate::host::herdr::{self, LONGEST_HOLD};
    use crate::registry::{self, Entry};

    fn at(text: &str) -> Time {
        DateTime::parse_from_rfc3339(text).unwrap()
    }

    fn tutor(id: &str) -> Entry {
        Entry {
            id: id.to_string(),
            host: "fake".to_string(),
            name: format!("name-{id}"),
            role: "tutor".to_string(),
            topic: Some("rust".to_string()),
            node: None,
            started: at("2026-11-14T18:00:00Z"),
            instance: None,
            claimed: false,
        }
    }

    /// A host listing one terminal under `name`, opened in `root` at `made`.
    fn opened(root: &Path, name: &str, made: Time) -> FakeHost {
        let host = FakeHost::new(&["t7"], None);
        {
            let mut live = host.live.borrow_mut();
            live[0].name = Some(name.to_string());
            live[0].cwd = Some(root.to_path_buf());
            live[0].made = Some(made);
        }
        host
    }

    fn dean(started: Time) -> Entry {
        Entry {
            id: "t5".to_string(),
            host: "fake".to_string(),
            name: "name-t5".to_string(),
            role: "dean".to_string(),
            topic: None,
            node: None,
            started,
            instance: None,
            claimed: false,
        }
    }

    fn ownership() -> crate::session::Placement {
        crate::session::Placement {
            topic: "rust".to_string(),
            topic_title: "Rust".to_string(),
            module: "r1".to_string(),
            module_title: "Ownership".to_string(),
            node: "r1.1".to_string(),
        }
    }

    #[test]
    fn a_dean_that_closed_before_the_request_reached_it_is_a_start_that_did_not_work() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let open = dean(at("2026-11-14T17:00:00Z"));
        registry::add(&registry::hold(root).unwrap(), open.clone(), None).unwrap();
        let host = FakeHost::new(&[], None);
        let mut view = super::StartView::new("dean", None, None);
        super::ask_for_placement(root, &host, &open, &ownership(), &mut view, true).unwrap();
        assert_eq!(
            view.reason.as_deref(),
            Some("the dean has just closed; press Start again")
        );
        assert!(view.warnings.is_empty(), "{:?}", view.warnings);
    }

    #[test]
    fn a_placement_request_is_timed_from_when_it_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        // Another start registered the dean after this one began.
        let began = at("2026-11-14T18:00:00Z");
        let open = dean(crate::clock::now().unwrap());
        registry::add(&registry::hold(root).unwrap(), open.clone(), None).unwrap();
        let host = FakeHost::new(&["t5"], None);
        host.live.borrow_mut()[0].status = Some("blocked".to_string());
        let shown = super::Shown {
            to_front: false,
            dry_run: false,
            json: true,
            placement: Some(&ownership()),
        };
        super::show_open(root, &host, &open, None, shown, began).unwrap();
        let log = crate::channel::read(root).unwrap();
        assert_eq!(log.len(), 1);
        assert!(
            log[0].ts >= open.started,
            "{} < {}",
            log[0].ts,
            open.started
        );
    }

    #[test]
    fn a_placement_checks_start_ends_within_the_time_a_surface_gives_it() {
        use std::time::Duration;
        // What the first look found closes before the lock, so a second round looks for a
        // place, takes the lock and looks again.
        let before = herdr::LIST + 2 * (registry::LOCK_WAIT + herdr::LIST) + herdr::PLACE;
        // The tell's last try begins just before its wait is over.
        let tell = super::PLACEMENT_WAIT
            + crate::channel::WAIT_STEP
            + registry::LOCK_WAIT
            + registry::SEND_HOLD
            + herdr::OVERRUN;
        let failed_start = herdr::RUN + registry::LOCK_WAIT + herdr::LIST + herdr::CLOSE;
        let started = herdr::RUN + herdr::PRESENT;
        // Each of the three waits for the lock may end one poll late.
        let polls = 3 * crate::vault::LOCK_POLL;
        assert_eq!(before + tell + polls, Duration::from_millis(77_800));
        assert!(failed_start < tell);
        assert!(started < tell);
        // The surfaces stop a start after 90 s; the rest is for opsi's files and processes.
        assert!(before + tell + polls <= Duration::from_secs(78));
    }

    #[test]
    fn a_hand_off_to_the_dean_ends_within_the_time_the_docs_give_it() {
        use std::time::Duration;
        // Asking hc which terminal the caller is, then two rounds as from a surface, where
        // looking for a place asks again and, when hc cannot say, searches as a surface does.
        let current = herdr::LIST;
        let place = herdr::LIST + herdr::PLACE;
        let before = current + herdr::LIST + 2 * (registry::LOCK_WAIT + herdr::LIST) + place;
        let shown = 3 * herdr::LIST;
        let failed_start = herdr::RUN + registry::LOCK_WAIT + herdr::LIST + herdr::CLOSE;
        let started = herdr::RUN + herdr::PRESENT;
        // The caller leaves the registry under the lock, then closes.
        let leaving = registry::LOCK_WAIT + herdr::CLOSE;
        let polls = 3 * crate::vault::LOCK_POLL;
        assert_eq!(
            before + started + leaving + polls,
            Duration::from_millis(81_850)
        );
        assert!(shown < started && failed_start < started + leaving);
        assert!(before + started + leaving + polls <= Duration::from_secs(82));
    }

    #[test]
    fn closing_a_session_whose_kill_fails_holds_the_lock_no_longer_than_herdr_allows() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let entry = tutor("t1");
        registry::add(&registry::hold(root).unwrap(), entry.clone(), None).unwrap();
        let mut host = FakeHost::new(&["t1"], None);
        host.close_fails = true;
        let held = registry::hold(root).unwrap();
        let closing = close_registered(&held, &host, &entry, at("2026-11-14T19:00:00Z")).unwrap();
        assert!(matches!(closing, Closing::Failed(_)));
        let calls = host.calls.borrow();
        assert!(calls.contains(&"close"), "{calls:?}");
        assert!(on_herdr(&calls) <= LONGEST_HOLD, "{calls:?}");
    }

    #[test]
    fn closing_what_a_failed_start_opened_holds_the_lock_no_longer_than_herdr_allows() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let began = at("2026-11-14T19:00:00Z");
        for fails in [false, true] {
            let mut host = opened(&root, "opsi-builder-rust", at("2026-11-14T19:00:01Z"));
            host.close_fails = fails;
            let outcome = close_unstarted(&root, &host, "opsi-builder-rust", began);
            assert!(outcome.contains("its terminal had opened"), "{outcome}");
            let calls = host.calls.borrow();
            assert!(calls.contains(&"close"), "{calls:?}");
            assert!(on_herdr(&calls) <= LONGEST_HOLD, "{calls:?}");
        }
    }

    #[test]
    fn a_failed_start_closes_only_a_terminal_made_since_it_began_in_the_vaults_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let other = tempfile::tempdir().unwrap();
        let began = at("2026-11-14T19:00:00Z");
        let name = "opsi-builder-rust";

        let host = opened(&root, name, began);
        let outcome = close_unstarted(&root, &host, name, began);
        assert_eq!(outcome, "but its terminal had opened, so it was closed");
        assert!(host.live.borrow().is_empty());

        let doubtful = [
            opened(other.path(), name, began),
            opened(&root, name, at("2026-11-14T18:59:59Z")),
            opened(&root, "opsi-builder-rust-2", began),
        ];
        for host in doubtful {
            let outcome = close_unstarted(&root, &host, name, began);
            assert_eq!(host.live.borrow().len(), 1, "{outcome}");
            assert!(!host.calls.borrow().contains(&"close"), "{outcome}");
        }

        let mut unsaid = opened(&root, name, began);
        unsaid.live.get_mut()[0].made = None;
        let outcome = close_unstarted(&root, &unsaid, name, began);
        assert!(outcome.contains("it left open t7"), "{outcome}");
        assert_eq!(unsaid.live.borrow().len(), 1);

        let mut twice = opened(&root, name, began);
        let second = twice.live.get_mut()[0].clone();
        twice.live.get_mut().push(crate::host::Live {
            id: "t8".to_string(),
            ..second
        });
        let outcome = close_unstarted(&root, &twice, name, began);
        assert!(outcome.contains("it left open t7, t8"), "{outcome}");
        assert_eq!(twice.live.borrow().len(), 2);
    }
    #[test]
    fn the_more_refusal_says_what_is_left_of_the_day() {
        assert_eq!(
            more_refusal(1, 0),
            "1 minute is done today, so --more takes at most 1439: a day is 24 hours"
        );
        assert_eq!(
            more_refusal(0, 1),
            "lessons under way have used 1 minute of today, so --more takes at most 1439: a \
             day is 24 hours"
        );
        assert_eq!(
            more_refusal(15, 1),
            "15 minutes are done today and lessons under way have used 1 more, so --more takes \
             at most 1424: a day is 24 hours"
        );
        assert_eq!(
            more_refusal(1440, 0),
            "1440 minutes are done today, so the day has no time left for --more: a day is 24 \
             hours"
        );
        assert_eq!(
            more_refusal(1430, 20),
            "1430 minutes are done today and lessons under way have used 20 more, so the day \
             has no time left for --more: a day is 24 hours"
        );
    }
}
