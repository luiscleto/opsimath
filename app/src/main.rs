//! The opsimath app: a desktop window over the `opsi` binary.
//!
//!     opsimath [study-folder]
//!
//! Without a study folder it opens the one it opened last, or first open.

mod alert;
mod confine;
mod controls;
mod day;
mod drafts;
mod files;
mod hold;
mod home;
mod lab;
mod lesson_sheet;
mod markdown;
mod math;
mod model;
mod opsi;
mod picture;
mod room;
#[cfg(test)]
mod scratch;
mod send;
mod settings;
mod setup;
mod setup_view;
mod subjects;
mod syntax;
mod terminal;
mod theme;
mod thread;
mod topbar;
mod viewed;
mod views;
mod watch;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Result, bail};
use gpui_kit::*;

use crate::opsi::Opsi;
use crate::setup::Launch;
use crate::setup_view::{Setup, SetupEvent};
use crate::window::{OpenVault, Workspace};

#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = opsimath)]
pub struct SwitchTheme;

#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = opsimath)]
pub struct GoHome;

#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = opsimath)]
pub struct ToggleSubjects;

#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = opsimath)]
pub struct ToggleLab;

#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = opsimath)]
pub struct ToggleSettings;

/// The folder named on the command line, if one is.
fn given() -> Result<Option<PathBuf>> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, _) => Ok(None),
        (Some(dir), None) => Ok(Some(PathBuf::from(dir))),
        (Some(_), Some(_)) => bail!("usage: opsimath [study-folder]"),
    }
}

/// The window's content: first open, or the open vault.
struct Root {
    /// None only while the first screen is being made.
    screen: Option<Screen>,
    theme: theme::Choice,
    widths: settings::Widths,
    /// The app notifies when a session starts to wait for the learner.
    notifications: bool,
    _watch: Option<Subscription>,
}

enum Screen {
    Setup(Entity<Setup>),
    Vault(Entity<Workspace>),
}

impl Root {
    fn new(
        launch: Launch,
        theme: theme::Choice,
        widths: settings::Widths,
        notifications: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Root {
        let mut root = Root {
            screen: None,
            theme,
            widths,
            notifications,
            _watch: None,
        };
        match launch {
            Launch::Open(dir) => root.open(dir, window, cx),
            Launch::FirstOpen(gone) => root.set_up(None, gone, window, cx),
        }
        let root_entity = cx.entity();
        window.on_window_should_close(cx, move |window, cx| {
            root_entity.update(cx, |root, cx| root.should_close_window(window, cx))
        });
        root
    }

    fn should_close_window(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match &self.screen {
            Some(Screen::Vault(workspace)) => workspace.update(cx, |workspace, cx| {
                workspace.should_close_window(window, cx)
            }),
            _ => true,
        }
    }

    /// Opens the vault in `dir` and remembers it for the next start.
    fn open(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let kept = dir.clone();
        remember_with("vault", "the study folder", cx, move || {
            let kept = kept.canonicalize().unwrap_or(kept);
            // A path that is not UTF-8 is not written at all, rather than written wrong.
            kept.to_str()
                .map(str::to_string)
                .ok_or_else(|| anyhow::anyhow!("{} is not UTF-8", kept.display()))
        });
        let (theme, widths, notifications) = (self.theme, self.widths, self.notifications);
        let workspace =
            cx.new(|cx| Workspace::new(Opsi::new(dir), theme, widths, notifications, window, cx));
        self._watch = Some(cx.subscribe_in(
            &workspace,
            window,
            |root, _, event: &OpenVault, window, cx| {
                root.switch(event.0.clone(), event.1, window, cx)
            },
        ));
        let reply_box = workspace.read(cx).reply_box();
        reply_box.update(cx, |state, cx| state.focus(window, cx));
        self.screen = Some(Screen::Vault(workspace));
        cx.notify();
    }

    /// First open, with `folder` in its field.
    fn set_up(
        &mut self,
        folder: Option<PathBuf>,
        gone: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let setup = cx.new(|cx| Setup::new(folder, gone, theme, window, cx));
        self._watch = Some(cx.subscribe_in(
            &setup,
            window,
            |root, setup, event: &SetupEvent, window, cx| match event {
                SetupEvent::Open(dir) => {
                    root.theme = setup.read(cx).theme();
                    root.open(dir.clone(), window, cx)
                }
            },
        ));
        setup.update(cx, |setup, cx| setup.focus(window, cx));
        self.screen = Some(Screen::Setup(setup));
        cx.notify();
    }

    /// Another folder from Settings: its vault, readied there, opens; any other folder
    /// goes to first open, filled in.
    fn switch(&mut self, dir: PathBuf, vault: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(Screen::Vault(workspace)) = &self.screen {
            self.theme = workspace.read(cx).theme();
            self.widths = workspace.read(cx).widths();
            self.notifications = workspace.read(cx).notifications();
        }
        if vault {
            self.open(dir, window, cx);
        } else {
            self.set_up(Some(dir), None, window, cx);
        }
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Every frame of the window passes here, first open's and Settings' too, so
        // pictures kept for a page no longer drawn are let go.
        controls::begin_frame();
        files::end_frame_once_drawn(window, cx);
        thread::end_formula_frame(window, cx);
        let content = match &self.screen {
            Some(Screen::Setup(setup)) => setup.clone().into_any_element(),
            Some(Screen::Vault(workspace)) => workspace.clone().into_any_element(),
            None => div().into_any_element(),
        };
        div()
            .size_full()
            .capture_any_mouse_down(|_, _, cx| controls::clear_app_focus(cx))
            .capture_action(copy_selection)
            .child(content)
    }
}

/// Copy, taken before gpui-base's own, which trims what it copies.
fn copy_selection(_: &base::input::Copy, window: &mut Window, cx: &mut App) {
    let in_text_box = window
        .context_stack()
        .iter()
        .any(|context| context.contains("Input"));
    let selected = base::TextSelection::selected_text(window, cx);
    if let Some(text) = markdown::copied_selection(&selected, in_text_box) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        cx.stop_propagation();
    }
}

fn main() -> ExitCode {
    let launch = match given()
        .and_then(|given| setup::launch(given, settings::remembered_vault(), setup::is_vault))
    {
        Ok(launch) => launch,
        Err(error) => {
            eprintln!("{error:#}");
            return ExitCode::FAILURE;
        }
    };
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            if let Err(error) = theme::load(cx) {
                eprintln!("{error:#}");
            }
            cx.bind_keys([
                KeyBinding::new("ctrl-shift-t", SwitchTheme, None),
                KeyBinding::new("ctrl-1", GoHome, None),
                KeyBinding::new("ctrl-2", ToggleSubjects, None),
                KeyBinding::new("ctrl-3", ToggleLab, None),
                KeyBinding::new("ctrl-,", ToggleSettings, None),
            ]);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1280.), px(800.)),
                ))),
                titlebar: Some(TitlebarOptions {
                    title: Some("opsimath".into()),
                    ..Default::default()
                }),
                app_id: Some("opsimath".into()),
                ..Default::default()
            };
            let choice = theme::Choice::remembered();
            let widths = settings::remembered_widths();
            let notifications = settings::remembered_notifications();
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                theme::apply(choice, window, cx);
                cx.new(|cx| Root::new(launch, choice, widths, notifications, window, cx))
            });
            if let Err(error) = opened {
                eprintln!("could not open the window: {error:#}");
                cx.quit();
            }
        });
    ExitCode::SUCCESS
}

/// Writes a setting for the next run, away from the window. `what` names it in the
/// message that says it will not be remembered.
pub fn remember(name: &'static str, value: String, what: &'static str, cx: &App) {
    remember_with(name, what, cx, move || Ok(value));
}

/// Computes and writes a setting for the next run, away from the window, taking its
/// ticket now so a later choice always wins if two writes cross.
pub fn remember_with(
    name: &'static str,
    what: &'static str,
    cx: &App,
    value: impl FnOnce() -> anyhow::Result<String> + Send + 'static,
) {
    let ticket = settings::ticket(name);
    cx.background_executor()
        .spawn(async move {
            let written = value().and_then(|value| settings::write(name, &value, ticket));
            if let Err(error) = written {
                eprintln!("{what} will not be remembered: {error:#}");
            }
        })
        .detach();
}
