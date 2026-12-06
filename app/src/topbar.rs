//! The one top bar shared by Home, the thread, and Settings: borderless navigation tabs
//! on the left, the current thread heading in the middle, and at most one filled action
//! with quiet secondary actions on the right.

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::controls;
use crate::model::{self, StandOut};
use crate::theme::Palette;
use crate::thread::{self, OnClick};

/// The top bar's height.
const HEIGHT: f32 = 46.;

/// Which place is shown now, for marking the current tab on the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Current {
    Home,
    Subjects,
    Settings,
    Thread,
}

/// Persistent focus handles for the bar's controls, kept on `Workspace` so focus returns
/// to the same control when Settings or an overlay closes.
pub struct BarFocus {
    pub home: FocusHandle,
    pub subjects: FocusHandle,
    pub settings: FocusHandle,
    pub lab: FocusHandle,
    pub reading: FocusHandle,
    pub exam: FocusHandle,
    pub today: FocusHandle,
    pub ask_dean: FocusHandle,
    pub back: FocusHandle,
}

impl BarFocus {
    pub fn new(cx: &mut App) -> Self {
        Self {
            home: controls::tab_handle(cx),
            subjects: controls::tab_handle(cx),
            settings: controls::tab_handle(cx),
            lab: controls::tab_handle(cx),
            reading: controls::tab_handle(cx),
            exam: controls::tab_handle(cx),
            today: controls::tab_handle(cx),
            ask_dean: controls::tab_handle(cx),
            back: controls::tab_handle(cx),
        }
    }
}

/// Persistent focus handles for Settings' top bar, which carries only navigation and
/// return controls.
pub struct SettingsBarFocus {
    pub home: FocusHandle,
    pub subjects: FocusHandle,
    pub settings: FocusHandle,
    pub exam: FocusHandle,
    pub back: FocusHandle,
}

impl SettingsBarFocus {
    pub fn new(cx: &mut App) -> Self {
        Self {
            home: controls::tab_handle(cx),
            subjects: controls::tab_handle(cx),
            settings: controls::tab_handle(cx),
            exam: controls::tab_handle(cx),
            back: controls::tab_handle(cx),
        }
    }
}

/// Focus handles for a top bar, either on a page (Home/Thread) or on Settings.
#[derive(Clone, Copy)]
pub enum BarHandles<'a> {
    Page(&'a BarFocus),
    Settings(&'a SettingsBarFocus),
}

impl<'a> BarHandles<'a> {
    fn home(self) -> &'a FocusHandle {
        match self {
            BarHandles::Page(f) => &f.home,
            BarHandles::Settings(f) => &f.home,
        }
    }

    fn subjects(self) -> &'a FocusHandle {
        match self {
            BarHandles::Page(f) => &f.subjects,
            BarHandles::Settings(f) => &f.subjects,
        }
    }

    fn settings(self) -> &'a FocusHandle {
        match self {
            BarHandles::Page(f) => &f.settings,
            BarHandles::Settings(f) => &f.settings,
        }
    }

    fn exam(self) -> &'a FocusHandle {
        match self {
            BarHandles::Page(f) => &f.exam,
            BarHandles::Settings(f) => &f.exam,
        }
    }

    fn back(self) -> &'a FocusHandle {
        match self {
            BarHandles::Page(f) => &f.back,
            BarHandles::Settings(f) => &f.back,
        }
    }

    fn page(self) -> Option<&'a BarFocus> {
        match self {
            BarHandles::Page(f) => Some(f),
            BarHandles::Settings(_) => None,
        }
    }
}

/// The thread's heading in the middle of the bar.
pub struct Heading {
    pub place: String,
    pub detail: Option<String>,
}

/// A lesson's reading link when the lesson has no lab.
pub struct ReadingLink {
    pub text: String,
    pub url: String,
}

/// The lab drawer toggle button.
pub struct LabAction {
    pub open: bool,
    pub on_click: OnClick,
}

/// A right-side action button.
pub struct Action {
    pub label: String,
    pub on_click: OnClick,
}

/// A right-side toggle button that reflects whether its sheet is open.
pub struct ToggleAction {
    pub label: String,
    pub active: bool,
    pub on_click: OnClick,
}

pub struct TopBar<'a> {
    pub current: Current,
    pub narrow: bool,
    pub focus: BarHandles<'a>,
    pub on_home: OnClick,
    pub on_subjects: Option<OnClick>,
    pub on_settings: OnClick,
    pub heading: Option<Heading>,
    pub exam: Option<Action>,
    pub lab: Option<LabAction>,
    pub reading: Option<ReadingLink>,
    pub today: Option<ToggleAction>,
    pub ask_dean: Option<OnClick>,
    pub back: Option<Action>,
}

pub fn draw(bar: TopBar, p: Palette) -> Div {
    let TopBar {
        current,
        narrow,
        focus,
        on_home,
        on_subjects,
        on_settings,
        heading,
        exam,
        lab,
        reading,
        today,
        ask_dean,
        back,
    } = bar;

    let stand_out = model::bar_stand_out(exam.is_some(), lab.as_ref().is_some_and(|l| !l.open));
    let has_heading = heading.is_some();
    let pad = if narrow { px(10.) } else { px(12.) };

    let tabs = h_flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .child(nav_tab(
            "nav-home",
            "Home",
            model::KEY_HOME,
            current == Current::Home,
            focus.home(),
            Some(on_home),
            p,
        ))
        .child(nav_tab(
            "nav-subjects",
            "Subjects",
            model::KEY_SUBJECTS,
            current == Current::Subjects,
            focus.subjects(),
            on_subjects,
            p,
        ))
        .child(nav_tab(
            "nav-settings",
            "Settings",
            model::KEY_SETTINGS,
            current == Current::Settings,
            focus.settings(),
            Some(on_settings),
            p,
        ));

    let middle = match heading {
        Some(Heading { place, detail }) => h_flex()
            .flex_1()
            .min_w_0()
            .items_baseline()
            .gap(px(6.))
            .child(
                div()
                    .min_w_0()
                    .font_weight(FontWeight::MEDIUM)
                    .truncate()
                    .child(place),
            )
            .when_some(detail, |el, detail| {
                el.child(
                    div()
                        .flex_none()
                        .text_size(px(12.5))
                        .text_color(p.muted)
                        .child(detail),
                )
            }),
        None => div().flex_1().min_w_0(),
    };

    let right = h_flex()
        .flex_none()
        .items_center()
        .gap(px(if narrow { 6. } else { 8. }))
        .when_some(reading.filter(|_| lab.is_none()), |el, source| {
            let url = source.url;
            let tip = url.clone();
            let link = controls::external_link("reading", &source.text, false, p);
            let link = match focus.page() {
                Some(page) => controls::with_focus(link, &page.reading, false),
                None => link,
            };
            el.child(
                link.max_w(px(if narrow { 140. } else { 240. }))
                    .tooltip(move |window, cx| thread::web_tooltip(&tip, window, cx))
                    .on_click(move |_, _, cx| thread::open_web(&url, cx)),
            )
        })
        .when_some(lab, |el, lab| {
            let button = if stand_out == Some(StandOut::Lab) {
                controls::primary_button("lab", "Lab and reading", false, p)
            } else {
                controls::quiet_button_state("lab", "Lab and reading", lab.open, false, p)
            };
            let button = button.px(pad).aria_expanded(lab.open);
            let button = match focus.page() {
                Some(page) => controls::with_focus(button, &page.lab, false),
                None => button,
            };
            el.child(
                controls::with_shortcut(button, "Lab and reading", model::KEY_LAB)
                    .on_click(lab.on_click),
            )
        })
        .when_some(exam, |el, exam| {
            let button = controls::with_focus(
                controls::primary_button("back-to-exam", &exam.label, false, p).px(pad),
                focus.exam(),
                false,
            );
            el.child(button.on_click(exam.on_click))
        })
        .when_some(today, |el, today| {
            let button =
                controls::quiet_button_state("today", &today.label, today.active, false, p)
                    .px(pad)
                    .aria_expanded(today.active);
            let button = match focus.page() {
                Some(page) => controls::with_focus(button, &page.today, false),
                None => button,
            };
            el.child(button.on_click(today.on_click))
        })
        .when_some(ask_dean, |el, on_ask| {
            let button = controls::quiet_button("ask-dean", "Ask the dean", p).px(pad);
            let button = match focus.page() {
                Some(page) => controls::with_focus(button, &page.ask_dean, false),
                None => button,
            };
            el.child(button.on_click(on_ask))
        })
        .when_some(back, |el, back| {
            let button = controls::with_focus(
                controls::quiet_button("back-to-thread", &back.label, p).px(pad),
                focus.back(),
                false,
            );
            el.child(button.on_click(back.on_click))
        });

    h_flex()
        .h(px(HEIGHT))
        .flex_none()
        .px(px(if narrow { 12. } else { 16. }))
        .gap(px(if narrow { 6. } else { 10. }))
        .items_center()
        .border_b_1()
        .border_color(p.rule)
        .bg(p.paper)
        .text_size(px(13.5))
        .child(tabs)
        .when(has_heading, |el| {
            el.child(div().flex_none().w(px(1.)).h(px(16.)).bg(p.rule))
        })
        .child(middle)
        .child(right)
}

fn nav_tab(
    id: &'static str,
    label: &'static str,
    shortcut: &'static str,
    active: bool,
    focus: &FocusHandle,
    on_click: Option<OnClick>,
    p: Palette,
) -> Stateful<Div> {
    let disabled = on_click.is_none();
    let el = div()
        .id(id)
        .role(Role::Tab)
        .aria_selected(active)
        .flex_none()
        .px(px(9.))
        .py(px(6.))
        .rounded(px(6.))
        .text_size(px(13.))
        .line_height(px(15.))
        .map(|el| {
            if disabled {
                el.cursor_default()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .opacity(0.45)
            } else if active {
                el.cursor_pointer()
                    .bg(p.selected)
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(p.ink)
            } else {
                el.cursor_pointer()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.muted)
                    .hover(|el| el.bg(p.hover).text_color(p.ink2))
                    .active(|el| el.bg(p.selected).text_color(p.ink2))
            }
        })
        .child(label);
    let el = controls::with_focus(controls::focusable(el, disabled, p.accent), focus, disabled);
    let el = if disabled {
        el
    } else {
        controls::with_shortcut(el, label, shortcut)
    };
    el.when_some(on_click, |el, on_click| el.on_click(on_click))
}
