//! Desktop notifications, through `notify-send` where the system has it.

use std::path::Path;

use anyhow::Result;

use crate::terminal;

/// The program that shows a desktop notification.
const NOTIFY_SEND: &str = "notify-send";

/// Shows a notification with `summary` and no body, as from opsimath. Nothing happens
/// where the system has no `notify-send`.
pub fn send(summary: &str) -> Result<()> {
    match terminal::on_path(NOTIFY_SEND) {
        Some(program) => send_with(&program, summary),
        None => Ok(()),
    }
}

fn send_with(program: &Path, summary: &str) -> Result<()> {
    terminal::start(
        program,
        &[
            "--app-name=opsimath".to_string(),
            "--".to_string(),
            summary.to_string(),
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::send_with;
    use crate::opsi::tests::turn;
    use crate::terminal::tests::{recorded, recorder};

    #[test]
    fn a_notification_names_the_app_and_says_only_its_summary() {
        let _turn = turn();
        let root = std::env::temp_dir().join(format!("opsimath-alert-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("notify-send");
        recorder(&program, &root.join("args"));
        send_with(&program, "--urgency=critical").unwrap();
        assert_eq!(
            recorded(&root.join("args")),
            "--app-name=opsimath\n--\n--urgency=critical\n",
            "the summary is never read as an option"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
