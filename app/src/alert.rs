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
        &["--app-name=opsimath".to_string(), summary.to_string()],
    )
}

#[cfg(test)]
mod tests {
    use super::send_with;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_notification_names_the_app_and_says_only_its_summary() {
        let root = std::env::temp_dir().join(format!("opsimath-alert-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let program = root.join("notify-send");
        std::fs::write(
            &program,
            format!(
                "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}/args'\n",
                root.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        send_with(&program, "The tutor is waiting for your answer").unwrap();
        let args = root.join("args");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !args.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            std::fs::read_to_string(&args).unwrap(),
            "--app-name=opsimath\nThe tutor is waiting for your answer\n"
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
