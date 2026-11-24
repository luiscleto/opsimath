//! The opsimath app: a desktop window over the `opsi` binary.
//!
//!     opsimath <vault>

mod day;
mod home;
mod model;
mod opsi;
mod room;
mod settings;
mod subjects;
mod syntax;
mod theme;
mod thread;
mod views;
mod window;

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context as _, Result, bail};
use gpui_kit::*;

use crate::opsi::Opsi;
use crate::window::Workspace;

#[derive(Clone, PartialEq, Default, Debug, Action)]
#[action(namespace = opsimath)]
pub struct SwitchTheme;

fn vault() -> Result<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    let (Some(dir), None) = (args.next(), args.next()) else {
        bail!("usage: opsimath <vault>");
    };
    let dir = PathBuf::from(dir);
    if !dir.join("opsimath.toml").is_file() {
        bail!(
            "{} is not an opsimath vault: it has no opsimath.toml",
            dir.display()
        );
    }
    dir.canonicalize()
        .with_context(|| format!("reading {}", dir.display()))
}

fn main() -> ExitCode {
    let vault = match vault() {
        Ok(vault) => vault,
        Err(error) => {
            eprintln!("{error:#}");
            return ExitCode::FAILURE;
        }
    };
    let opsi = Opsi::new(vault);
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
                cx.new(|cx| Workspace::new(opsi, choice, window, cx))
            });
            match opened {
                Ok((window, view)) => {
                    let composer = view.read(cx).composer();
                    let _ = window.update(cx, |_, window, cx| {
                        composer.update(cx, |state, cx| state.focus(window, cx))
                    });
                }
                Err(error) => {
                    eprintln!("could not open the window: {error:#}");
                    cx.quit();
                }
            }
        });
    ExitCode::SUCCESS
}
