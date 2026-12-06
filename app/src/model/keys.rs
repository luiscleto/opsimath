//! Keyboard shortcuts, what Escape closes, and which top-bar action stands out.

use crate::views::Role;

pub const KEY_HOME: &str = "Ctrl+1";
pub const KEY_SUBJECTS: &str = "Ctrl+2";
pub const KEY_LAB: &str = "Ctrl+3";
pub const KEY_SETTINGS: &str = "Ctrl+,";
pub const KEY_THEME: &str = "Ctrl+Shift+T";
pub const KEY_CLOSE: &str = "Esc";
pub const KEY_SCROLL: &str = "PageUp / PageDown";
pub const KEY_PASTE: &str = "Ctrl+V";

/// One shortcut in the app's list, shown in Settings and tooltips.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub keys: &'static str,
    pub action: &'static str,
    pub scope: &'static str,
}

/// Every keyboard shortcut the app documents in Settings, in display order.
pub const SHORTCUTS: &[Shortcut] = &[
    Shortcut {
        keys: KEY_HOME,
        action: "Home",
        scope: "Outside the exam room",
    },
    Shortcut {
        keys: KEY_SUBJECTS,
        action: "Subjects",
        scope: "Outside the exam room",
    },
    Shortcut {
        keys: KEY_LAB,
        action: "Lab and reading",
        scope: "In a lesson with a lab",
    },
    Shortcut {
        keys: KEY_SETTINGS,
        action: "Settings",
        scope: "Outside the exam room",
    },
    Shortcut {
        keys: KEY_THEME,
        action: "Switch theme",
        scope: "First open and outside the exam room",
    },
    Shortcut {
        keys: KEY_CLOSE,
        action: "Close what is on top, or go back from Settings",
        scope: "When a sheet, viewer, or Settings is open",
    },
    Shortcut {
        keys: KEY_SCROLL,
        action: "Scroll the current page or sheet",
        scope: "First open, Settings, Subjects, and the lab",
    },
    Shortcut {
        keys: KEY_PASTE,
        action: "Paste files into the focused message box",
        scope: "Home, thread, and exam room",
    },
];

/// What stands on top of the page when Escape is pressed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Layers {
    pub in_room: bool,
    pub viewer: bool,
    pub leave_prompt: bool,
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
    LeavePrompt,
    LabSheet,
    DaySheet,
    Subjects,
    Reading,
    Settings,
}

/// Which topmost layer Escape closes, in exact paint order (top to bottom), or nothing
/// when nothing is on top.
pub fn on_escape(layers: Layers) -> Option<Close> {
    if layers.viewer {
        Some(Close::Viewer)
    } else if layers.in_room {
        None
    } else if layers.leave_prompt {
        Some(Close::LeavePrompt)
    } else if layers.subjects {
        Some(Close::Subjects)
    } else if layers.settings {
        Some(Close::Settings)
    } else if layers.lab_sheet {
        Some(Close::LabSheet)
    } else if layers.day_sheet {
        Some(Close::DaySheet)
    } else if layers.reading {
        Some(Close::Reading)
    } else {
        None
    }
}

/// Which page holds the window when a global shortcut is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Where {
    Loading,
    Home,
    Thread,
    Settings,
    ExamRoom,
}

/// What the window shows when a global shortcut is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutContext {
    pub place: Where,
    pub leave_prompt: bool,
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

/// What a global shortcut does in `ctx`: nothing before the first read, inside the exam
/// room, or while a leave confirmation is open; Ctrl+3 only when a lesson with a lab is
/// in view.
pub fn on_shortcut(action: KeyAction, ctx: ShortcutContext) -> Option<Effect> {
    if matches!(ctx.place, Where::Loading | Where::ExamRoom) || ctx.leave_prompt {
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
/// thread shows the hand-off card or the in-thread exam card for that exam.
pub fn bar_shows_exam(exam_open: bool, handoff_to_exam: bool, exam_card_in_view: bool) -> bool {
    exam_open && !handoff_to_exam && !exam_card_in_view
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

/// What the top bar's right-side return button does on Settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsBack {
    /// Enters an open exam (filled primary button).
    Exam(String),
    /// Returns to an open conversation on the thread (quiet button).
    Conversation(String),
    /// Returns to a thread with no open session (quiet "Back" button).
    Back,
}

/// The return button on Settings: an open exam, an open conversation, or a quiet "Back"
/// when Settings was opened from a thread with no open session.
pub fn settings_back(
    from_thread: bool,
    open_role: Option<Role>,
    exam_open: bool,
    stepped_out: bool,
) -> Option<SettingsBack> {
    match back_action(open_role, exam_open, stepped_out) {
        Some(action) if action.enters_exam => Some(SettingsBack::Exam(action.label)),
        Some(action) => Some(SettingsBack::Conversation(action.label)),
        None if from_thread => Some(SettingsBack::Back),
        None => None,
    }
}

/// The new vertical scroll offset (<= 0) needed to bring `target_top..target_bottom`
/// inside `viewport_top..viewport_bottom`, or `None` when it already fits.
pub fn scroll_into_view(
    offset_y: f32,
    viewport_top: f32,
    viewport_bottom: f32,
    target_top: f32,
    target_bottom: f32,
) -> Option<f32> {
    let next = if target_top < viewport_top {
        (offset_y + (viewport_top - target_top)).min(0.)
    } else if target_bottom > viewport_bottom {
        let shift = (target_bottom - viewport_bottom).min(target_top - viewport_top);
        offset_y - shift
    } else {
        return None;
    };
    ((next - offset_y).abs() >= 0.5).then_some(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_closes_the_topmost_layer_in_paint_order() {
        let mut layers = Layers {
            in_room: false,
            viewer: true,
            leave_prompt: true,
            subjects: true,
            settings: true,
            lab_sheet: true,
            day_sheet: true,
            reading: true,
        };
        assert_eq!(on_escape(layers), Some(Close::Viewer));
        layers.viewer = false;
        assert_eq!(on_escape(layers), Some(Close::LeavePrompt));
        layers.leave_prompt = false;
        assert_eq!(on_escape(layers), Some(Close::Subjects));
        layers.subjects = false;
        assert_eq!(on_escape(layers), Some(Close::Settings));
        layers.settings = false;
        assert_eq!(on_escape(layers), Some(Close::LabSheet));
        layers.lab_sheet = false;
        assert_eq!(on_escape(layers), Some(Close::DaySheet));
        layers.day_sheet = false;
        assert_eq!(on_escape(layers), Some(Close::Reading));
        layers.reading = false;
        assert_eq!(on_escape(layers), None);
    }

    #[test]
    fn no_global_shortcut_acts_before_the_first_read() {
        let ctx = ShortcutContext {
            place: Where::Loading,
            leave_prompt: false,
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
    fn escape_in_the_exam_room_closes_only_the_picture_viewer() {
        let with_viewer = Layers {
            in_room: true,
            viewer: true,
            leave_prompt: true,
            subjects: true,
            settings: true,
            lab_sheet: true,
            day_sheet: true,
            reading: true,
        };
        assert_eq!(on_escape(with_viewer), Some(Close::Viewer));
        let without_viewer = Layers {
            viewer: false,
            ..with_viewer
        };
        assert_eq!(on_escape(without_viewer), None);
    }

    #[test]
    fn no_global_shortcut_acts_inside_the_exam_room() {
        for (subjects, lab_open) in [(false, false), (true, true)] {
            let ctx = ShortcutContext {
                place: Where::ExamRoom,
                leave_prompt: false,
                subjects,
                has_lab: true,
                lab_open,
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
    }

    #[test]
    fn no_global_shortcut_acts_while_leave_prompt_is_open() {
        let ctx = ShortcutContext {
            place: Where::Settings,
            leave_prompt: true,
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
            leave_prompt: false,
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
            leave_prompt: false,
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
            leave_prompt: false,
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
                KEY_CLOSE,
                KEY_SCROLL,
                KEY_PASTE,
            ]
        );
        assert!(
            SHORTCUTS
                .iter()
                .all(|s| !s.action.is_empty() && !s.scope.is_empty())
        );
    }

    #[test]
    fn top_bar_prominence_and_exam_visibility() {
        assert_eq!(bar_stand_out(true, true), Some(StandOut::Exam));
        assert_eq!(bar_stand_out(true, false), Some(StandOut::Exam));
        assert_eq!(bar_stand_out(false, true), Some(StandOut::Lab));
        assert_eq!(bar_stand_out(false, false), None);

        assert!(bar_shows_exam(true, false, false));
        assert!(!bar_shows_exam(true, true, false));
        assert!(!bar_shows_exam(true, false, true));
        assert!(!bar_shows_exam(false, false, false));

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

    #[test]
    fn settings_from_a_sessionless_thread_offers_a_quiet_back() {
        assert_eq!(settings_back(false, None, false, false), None);
        assert_eq!(
            settings_back(true, None, false, false),
            Some(SettingsBack::Back)
        );
        assert_eq!(
            settings_back(true, Some(Role::Tutor), false, false),
            Some(SettingsBack::Conversation("Back to the tutor".into()))
        );
        assert_eq!(
            settings_back(true, Some(Role::Tutor), true, false),
            Some(SettingsBack::Exam("Go to the exam".into()))
        );
        assert_eq!(
            settings_back(false, None, true, true),
            Some(SettingsBack::Exam("Back to the exam".into()))
        );
    }

    #[test]
    fn scroll_into_view_moves_only_when_outside_the_viewport() {
        assert_eq!(scroll_into_view(0., 46., 500., 100., 140.), None);
        assert_eq!(scroll_into_view(0., 46., 500., 520., 560.), Some(-60.));
        assert_eq!(scroll_into_view(-200., 46., 500., 10., 40.), Some(-164.));
        assert_eq!(
            scroll_into_view(-20., 46., 500., 0., 30.),
            Some(0.),
            "never scrolls past the top"
        );
        assert_eq!(
            scroll_into_view(0., 46., 200., 30., 260.),
            None,
            "an oversized element at the top stays aligned with the top"
        );
    }
}
