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
        scope: "When a sheet, picture, confirmation or Settings is open",
    },
    Shortcut {
        keys: KEY_SCROLL,
        action: "Scroll the current page or sheet",
        scope: "Scrollable pages and sheets",
    },
    Shortcut {
        keys: KEY_PASTE,
        action: "Paste files into the focused message box",
        scope: "Home, thread and exam room",
    },
];

/// What stands on top of the page. One description decides Escape, global shortcuts,
/// which layer keeps Tab focus, and whether page boxes and scrolling are blocked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Layers {
    pub in_room: bool,
    pub viewer: bool,
    pub leave_prompt: bool,
    /// Hold choices or the hold date calendar open inside Subjects.
    pub holding: bool,
    /// The reading sheet is open on Home (in flow or covering).
    pub reading: bool,
    /// The reading sheet covers Home as an overlay (narrow width).
    pub reading_covers: bool,
    /// The lab drawer covers the thread as a sheet, not beside it.
    pub lab_sheet: bool,
    /// The day column covers the thread as a sheet, not beside it.
    pub day_sheet: bool,
    pub subjects: bool,
    pub settings: bool,
}

/// Each covering focus-trapped layer, in exact paint order from top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusLayer {
    Viewer,
    LeavePrompt,
    Subjects,
    Settings,
    LabSheet,
    DaySheet,
    ReadingSheet,
}

impl FocusLayer {
    pub const ALL: [FocusLayer; 7] = [
        FocusLayer::Viewer,
        FocusLayer::LeavePrompt,
        FocusLayer::Subjects,
        FocusLayer::Settings,
        FocusLayer::LabSheet,
        FocusLayer::DaySheet,
        FocusLayer::ReadingSheet,
    ];
}

/// Raw workspace state used to derive the active `Layers` in one place.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LayerInput {
    pub home: Option<bool>,
    pub in_room: bool,
    pub viewer: bool,
    pub leave_prompt: bool,
    pub hold_open: bool,
    pub subjects: bool,
    pub settings: bool,
    /// Home's reading sheet is open (in flow or covering).
    pub reading_open: bool,
    /// Home's reading sheet stands beside the plan rather than covering it.
    pub reading_beside: bool,
    /// The lab drawer would cover the thread as a sheet, not stand beside it.
    pub lab_sheet: bool,
    /// The day column would cover the thread as a sheet, not stand beside it.
    pub day_sheet: bool,
}

impl Layers {
    /// Derives the active layers from the workspace's open state in one place.
    pub fn from_input(input: LayerInput) -> Self {
        if input.in_room && !input.settings {
            return Self {
                in_room: true,
                viewer: input.viewer,
                ..Self::default()
            };
        }
        let on_home = input.home == Some(true);
        let on_thread = input.home == Some(false) && !input.in_room;
        let subjects = !input.in_room && input.subjects;
        let reading = on_home && !input.settings && input.reading_open;
        Self {
            in_room: input.in_room,
            viewer: input.viewer,
            leave_prompt: input.leave_prompt,
            holding: subjects && input.hold_open,
            reading,
            reading_covers: reading && !subjects && !input.reading_beside,
            lab_sheet: on_thread && input.lab_sheet,
            day_sheet: on_thread && input.day_sheet,
            subjects,
            settings: input.settings,
        }
    }

    /// Whether `layer` is currently covering the page.
    pub fn covers(self, layer: FocusLayer) -> bool {
        if self.in_room && !self.settings {
            return layer == FocusLayer::Viewer && self.viewer;
        }
        match layer {
            FocusLayer::Viewer => self.viewer,
            FocusLayer::LeavePrompt => self.leave_prompt,
            FocusLayer::Subjects => self.subjects,
            FocusLayer::Settings => self.settings,
            FocusLayer::LabSheet => self.lab_sheet,
            FocusLayer::DaySheet => self.day_sheet,
            FocusLayer::ReadingSheet => self.reading_covers,
        }
    }

    /// The topmost covering layer that owns Tab focus, if any.
    pub fn top_focus_layer(self) -> Option<FocusLayer> {
        FocusLayer::ALL.into_iter().find(|&l| self.covers(l))
    }

    /// Whether any covering overlay sits above the page's message boxes.
    pub fn any_covering(self) -> bool {
        self.top_focus_layer().is_some()
    }

    /// Whether a modal sits on top that blocks PageUp/PageDown on everything beneath it.
    pub fn blocks_page_scroll(self) -> bool {
        self.viewer || self.leave_prompt
    }

    /// Whether Home's page scroll is blocked by a modal or a covering reading sheet.
    pub fn blocks_home_scroll(self) -> bool {
        self.blocks_page_scroll() || self.reading_covers
    }

    /// Whether Subjects may be opened from the current state.
    pub fn can_open_subjects(self) -> bool {
        !self.in_room
    }

    /// Whether the thread is uncovered on screen (no covering sheet, overlay, or exam room).
    pub fn in_thread(self, home: Option<bool>) -> bool {
        home == Some(false) && !self.in_room && !self.any_covering()
    }

    /// Which page sits under the current layers (`home` is None before the first read).
    pub fn place(self, home: Option<bool>) -> Where {
        if home.is_none() {
            Where::Loading
        } else if self.settings {
            Where::Settings
        } else if self.in_room {
            Where::ExamRoom
        } else if home == Some(true) {
            Where::Home
        } else {
            Where::Thread
        }
    }
}

/// The one topmost layer Escape closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Close {
    Viewer,
    LeavePrompt,
    Hold,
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
    } else if layers.in_room && !layers.settings {
        None
    } else if layers.leave_prompt {
        Some(Close::LeavePrompt)
    } else if layers.holding && layers.subjects {
        Some(Close::Hold)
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
    pub layers: Layers,
    pub has_lab: bool,
    pub lab_open: bool,
}

impl ShortcutContext {
    pub fn from_layers(home: Option<bool>, layers: Layers, has_lab: bool, lab_open: bool) -> Self {
        Self {
            place: layers.place(home),
            layers,
            has_lab,
            lab_open,
        }
    }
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
    CloseReading,
    OpenSubjects,
    CloseSubjects,
    OpenLab,
    CloseLab,
    OpenSettings,
    CloseSettings,
    SwitchTheme,
}

/// What a global shortcut does in `ctx`: nothing before the first read, inside the exam
/// room, or while a picture viewer or leave confirmation is open; Ctrl+3 only when a
/// lesson with a lab is in view.
pub fn on_shortcut(action: KeyAction, ctx: ShortcutContext) -> Option<Effect> {
    if matches!(ctx.place, Where::Loading | Where::ExamRoom)
        || ctx.layers.viewer
        || ctx.layers.leave_prompt
    {
        return None;
    }
    match action {
        KeyAction::Home => {
            if ctx.place == Where::Home && !ctx.layers.subjects && ctx.layers.reading {
                Some(Effect::CloseReading)
            } else if ctx.place != Where::Home || ctx.layers.subjects {
                Some(Effect::GoHome)
            } else {
                None
            }
        }
        KeyAction::Subjects => {
            if !ctx.layers.can_open_subjects() {
                return None;
            }
            Some(if ctx.layers.subjects {
                Effect::CloseSubjects
            } else {
                Effect::OpenSubjects
            })
        }
        KeyAction::Lab => (ctx.place == Where::Thread && !ctx.layers.subjects && ctx.has_lab)
            .then_some(if ctx.lab_open {
                Effect::CloseLab
            } else {
                Effect::OpenLab
            }),
        KeyAction::Settings => Some(if ctx.place == Where::Settings && !ctx.layers.subjects {
            Effect::CloseSettings
        } else {
            Effect::OpenSettings
        }),
        KeyAction::SwitchTheme => Some(Effect::SwitchTheme),
    }
}

/// Whether PageUp/PageDown belongs to the focused text box (moving its caret inside a
/// scrollable draft) rather than scrolling the enclosing page.
pub fn box_takes_page_key(content_height: f32, viewport_height: f32) -> bool {
    viewport_height > 0. && content_height > viewport_height + 1.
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

/// Whether the thread's exam card is currently on screen: uses the measured viewport
/// intersection when present, falling back to `!scrolled_up` before the first frame after
/// a page switch or landing.
pub fn exam_card_in_view(
    has_exam_row: bool,
    cached_visible: Option<bool>,
    scrolled_up: bool,
) -> bool {
    has_exam_row && cached_visible.unwrap_or(!scrolled_up)
}

/// What the top bar's right-side return button says on Home or Settings, and whether it
/// enters the exam room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackAction {
    pub label: String,
    pub enters_exam: bool,
}

/// The one label for the button into an open exam, everywhere it shows.
pub fn exam_label(stepped_out: bool) -> &'static str {
    if stepped_out {
        "Back to the exam"
    } else {
        "Go to the exam"
    }
}

use super::room::RoomKind;

/// The return button on Home or Settings: the open examiner sitting when one is open, else
/// the open conversation, and nothing when no session is open.
pub fn back_action(
    open_role: Option<Role>,
    exam_kind: Option<RoomKind>,
    stepped_out: bool,
) -> Option<BackAction> {
    if let Some(kind) = exam_kind {
        Some(BackAction {
            label: kind.enter_label(stepped_out).to_string(),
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

/// The return button on Settings: an open examiner sitting, an open conversation, or a quiet
/// "Back" when Settings was opened from a thread with no open session.
pub fn settings_back(
    from_thread: bool,
    open_role: Option<Role>,
    exam_kind: Option<RoomKind>,
    stepped_out: bool,
) -> Option<SettingsBack> {
    match back_action(open_role, exam_kind, stepped_out) {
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
            holding: true,
            subjects: true,
            settings: true,
            lab_sheet: true,
            day_sheet: true,
            reading: true,
            reading_covers: true,
        };
        assert_eq!(on_escape(layers), Some(Close::Viewer));
        assert_eq!(layers.top_focus_layer(), Some(FocusLayer::Viewer));
        assert!(layers.blocks_page_scroll());

        layers.viewer = false;
        assert_eq!(on_escape(layers), Some(Close::LeavePrompt));
        assert_eq!(layers.top_focus_layer(), Some(FocusLayer::LeavePrompt));
        assert!(layers.blocks_page_scroll());

        layers.leave_prompt = false;
        assert_eq!(on_escape(layers), Some(Close::Hold));
        assert_eq!(layers.top_focus_layer(), Some(FocusLayer::Subjects));
        assert!(!layers.blocks_page_scroll());

        layers.holding = false;
        assert_eq!(on_escape(layers), Some(Close::Subjects));
        layers.subjects = false;
        assert_eq!(on_escape(layers), Some(Close::Settings));
        assert_eq!(layers.top_focus_layer(), Some(FocusLayer::Settings));

        layers.settings = false;
        assert_eq!(on_escape(layers), Some(Close::LabSheet));
        assert_eq!(layers.top_focus_layer(), Some(FocusLayer::LabSheet));

        layers.lab_sheet = false;
        assert_eq!(on_escape(layers), Some(Close::DaySheet));
        assert_eq!(layers.top_focus_layer(), Some(FocusLayer::DaySheet));

        layers.day_sheet = false;
        assert_eq!(on_escape(layers), Some(Close::Reading));
        assert_eq!(layers.top_focus_layer(), Some(FocusLayer::ReadingSheet));
        assert!(layers.any_covering());

        layers.reading_covers = false;
        assert_eq!(
            layers.top_focus_layer(),
            None,
            "in-flow reading sheet is not a covering focus trap"
        );
        assert!(!layers.any_covering());
        assert_eq!(
            on_escape(layers),
            Some(Close::Reading),
            "Escape still closes an in-flow reading sheet"
        );

        layers.reading = false;
        assert_eq!(on_escape(layers), None);
    }

    #[test]
    fn no_global_shortcut_acts_before_the_first_read() {
        let ctx = ShortcutContext::from_layers(None, Layers::default(), true, false);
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
    fn escape_in_the_exam_room_closes_only_the_picture_viewer_unless_settings_is_over_it() {
        let with_viewer = Layers {
            in_room: true,
            viewer: true,
            leave_prompt: true,
            holding: true,
            subjects: true,
            settings: false,
            lab_sheet: true,
            day_sheet: true,
            reading: true,
            reading_covers: true,
        };
        assert_eq!(on_escape(with_viewer), Some(Close::Viewer));
        assert_eq!(with_viewer.top_focus_layer(), Some(FocusLayer::Viewer));

        let without_viewer = Layers {
            viewer: false,
            ..with_viewer
        };
        assert_eq!(on_escape(without_viewer), None);
        assert_eq!(without_viewer.top_focus_layer(), None);

        let dirty_settings_over_exam = Layers {
            in_room: true,
            settings: true,
            leave_prompt: true,
            ..Layers::default()
        };
        assert_eq!(
            on_escape(dirty_settings_over_exam),
            Some(Close::LeavePrompt)
        );
        assert_eq!(
            on_escape(Layers {
                leave_prompt: false,
                ..dirty_settings_over_exam
            }),
            Some(Close::Settings)
        );
    }

    #[test]
    fn no_global_shortcut_acts_inside_the_exam_room_viewer_or_leave_prompt() {
        let locked = [
            ShortcutContext::from_layers(
                Some(false),
                Layers {
                    in_room: true,
                    ..Layers::default()
                },
                true,
                false,
            ),
            ShortcutContext::from_layers(
                Some(false),
                Layers {
                    viewer: true,
                    ..Layers::default()
                },
                true,
                false,
            ),
            ShortcutContext::from_layers(
                Some(false),
                Layers {
                    settings: true,
                    leave_prompt: true,
                    ..Layers::default()
                },
                true,
                false,
            ),
        ];
        for ctx in locked {
            for action in [
                KeyAction::Home,
                KeyAction::Subjects,
                KeyAction::Lab,
                KeyAction::Settings,
                KeyAction::SwitchTheme,
            ] {
                assert_eq!(on_shortcut(action, ctx), None, "{ctx:?} {action:?}");
            }
        }
    }

    #[test]
    fn global_shortcuts_open_and_toggle_places_outside_the_exam_room() {
        let home = ShortcutContext::from_layers(Some(true), Layers::default(), true, false);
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

        let home_reading = ShortcutContext::from_layers(
            Some(true),
            Layers {
                reading: true,
                ..Layers::default()
            },
            true,
            false,
        );
        assert_eq!(
            on_shortcut(KeyAction::Home, home_reading),
            Some(Effect::CloseReading),
            "Ctrl+1 on Home closes an open reading sheet"
        );

        let home_subjects = ShortcutContext::from_layers(
            Some(true),
            Layers {
                subjects: true,
                ..Layers::default()
            },
            true,
            false,
        );
        assert_eq!(
            on_shortcut(KeyAction::Home, home_subjects),
            Some(Effect::GoHome)
        );
        assert_eq!(
            on_shortcut(KeyAction::Subjects, home_subjects),
            Some(Effect::CloseSubjects)
        );

        let thread_lab = ShortcutContext::from_layers(Some(false), Layers::default(), true, false);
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
                ShortcutContext::from_layers(
                    Some(false),
                    Layers {
                        subjects: true,
                        ..Layers::default()
                    },
                    true,
                    false,
                )
            ),
            None,
            "Subjects covers the lesson"
        );

        let settings = ShortcutContext::from_layers(
            Some(false),
            Layers {
                settings: true,
                ..Layers::default()
            },
            true,
            false,
        );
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
                ShortcutContext::from_layers(
                    Some(false),
                    Layers {
                        settings: true,
                        subjects: true,
                        ..Layers::default()
                    },
                    true,
                    false,
                )
            ),
            Some(Effect::OpenSettings),
            "closes Subjects to show Settings"
        );

        let settings_over_exam = ShortcutContext::from_layers(
            Some(false),
            Layers {
                settings: true,
                in_room: true,
                ..Layers::default()
            },
            true,
            false,
        );
        assert_eq!(
            on_shortcut(KeyAction::Subjects, settings_over_exam),
            None,
            "Subjects is disabled while Settings sits over an active exam"
        );
        assert_eq!(
            on_shortcut(KeyAction::Home, settings_over_exam),
            Some(Effect::GoHome)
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

        assert!(!exam_card_in_view(false, Some(true), false));
        assert!(exam_card_in_view(true, Some(true), true));
        assert!(!exam_card_in_view(true, Some(false), false));
        assert!(exam_card_in_view(true, None, false));
        assert!(!exam_card_in_view(true, None, true));

        assert_eq!(back_action(None, None, false), None);
        assert_eq!(
            back_action(Some(Role::Tutor), None, false),
            Some(BackAction {
                label: "Back to the tutor".into(),
                enters_exam: false,
            })
        );
        assert_eq!(
            back_action(Some(Role::Dean), Some(RoomKind::Exam), false),
            Some(BackAction {
                label: "Go to the exam".into(),
                enters_exam: true,
            })
        );
        assert_eq!(
            back_action(Some(Role::Dean), Some(RoomKind::Walkthrough), true),
            Some(BackAction {
                label: "Back to the walkthrough".into(),
                enters_exam: true,
            })
        );
    }

    #[test]
    fn settings_from_a_sessionless_thread_offers_a_quiet_back() {
        assert_eq!(settings_back(false, None, None, false), None);
        assert_eq!(
            settings_back(true, None, None, false),
            Some(SettingsBack::Back)
        );
        assert_eq!(
            settings_back(true, Some(Role::Tutor), None, false),
            Some(SettingsBack::Conversation("Back to the tutor".into()))
        );
        assert_eq!(
            settings_back(true, Some(Role::Tutor), Some(RoomKind::Exam), false),
            Some(SettingsBack::Exam("Go to the exam".into()))
        );
        assert_eq!(
            settings_back(false, None, Some(RoomKind::ConfirmPart), true),
            Some(SettingsBack::Exam("Back to the check".into()))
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

    #[test]
    fn page_keys_belong_to_a_text_box_only_when_its_text_overflows_its_viewport() {
        assert!(!box_takes_page_key(0., 0.));
        assert!(!box_takes_page_key(24., 0.));
        assert!(!box_takes_page_key(48., 48.));
        assert!(!box_takes_page_key(48.5, 48.));
        assert!(box_takes_page_key(120., 48.));
        assert!(box_takes_page_key(320., 260.));
    }

    #[test]
    fn exam_label_and_dirty_settings_over_exam_layer_priority() {
        assert_eq!(exam_label(false), "Go to the exam");
        assert_eq!(exam_label(true), "Back to the exam");

        let dirty_over_exam = Layers {
            in_room: true,
            settings: true,
            leave_prompt: true,
            ..Layers::default()
        };
        assert_eq!(
            dirty_over_exam.top_focus_layer(),
            Some(FocusLayer::LeavePrompt)
        );
        assert!(dirty_over_exam.blocks_page_scroll());

        let clean_over_exam = Layers {
            in_room: true,
            settings: true,
            ..Layers::default()
        };
        assert_eq!(
            clean_over_exam.top_focus_layer(),
            Some(FocusLayer::Settings)
        );
        assert!(!clean_over_exam.blocks_page_scroll());
    }

    #[test]
    fn layers_from_input_decides_reading_subjects_scroll_and_in_thread_in_one_place() {
        let narrow_reading = Layers::from_input(LayerInput {
            home: Some(true),
            reading_open: true,
            reading_beside: false,
            ..LayerInput::default()
        });
        assert!(narrow_reading.reading);
        assert!(narrow_reading.reading_covers);
        assert!(narrow_reading.blocks_home_scroll());
        assert!(narrow_reading.can_open_subjects());
        assert!(!narrow_reading.in_thread(Some(true)));

        let wide_reading = Layers::from_input(LayerInput {
            home: Some(true),
            reading_open: true,
            reading_beside: true,
            ..LayerInput::default()
        });
        assert!(wide_reading.reading);
        assert!(!wide_reading.reading_covers);
        assert!(!wide_reading.blocks_home_scroll());

        let reading_under_subjects = Layers::from_input(LayerInput {
            home: Some(true),
            subjects: true,
            hold_open: true,
            reading_open: true,
            reading_beside: false,
            ..LayerInput::default()
        });
        assert!(reading_under_subjects.holding);
        assert!(!reading_under_subjects.reading_covers);

        let thread_clear = Layers::from_input(LayerInput {
            home: Some(false),
            ..LayerInput::default()
        });
        assert!(thread_clear.in_thread(Some(false)));
        assert!(!thread_clear.in_thread(None));

        for covering in [
            LayerInput {
                home: Some(false),
                viewer: true,
                ..LayerInput::default()
            },
            LayerInput {
                home: Some(false),
                lab_sheet: true,
                ..LayerInput::default()
            },
            LayerInput {
                home: Some(false),
                day_sheet: true,
                ..LayerInput::default()
            },
            LayerInput {
                home: Some(false),
                subjects: true,
                ..LayerInput::default()
            },
            LayerInput {
                home: Some(false),
                settings: true,
                ..LayerInput::default()
            },
            LayerInput {
                home: Some(false),
                in_room: true,
                ..LayerInput::default()
            },
        ] {
            let layers = Layers::from_input(covering);
            assert!(
                !layers.in_thread(Some(false)),
                "thread is covered for {covering:?}"
            );
        }

        let settings_over_exam = Layers::from_input(LayerInput {
            home: Some(false),
            in_room: true,
            settings: true,
            subjects: true,
            lab_sheet: true,
            day_sheet: true,
            ..LayerInput::default()
        });
        assert!(!settings_over_exam.can_open_subjects());
        assert!(!settings_over_exam.subjects);
        assert!(!settings_over_exam.lab_sheet);
        assert!(!settings_over_exam.day_sheet);
        assert!(settings_over_exam.settings);

        let room_masks_other_layers = Layers::from_input(LayerInput {
            home: Some(false),
            in_room: true,
            viewer: true,
            subjects: true,
            lab_sheet: true,
            day_sheet: true,
            ..LayerInput::default()
        });
        assert!(room_masks_other_layers.in_room);
        assert!(room_masks_other_layers.viewer);
        assert!(!room_masks_other_layers.subjects);
        assert!(!room_masks_other_layers.lab_sheet);
        assert!(!room_masks_other_layers.day_sheet);
        assert!(!room_masks_other_layers.can_open_subjects());
    }
}
