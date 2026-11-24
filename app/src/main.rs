//! The opsimath app: a desktop window over the `opsi` binary.
//!
//!     opsimath [vault]
//!
//! Without a vault it opens the one it opened last, or first open.

mod day;
mod drafts;
mod files;
mod home;
mod model;
mod opsi;
mod room;
mod settings;
mod setup;
mod setup_view;
mod subjects;
mod syntax;
mod theme;
mod thread;
mod views;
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

/// The folder named on the command line, if one is.
fn given() -> Result<Option<PathBuf>> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        (None, _) => Ok(None),
        (Some(dir), None) => Ok(Some(PathBuf::from(dir))),
        (Some(_), Some(_)) => bail!("usage: opsimath [vault]"),
    }
}

/// The window's content: first open, or the open vault.
struct Root {
    screen: Screen,
    theme: theme::Choice,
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Root {
        let mut root = Root {
            screen: Screen::Setup(cx.new(|cx| Setup::new(None, theme, window, cx))),
            theme,
            _watch: None,
        };
        match launch {
            Launch::Open(dir) => root.open(dir, window, cx),
            Launch::FirstOpen => root.set_up(None, window, cx),
        }
        root
    }

    /// Opens the vault in `dir` and remembers it for the next start.
    fn open(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let dir = dir.canonicalize().unwrap_or(dir);
        let kept = dir.display().to_string();
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = settings::write("vault", &kept) {
                    eprintln!("the vault will not be remembered: {error:#}");
                }
            })
            .detach();
        let theme = self.theme;
        let workspace = cx.new(|cx| Workspace::new(Opsi::new(dir), theme, window, cx));
        self._watch = Some(cx.subscribe_in(
            &workspace,
            window,
            |root, _, event: &OpenVault, window, cx| root.switch(event.0.clone(), window, cx),
        ));
        let composer = workspace.read(cx).composer();
        composer.update(cx, |state, cx| state.focus(window, cx));
        self.screen = Screen::Vault(workspace);
        cx.notify();
    }

    /// First open, with `folder` in its field.
    fn set_up(&mut self, folder: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let theme = theme::Choice::remembered();
        let setup = cx.new(|cx| Setup::new(folder, theme, window, cx));
        self._watch = Some(cx.subscribe_in(
            &setup,
            window,
            |root, _, event: &SetupEvent, window, cx| match event {
                SetupEvent::Open(dir) => {
                    root.theme = theme::Choice::remembered();
                    root.open(dir.clone(), window, cx)
                }
            },
        ));
        setup.update(cx, |setup, cx| setup.focus(window, cx));
        self.screen = Screen::Setup(setup);
        cx.notify();
    }

    /// Another folder from Settings: its vault opens with the learner channel on, or
    /// first open offers to make one there.
    fn switch(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if !setup::is_vault(&dir) {
            self.set_up(Some(dir), window, cx);
            return;
        }
        let opened = dir.clone();
        cx.spawn_in(window, async move |this, cx| {
            let turned = cx
                .background_executor()
                .spawn(async move { Opsi::new(opened).channel_on() })
                .await;
            if let Err(error) = turned {
                eprintln!("the learner channel could not be turned on: {error:#}");
            }
            let _ = this.update_in(cx, |this, window, cx| {
                this.theme = theme::Choice::remembered();
                this.open(dir, window, cx)
            });
        })
        .detach();
    }
}

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.screen {
            Screen::Setup(setup) => setup.clone().into_any_element(),
            Screen::Vault(workspace) => workspace.clone().into_any_element(),
        };
        div().size_full().child(content)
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
            cx.bind_keys([KeyBinding::new("ctrl-shift-t", SwitchTheme, None)]);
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
            let opened = gpui_kit::open_window(options, cx, |window, cx| {
                theme::apply(choice, window, cx);
                cx.new(|cx| Root::new(launch, choice, window, cx))
            });
            if let Err(error) = opened {
                eprintln!("could not open the window: {error:#}");
                cx.quit();
            }
        });
    ExitCode::SUCCESS
}
