//! Sessions blocked on a prompt in their own terminal, and the button that shows that
//! terminal.

use std::rc::Rc;

use gpui_kit::*;

use crate::model::{self, Terminal};
use crate::terminal;
use crate::theme::Palette;
use crate::thread;

use super::Workspace;

impl Workspace {
    /// Shows the terminal of a session waiting on a prompt there: its host brings the
    /// window forward, else a terminal opens on it through the system's, else the command
    /// to run shows.
    fn show_terminal(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.terminals.get(id) == Some(&Terminal::Asking) {
            return;
        }
        self.terminals.insert(id.to_string(), Terminal::Asking);
        self.focus_check = true;
        cx.notify();
        let opsi = self.opsi.clone();
        let id = id.to_string();
        cx.spawn(async move |this, cx| {
            let asked = id.clone();
            let outcome = cx
                .background_executor()
                .spawn(async move {
                    let focused = match opsi.focus(&asked) {
                        Ok(focused) => focused,
                        Err(error) => return Terminal::Failed(format!("{error:#}")),
                    };
                    match model::after_focus(&focused, terminal::can_open()) {
                        Terminal::Open(argv) => match terminal::open(&argv) {
                            Ok(()) => Terminal::Opened,
                            Err(_) => Terminal::Command(model::shell_line(&argv)),
                        },
                        other => other,
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A session that answered its prompt meanwhile needs nothing more.
                if this.terminals.contains_key(&id) {
                    this.terminals.insert(id, outcome);
                }
                this.focus_check = true;
                cx.notify();
            });
        })
        .detach();
    }

    /// The terminals' states and the button that shows one, for whatever draws a notice.
    pub(super) fn terminals_view(&self, cx: &mut Context<Self>) -> thread::Terminals {
        let entity = cx.entity();
        thread::Terminals {
            states: Rc::new(self.terminals.clone()),
            on_show: Rc::new(move |id, _, cx| {
                entity.update(cx, |this, cx| this.show_terminal(id, cx))
            }),
            dark: Palette::is_dark(cx),
        }
    }
}
