//! Keyboard shortcuts, what Escape closes, and which top-bar action stands out.

use crate::views::Role;

pub const KEY_HOME: &str = "Ctrl+1";
pub const KEY_SUBJECTS: &str = "Ctrl+2";
pub const KEY_LAB: &str = "Ctrl+3";
pub const KEY_SETTINGS: &str = "Ctrl+,";
#[allow(dead_code)]
pub const KEY_THEME: &str = "Ctrl+Shift+T";
#[allow(dead_code)]
pub const KEY_CLOSE: &str = "Esc";

/// One shortcut in the app's list, shown in Settings and tooltips.
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub keys: &'static str,
    pub action: &'static str,
}

/// Every global keyboard shortcut the app binds, in display order.
#[allow(dead_code)]
pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        keys: KEY_HOME,
        action: "Home",
    },
    Shortcut {
        keys: KEY_SUBJECTS,
        action: "Subjects",
    },
    Shortcut {
        keys: KEY_LAB,
        action: "Lab and reading",
    },
    Shortcut {
        keys: KEY_SETTINGS,
        action: "Settings",
    },
    Shortcut {
        keys: KEY_THEME,
        action: "Switch theme",
    },
    Shortcut {
        keys: KEY_CLOSE,
        action: "Close what is on top, or go back from Settings",
    },
];

/// What stands on top of the page when Escape is pressed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Layers {
    pub viewer: bool,
    pub reading: bool,
    /// The lab drawer covers the thread as a sheet, not beside it.
    pub lab_sheet: bool,
    /// The day column covers the thread as a sheet, not beside it.
    pub day_sheet: bool,
    pub subjects: bool,
    pub settings: bool,
}

/// The one topmost layer Escape closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    Viewer,
    LabSheet,
    DaySheet,
    Subjects,
    Reading,
    Settings,
}

/// Which topmost layer Escape closes, or nothing when nothing is on top.
pub fn on_escape(layers: Layers) -> Option<Close> {
    if layers.viewer {
        Some(Close::Viewer)
    } else if layers.lab_sheet {
        Some(Close::LabSheet)
    } else if layers.day_sheet {
        Some(Close::DaySheet)
    } else if layers.subjects {
        Some(Close::Subjects)
    } else if layers.reading {
        Some(Close::Reading)
    } else if layers.settings {
        Some(Close::Settings)
    } else {
        None
    }
}

/// Which page holds the window when a global shortcut is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    Home,
    Thread,
    Settings,
    ExamRoom,
}

/// What the window shows when a global shortcut is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutContext {
    pub place: Where,
    pub subjects: bool,
    pub has_lab: bool,
    pub lab_open: bool,
}

/// A global shortcut the learner pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Home,
    Subjects,
    Lab,
    Settings,
    SwitchTheme,
}

/// What the window does for a global shortcut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    GoHome,
    OpenSubjects,
    CloseSubjects,
    OpenLab,
    CloseLab,
    OpenSettings,
    CloseSettings,
    SwitchTheme,
}

/// What a global shortcut does in `ctx`: nothing inside the exam room, and Ctrl+3 only
/// when a lesson with a lab is in view.
pub fn on_shortcut(action: KeyAction, ctx: ShortcutContext) -> Option<Effect> {
    if ctx.place == Where::ExamRoom {
        return None;
    }
    match action {
        KeyAction::Home => (ctx.place != Where::Home || ctx.subjects).then_some(Effect::GoHome),
        KeyAction::Subjects => Some(if ctx.subjects {
            Effect::CloseSubjects
        } else {
            Effect::OpenSubjects
        }),
        KeyAction::Lab => (ctx.place == Where::Thread && !ctx.subjects && ctx.has_lab).then_some(
            if ctx.lab_open {
                Effect::CloseLab
            } else {
                Effect::OpenLab
            },
        ),
        KeyAction::Settings => Some(if ctx.place == Where::Settings && !ctx.subjects {
            Effect::CloseSettings
        } else {
            Effect::OpenSettings
        }),
        KeyAction::SwitchTheme => Some(Effect::SwitchTheme),
    }
}

/// Which right-side action in the top bar stands out with a filled button, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandOut {
    Exam,
    Lab,
}

/// At most one right-side action in the top bar stands out: the exam button first, then
/// Lab and reading.
pub fn bar_stand_out(exam_in_bar: bool, has_lab: bool) -> Option<StandOut> {
    if exam_in_bar {
        Some(StandOut::Exam)
    } else if has_lab {
        Some(StandOut::Lab)
    } else {
        None
    }
}

/// Whether the thread's top bar shows its button into an open exam: hidden while the
/// thread shows the hand-off card for that exam.
pub fn bar_shows_exam(exam_open: bool, handoff_to_exam: bool) -> bool {
    exam_open && !handoff_to_exam
}

/// What the top bar's right-side return button says on Home or Settings, and whether it
/// enters the exam room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackAction {
    pub label: String,
    pub enters_exam: bool,
}

/// The return button on Home or Settings: the exam when one is open, else the open
/// conversation, and nothing when no session is open.
pub fn back_action(
    open_role: Option<Role>,
    exam_open: bool,
    stepped_out: bool,
) -> Option<BackAction> {
    if exam_open {
        Some(BackAction {
            label: if stepped_out {
                "Back to the exam".to_string()
            } else {
                "Go to the exam".to_string()
            },
            enters_exam: true,
        })
    } else {
        open_role.map(|role| BackAction {
            label: format!("Back to the {}", role.name()),
            enters_exam: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_closes_the_topmost_layer_in_order() {
        let mut layers = Layers {
            viewer: true,
            lab_sheet: true,
            day_sheet: true,
            subjects: true,
            reading: true,
            settings: true,
        };
        assert_eq!(on_escape(layers), Some(Close::Viewer));
        layers.viewer = false;
        assert_eq!(on_escape(layers), Some(Close::LabSheet));
        layers.lab_sheet = false;
        assert_eq!(on_escape(layers), Some(Close::DaySheet));
        layers.day_sheet = false;
        assert_eq!(on_escape(layers), Some(Close::Subjects));
        layers.subjects = false;
        assert_eq!(on_escape(layers), Some(Close::Reading));
        layers.reading = false;
        assert_eq!(on_escape(layers), Some(Close::Settings));
        layers.settings = false;
        assert_eq!(on_escape(layers), None);
    }

    #[test]
    fn no_global_shortcut_acts_inside_the_exam_room() {
        let ctx = ShortcutContext {
            place: Where::ExamRoom,
            subjects: false,
            has_lab: true,
            lab_open: false,
        };
        for action in [
            KeyAction::Home,
            KeyAction::Subjects,
            KeyAction::Lab,
            KeyAction::Settings,
            KeyAction::SwitchTheme,
        ] {
            assert_eq!(on_shortcut(action, ctx), None);
        }
    }

    #[test]
    fn global_shortcuts_open_and_toggle_places_outside_the_exam_room() {
        let home = ShortcutContext {
            place: Where::Home,
            subjects: false,
            has_lab: true,
            lab_open: false,
        };
        assert_eq!(on_shortcut(KeyAction::Home, home), None);
        assert_eq!(
            on_shortcut(KeyAction::Subjects, home),
            Some(Effect::OpenSubjects)
        );
        assert_eq!(
            on_shortcut(KeyAction::Lab, home),
            None,
            "no lesson is in view on Home"
        );
        assert_eq!(
            on_shortcut(KeyAction::Settings, home),
            Some(Effect::OpenSettings)
        );
        assert_eq!(
            on_shortcut(KeyAction::SwitchTheme, home),
            Some(Effect::SwitchTheme)
        );

        let home_subjects = ShortcutContext {
            subjects: true,
            ..home
        };
        assert_eq!(
            on_shortcut(KeyAction::Home, home_subjects),
            Some(Effect::GoHome)
        );
        assert_eq!(
            on_shortcut(KeyAction::Subjects, home_subjects),
            Some(Effect::CloseSubjects)
        );

        let thread_lab = ShortcutContext {
            place: Where::Thread,
            subjects: false,
            has_lab: true,
            lab_open: false,
        };
        assert_eq!(
            on_shortcut(KeyAction::Home, thread_lab),
            Some(Effect::GoHome)
        );
        assert_eq!(
            on_shortcut(KeyAction::Lab, thread_lab),
            Some(Effect::OpenLab)
        );
        assert_eq!(
            on_shortcut(
                KeyAction::Lab,
                ShortcutContext {
                    lab_open: true,
                    ..thread_lab
                }
            ),
            Some(Effect::CloseLab)
        );
        assert_eq!(
            on_shortcut(
                KeyAction::Lab,
                ShortcutContext {
                    has_lab: false,
                    ..thread_lab
                }
            ),
            None
        );
        assert_eq!(
            on_shortcut(
                KeyAction::Lab,
                ShortcutContext {
                    subjects: true,
                    ..thread_lab
                }
            ),
            None,
            "Subjects covers the lesson"
        );

        let settings = ShortcutContext {
            place: Where::Settings,
            subjects: false,
            has_lab: true,
            lab_open: false,
        };
        assert_eq!(
            on_shortcut(KeyAction::Settings, settings),
            Some(Effect::CloseSettings)
        );
        assert_eq!(on_shortcut(KeyAction::Home, settings), Some(Effect::GoHome));
        assert_eq!(
            on_shortcut(KeyAction::Subjects, settings),
            Some(Effect::OpenSubjects)
        );
        assert_eq!(on_shortcut(KeyAction::Lab, settings), None);
        assert_eq!(
            on_shortcut(
                KeyAction::Settings,
                ShortcutContext {
                    subjects: true,
                    ..settings
                }
            ),
            Some(Effect::OpenSettings),
            "closes Subjects to show Settings"
        );
    }

    #[test]
    fn shortcuts_list_names_every_bound_key() {
        let keys: Vec<&str> = SHORTCUTS.iter().map(|s| s.keys).collect();
        assert_eq!(
            keys,
            [
                KEY_HOME,
                KEY_SUBJECTS,
                KEY_LAB,
                KEY_SETTINGS,
                KEY_THEME,
                KEY_CLOSE
            ]
        );
        assert!(SHORTCUTS.iter().all(|s| !s.action.is_empty()));
    }

    #[test]
    fn top_bar_prominence_and_exam_visibility() {
        assert_eq!(bar_stand_out(true, true), Some(StandOut::Exam));
        assert_eq!(bar_stand_out(true, false), Some(StandOut::Exam));
        assert_eq!(bar_stand_out(false, true), Some(StandOut::Lab));
        assert_eq!(bar_stand_out(false, false), None);

        assert!(bar_shows_exam(true, false));
        assert!(!bar_shows_exam(true, true));
        assert!(!bar_shows_exam(false, false));

        assert_eq!(back_action(None, false, false), None);
        assert_eq!(
            back_action(Some(Role::Tutor), false, false),
            Some(BackAction {
                label: "Back to the tutor".into(),
                enters_exam: false,
            })
        );
        assert_eq!(
            back_action(Some(Role::Dean), true, false),
            Some(BackAction {
                label: "Go to the exam".into(),
                enters_exam: true,
            })
        );
        assert_eq!(
            back_action(Some(Role::Dean), true, true),
            Some(BackAction {
                label: "Back to the exam".into(),
                enters_exam: true,
            })
        );
    }
}
