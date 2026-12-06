//! The lab drawer: following the lab of the lesson the box writes to, reading and
//! watching it, running and stopping its check, and the drawer with its edge.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use chrono::{DateTime, Local, NaiveDate};
use gpui_kit::*;
use notify::{RecursiveMode, Watcher as _};

use crate::controls;
use crate::model::{self, Recipient};
use crate::opsi::Stop;
use crate::settings;
use crate::theme::Palette;
use crate::thread;
use crate::views::{Lab, Loaded, Time};
use crate::{confine, lab, watch};

use super::layout::edge;
use super::{Workspace, page_frame, remember};

/// The lab of the lesson the box writes to.
pub(super) struct LabState {
    /// The lesson, as `topic/node`.
    pub(super) key: String,
    /// Tells this lesson's state apart from an earlier one of the same lesson, whose reads
    /// may still be on their way.
    generation: u64,
    lab: Loaded<Lab>,
    reading: bool,
    read_again: bool,
    /// When the check shown was run, so a newer one opens its output at the end.
    shown_check: Option<Time>,
    /// The drawer's contents from the last good read, and the day they were worked out
    /// on, since a check's time reads differently from the next day.
    prepared: Option<(Rc<lab::Prepared>, NaiveDate)>,
    scroll: ScrollHandle,
}

/// What a finished read of the lab asks for next.
#[derive(Debug, PartialEq)]
struct LabRead {
    /// A change came while it read: read again.
    again: bool,
    /// It shows a newer check than the one shown before.
    newer: bool,
}

impl LabState {
    fn new(key: String, generation: u64) -> LabState {
        LabState {
            key,
            generation,
            lab: Loaded::default(),
            reading: false,
            read_again: false,
            shown_check: None,
            prepared: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// Starts a read, unless one is on its way: that one then reads again when it is done.
    fn begin_read(&mut self) -> bool {
        if self.reading {
            self.read_again = true;
            return false;
        }
        self.reading = true;
        true
    }

    fn finish_read(&mut self, began: Instant, result: anyhow::Result<Lab>) -> LabRead {
        self.reading = false;
        self.lab.set_read(began, result);
        self.prepared = None;
        let at = self.last_check_at();
        let newer = at != self.shown_check;
        self.shown_check = at;
        LabRead {
            again: std::mem::take(&mut self.read_again),
            newer,
        }
    }

    fn last_check_at(&self) -> Option<Time> {
        self.lab
            .value
            .as_ref()
            .and_then(|lab| lab.last_check.as_ref())
            .map(|check| check.at)
    }

    /// Works the drawer's contents out again if the lab was read since, or the day turned.
    fn prepare(&mut self, now: DateTime<Local>) {
        let today = now.date_naive();
        if self.prepared.as_ref().is_some_and(|(_, on)| *on == today) {
            return;
        }
        self.prepared = self
            .lab
            .value
            .as_ref()
            .map(|lab| (Rc::new(lab::prepare(model::lab_card(lab, now))), today));
    }
}

/// A check on its way: its lesson, the lesson's title, and what stops it. A window or a
/// vault that goes away stops its check.
pub(super) struct Checking {
    key: String,
    title: String,
    pub(super) stop: Arc<Stop>,
}

impl Drop for Checking {
    fn drop(&mut self) {
        self.stop.ask();
    }
}

impl Workspace {
    /// Whether focus is on a managed handle owned by the lab drawer, including one about
    /// to mount when Run the check and Stop swap places.
    pub(super) fn lab_control_focused(&self, window: &Window) -> bool {
        self.lab_close_focus.is_focused(window)
            || self.lab_check_focus.is_focused(window)
            || self.lab_stop_focus.is_focused(window)
            || self.lab_output_focus.is_focused(window)
    }

    pub(super) fn lab_drawer_scroll(&self) -> Option<ScrollHandle> {
        self.lab_state.as_ref().map(|state| state.scroll.clone())
    }

    /// Follows the lab of the lesson the box writes to: watched and read when the lesson
    /// changes.
    pub(super) fn want_lab(&mut self, key: Option<String>, cx: &mut Context<Self>) {
        if self.lab_state.as_ref().map(|lab| &lab.key) == key.as_ref() {
            return;
        }
        self.lab_generations += 1;
        let generation = self.lab_generations;
        self.lab_state = key.map(|key| LabState::new(key, generation));
        self.watch_lab(cx);
    }

    /// Reads the lab with `opsi lab`. One read at a time; a change during a read asks for
    /// one more.
    pub(super) fn read_lab(&mut self, cx: &mut Context<Self>) {
        let Some(state) = &mut self.lab_state else {
            return;
        };
        if !state.begin_read() {
            return;
        }
        self.lab_reads += 1;
        let read = self.lab_reads;
        let (key, generation) = (state.key.clone(), state.generation);
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let lab = cx
                .background_executor()
                .spawn(async move { opsi.lab(&key) })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(state) = this
                    .lab_state
                    .as_mut()
                    .filter(|s| s.generation == generation)
                else {
                    return;
                };
                let done = state.finish_read(began, lab);
                if done.newer {
                    this.scroll_output = 3;
                }
                let at = state.last_check_at();
                let key = state.key.clone();
                if let Some((said_key, said, from)) = &mut this.check_said
                    && *said_key == key
                    && read > *from
                    && !said.read(at)
                {
                    this.check_said = None;
                }
                if done.again {
                    this.read_lab(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Watches the folders on the way to the lab's files and the check opsi keeps, each
    /// alone, so the lab's build folders stay unwatched, and no longer those of the lesson
    /// before. Then reads the lab, so nothing written before a watch began is missed.
    pub(super) fn watch_lab(&mut self, cx: &mut Context<Self>) {
        let (Some(watcher), Some(root)) = (self.watcher.clone(), self.watch_root.clone()) else {
            self.read_lab(cx);
            return;
        };
        let wanted = match &self.lab_state {
            Some(state) => watch::lab_folders(&root, &state.key),
            None => Vec::new(),
        };
        let watched = self.lab_watched.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .spawn(async move {
                    let Ok(mut watcher) = watcher.lock() else {
                        return;
                    };
                    let Ok(mut watched) = watched.lock() else {
                        return;
                    };
                    for folder in watched.iter().filter(|f| !wanted.contains(f)) {
                        let _ = watcher.unwatch(folder);
                    }
                    *watched = wanted
                        .into_iter()
                        .filter(|folder| folder.is_dir())
                        .filter(|folder| watcher.watch(folder, RecursiveMode::NonRecursive).is_ok())
                        .collect();
                })
                .await;
            let _ = this.update(cx, |this, cx| this.read_lab(cx));
        })
        .detach();
    }

    /// Runs the lab's check with `opsi check`, then reads the lab again for its result.
    /// One check runs at a time.
    fn run_check(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = &self.lab_state else {
            return;
        };
        if self.checking.is_some() {
            return;
        }
        let key = state.key.clone();
        let title = state
            .lab
            .value
            .as_ref()
            .map_or_else(|| key.clone(), |lab| lab.title.clone());
        let stop = Arc::new(Stop::default());
        self.checking = Some(Checking {
            key: key.clone(),
            title,
            stop: stop.clone(),
        });
        self.check_said = None;
        controls::focus_for_input(&self.lab_stop_focus, window, cx);
        cx.notify();
        let opsi = self.opsi.clone();
        cx.spawn_in(window, async move |this, cx| {
            let asked = key.clone();
            let result = cx
                .background_executor()
                .spawn(async move { opsi.check(&asked, stop) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.checking = None;
                let lines = match result {
                    Ok(notes) => notes,
                    Err(error) => vec![format!("{error:#}")],
                };
                if !lines.is_empty() {
                    let lines = lines.iter().map(|l| model::capitalise_keep_article(l));
                    let said = model::Said::new(lines.collect());
                    this.check_said = Some((key, said, this.lab_reads));
                }
                if this.drawer_open(&this.recipient())
                    && (this.lab_stop_focus.is_focused(window)
                        || this.lab_focus.is_focused(window)
                        || !this.page_focus.contains_focused(window, cx))
                {
                    controls::focus_for_input(&this.lab_check_focus, window, cx);
                }
                this.read_lab(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Opens the lab's folder with the system's opener, only where it really is a folder
    /// inside the vault: opsi names it from data anyone may have shaped.
    fn open_lab_folder(&mut self, folder: PathBuf, cx: &mut Context<Self>) {
        let (Some(vault), Some(key)) = (
            self.opsi.vault().map(Path::to_path_buf),
            self.lab_state.as_ref().map(|state| state.key.clone()),
        ) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { confine::lab_folder(&vault, &folder) })
                .await;
            let _ = this.update(cx, |this, cx| match found {
                Some(folder) => cx.open_with_system(&folder),
                None => {
                    let said = "The lab folder is not a folder inside your study folder, so it is \
                                not opened."
                        .to_string();
                    this.check_said = Some((key, model::Said::new(vec![said]), this.lab_reads));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Asks the check on its way to stop.
    fn stop_check(&mut self, cx: &mut Context<Self>) {
        if let Some(checking) = &self.checking {
            checking.stop.ask();
        }
        self.focus_check = true;
        cx.notify();
    }

    /// Sets the lab drawer's width while its edge is dragged.
    pub(super) fn drag_lab_edge(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = settings::lab_width(width);
        if width != self.lab_width {
            self.lab_width = width;
            cx.notify();
        }
    }

    /// Keeps the lab drawer's width for the next run; with `reset`, goes back to the
    /// usual width first.
    pub(super) fn keep_lab_width(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.lab_resizing = false;
        if reset {
            self.lab_width = settings::LAB_WIDTH;
        }
        remember(
            "lab-width",
            self.lab_width.to_string(),
            "the lab drawer's width",
            cx,
        );
        cx.notify();
    }

    /// The lab drawer's edge, `left` from the window's, which drags like the day column's.
    pub(super) fn lab_edge(&self, left: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        edge("lab-edge", left, self.lab_resizing, Palette::get(cx)).on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                if event.click_count >= 2 {
                    this.keep_lab_width(true, cx);
                } else {
                    this.lab_resizing = true;
                    cx.notify();
                }
            }),
        )
    }

    /// The lab of the lesson the box writes to, when the lesson has one.
    pub(super) fn current_lab(&self) -> Option<&Lab> {
        self.lab_state
            .as_ref()?
            .lab
            .value
            .as_ref()
            .filter(|lab| lab.has_lab())
    }

    /// The drawer is open on the lesson the box writes to.
    pub(super) fn drawer_open(&self, recipient: &Recipient) -> bool {
        self.current_lab().is_some()
            && self.drawer_run.is_some()
            && self.drawer_run == recipient.run()
    }

    /// The drawer, `width` wide, beside the thread or as a `sheet` over it.
    pub(super) fn lab_drawer(
        &mut self,
        width: f32,
        sheet: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<controls::ScrollY> {
        let state = self.lab_state.as_mut()?;
        state.prepare(Local::now());
        if state
            .prepared
            .as_ref()
            .is_some_and(|(prepared, _)| prepared.has_output())
            && self.scroll_output > 0
        {
            self.scroll_output -= 1;
            let output_scroll = self.output_scroll.clone();
            output_scroll.scroll_to_bottom();
            cx.on_next_frame(window, move |_, window, cx| {
                output_scroll.scroll_to_bottom();
                window.refresh();
                cx.notify();
            });
        }
        let state = self.lab_state.as_ref()?;
        let lab = state.lab.value.as_ref();
        let checking = self.checking.as_ref().filter(|c| c.key == state.key);
        let elsewhere = self
            .checking
            .as_ref()
            .filter(|c| c.key != state.key)
            .map(|c| c.title.as_str());
        let folder = lab.map(|lab| lab.folder.clone());
        let frame = page_frame(Local::now(), None, cx);
        Some(lab::drawer(
            lab::Drawer {
                prepared: state
                    .prepared
                    .as_ref()
                    .map(|(prepared, _)| prepared.as_ref()),
                error: state.lab.error.as_deref(),
                readings: self
                    .readings
                    .get(&state.key)
                    .map(Vec::as_slice)
                    .unwrap_or_default(),
                checking: checking.is_some(),
                stopping: checking.is_some_and(|c| c.stop.asked()),
                elsewhere,
                check_said: self
                    .check_said
                    .as_ref()
                    .filter(|(key, _, _)| *key == state.key)
                    .map(|(_, said, _)| said.lines.as_slice())
                    .unwrap_or_default(),
                width,
                sheet,
                drawer_scroll: state.scroll.clone(),
                output_scroll: self.output_scroll.clone(),
                close_focus: self.lab_close_focus.clone(),
                check_focus: self.lab_check_focus.clone(),
                stop_focus: self.lab_stop_focus.clone(),
                output_focus: self.lab_output_focus.clone(),
                on_folder: Box::new(cx.listener(move |this, _, _, cx| {
                    if let Some(folder) = folder.clone() {
                        this.open_lab_folder(folder, cx);
                    }
                })),
                on_check: Box::new(cx.listener(|this, _, window, cx| this.run_check(window, cx))),
                on_stop: Box::new(cx.listener(|this, _, _, cx| this.stop_check(cx))),
                on_link: Rc::new(|url, _, cx| thread::open_web(url, cx)),
                on_close: Box::new(cx.listener(|this, _, window, cx| {
                    this.drawer_run = None;
                    this.keep_layers_focus(window, cx);
                    cx.notify();
                })),
            },
            &frame,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::{Checking, LabRead, LabState};
    use std::time::Instant;

    fn lab(at: Option<&str>) -> crate::views::Lab {
        let check = at.map(|at| {
            format!(
                r#"{{"at":"{at}","passed":false,"exit":1,"output":"","recorded":true,"assisted":false}}"#
            )
        });
        crate::views::parse(
            "lab",
            &format!(
                r#"{{"node":"go/g3.1","title":"Errors","folder":"/v/go/labs/g3.1","exists":true,
                    "check":"code","last_check":{}}}"#,
                check.unwrap_or("null".into())
            ),
        )
        .unwrap()
    }

    #[test]
    fn a_check_stops_when_its_window_or_vault_goes_away() {
        let stop = std::sync::Arc::new(crate::opsi::Stop::default());
        let checking = Checking {
            key: "go/g3.1".into(),
            title: "Errors".into(),
            stop: stop.clone(),
        };
        assert!(!stop.asked());
        drop(checking);
        assert!(
            stop.asked(),
            "the background then ends the check and its checker"
        );
    }

    #[test]
    fn one_read_of_the_lab_at_a_time_and_a_change_meanwhile_reads_again() {
        let mut state = LabState::new("go/g3.1".into(), 1);
        assert!(state.begin_read());
        assert!(!state.begin_read(), "one is on its way");
        let began = Instant::now();
        let done = state.finish_read(began, Ok(lab(Some("2026-11-24T19:00:00Z"))));
        assert_eq!(
            done,
            LabRead {
                again: true,
                newer: true
            }
        );
        assert!(state.begin_read());
        let done = state.finish_read(Instant::now(), Ok(lab(Some("2026-11-24T19:00:00Z"))));
        assert_eq!(
            done,
            LabRead {
                again: false,
                newer: false
            },
            "the same check"
        );
        assert!(state.begin_read());
        let done = state.finish_read(Instant::now(), Err(anyhow::anyhow!("graph.toml is broken")));
        assert!(!done.newer, "a failed read keeps what showed");
        assert_eq!(state.lab.error.as_deref(), Some("graph.toml is broken"));
        assert!(state.lab.value.is_some());
    }
}
