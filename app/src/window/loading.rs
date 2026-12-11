//! Reading opsi's views and keeping them current: every view at once, the sessions
//! alone while one works, opsi's limits on files and a lesson's sources, and the watcher
//! that reads again when the vault changes.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::Local;
use gpui_kit::*;
use notify::{RecursiveMode, Watcher as _};

use crate::model;
use crate::views::{Loaded, Message, PastRun, Session, Time};
use crate::{alert, confine, watch};

use super::Workspace;

/// The longest the window goes without reading every view.
const REFRESH: Duration = Duration::from_secs(60);
/// How often the window asks whether a working session has stopped.
const TICK: Duration = Duration::from_millis(1500);
/// How often the file watcher's events are collected.
const SETTLE: Duration = Duration::from_millis(250);
/// How many runs `opsi sessions --past` is asked for, and how many more per earlier day
/// the thread reaches back, for the results cards of past chapters.
const PAST_RUNS: usize = 20;
const PAST_RUNS_PER_DAY: usize = 10;

impl Workspace {
    /// Asks for the sessions' status often while one works, so "is writing" clears soon
    /// after it stops, every other tick while one is open, and reads every view at the
    /// quiet rate otherwise.
    pub(super) fn keep_up(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let mut tick: u64 = 0;
            loop {
                cx.background_executor().timer(TICK).await;
                tick += 1;
                let alive = this.update(cx, |this, cx| {
                    // A session stopped on a prompt in its terminal writes nothing the
                    // watcher sees: while one is open, the sessions are asked now and then.
                    let open = this.sessions().iter().any(|s| s.role.speaks());
                    let busy = model::busy(this.sessions()) || this.sending.is_some();
                    if this.last_read.elapsed() >= REFRESH {
                        this.refresh(cx);
                        this.watch_lab(cx);
                        if this.limits.is_none() {
                            this.read_limits(cx);
                        }
                    } else if busy || (open && tick.is_multiple_of(2)) {
                        this.poll_sessions(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads the sessions alone; a change reads every view.
    fn poll_sessions(&mut self, cx: &mut Context<Self>) {
        if self.polling || self.loading {
            return;
        }
        self.polling = true;
        let opsi = self.opsi.clone();
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let sessions = cx
                .background_executor()
                .spawn(async move { opsi.sessions() })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.polling = false;
                let changed = match (&sessions, &this.sessions.value) {
                    (Ok(new), Some(old)) => new != old,
                    _ => true,
                };
                if changed {
                    this.keep_sessions(began, sessions, cx);
                    this.rebuild(cx);
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    /// Watches the vault from the background, since setting up the watches reads its
    /// folders. Without a watcher the views are still read every minute.
    pub(super) fn start_watching(&self, cx: &mut Context<Self>) {
        let Some(vault) = self.opsi.vault().map(Path::to_path_buf) else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let made = cx
                .background_executor()
                .spawn(async move {
                    // Events name the folder as the system does, which a relative path
                    // or a link in the one given would not match.
                    let root = vault.canonicalize().unwrap_or(vault);
                    watch::vault(&root).map(|(watcher, events)| (watcher, events, root))
                })
                .await;
            match made {
                Ok((watcher, events, root)) => {
                    let _ = this.update(cx, |this, cx| {
                        this.watcher = Some(Arc::new(Mutex::new(watcher)));
                        this.watch_root = Some(root.clone());
                        this.watch_lab(cx);
                        this.follow_changes(events, root, cx);
                    });
                }
                Err(error) => eprintln!("the study folder is not watched: {error}"),
            }
        })
        .detach();
    }

    /// Collects the watcher's events every little while: a write that changes what the
    /// window shows reads every view, and one in the lab's folders reads or watches the lab.
    fn follow_changes(
        &self,
        events: Receiver<notify::Result<notify::Event>>,
        vault: PathBuf,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SETTLE).await;
                let events: Vec<notify::Event> = events.try_iter().filter_map(Result::ok).collect();
                let changed = events.iter().any(|event| watch::relevant(&vault, event));
                let sources = events.iter().any(|event| {
                    watch::relevant(&vault, event)
                        && event.paths.iter().any(|p| p.ends_with("resources.md"))
                });
                let config = events.iter().any(|event| {
                    watch::relevant(&vault, event)
                        && event
                            .paths
                            .iter()
                            .any(|p| p == &vault.join("opsimath.toml"))
                });
                let folders = watch::new_folders(&vault, &events);
                let made = !folders.is_empty();
                if made {
                    let watcher = this.update(cx, |this, _| this.watcher.clone());
                    if let Ok(Some(watcher)) = watcher {
                        cx.background_executor()
                            .spawn(async move {
                                if let Ok(mut watcher) = watcher.lock() {
                                    for folder in &folders {
                                        let _ = watcher.watch(folder, RecursiveMode::NonRecursive);
                                    }
                                }
                            })
                            .await;
                    }
                }
                let alive = this.update(cx, |this, cx| {
                    let Some(key) = this.lab_state.as_ref().map(|state| state.key.clone()) else {
                        return;
                    };
                    let change = events
                        .iter()
                        .map(|event| watch::touches_lab(&vault, &key, event))
                        .max()
                        .unwrap_or(watch::LabChange::None);
                    // A subject's folder made just now may already hold the lab's.
                    if change == watch::LabChange::Folders || made {
                        this.watch_lab(cx);
                    } else if change == watch::LabChange::Files {
                        this.read_lab(cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
                if !changed {
                    continue;
                }
                let alive = this.update(cx, |this, cx| {
                    if sources {
                        this.reading_asked.clear();
                    }
                    if config {
                        this.read_limits(cx);
                    }
                    this.refresh(cx);
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Reads every view. One read at a time; a change during a read asks for one more.
    pub(super) fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.load_again = true;
            return;
        }
        self.loading = true;
        let opsi = self.opsi.clone();
        let runs = past_runs_asked(self.days_back).max(self.past_wanted);
        let began = Instant::now();
        cx.spawn(async move |this, cx| {
            let (today, sessions, messages, map, past) = cx
                .background_executor()
                .spawn(async move {
                    std::thread::scope(|scope| {
                        let today = scope.spawn(|| opsi.today());
                        let sessions = scope.spawn(|| opsi.sessions());
                        let map = scope.spawn(|| opsi.map());
                        let past = scope.spawn(|| opsi.past(runs));
                        let messages = opsi.messages();
                        let files = confine::found_files(opsi.vault(), &messages);
                        (
                            joined(today),
                            joined(sessions),
                            (messages, files),
                            joined(map),
                            joined(past),
                        )
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.today.set_read(began, today);
                this.keep_sessions(began, sessions, cx);
                this.keep_messages(began, messages);
                this.map.set_read(began, map);
                this.past.keep(began, runs, past);
                let first_thread = if this.home.is_none() && this.sessions.value.is_some() {
                    let open = this.sessions().iter().any(|s| s.role.speaks());
                    this.home = Some(!open);
                    open
                } else {
                    false
                };
                this.loading = false;
                this.last_read = Instant::now();
                this.rebuild(cx);
                if first_thread {
                    let landing = model::landing(&this.rows, None);
                    if landing != model::Landing::End {
                        this.land_at(landing, cx);
                    }
                }
                if this.subjects.is_some() {
                    this.load_subject_log(cx);
                }
                if std::mem::take(&mut this.load_again) {
                    this.refresh(cx);
                } else {
                    this.cover_past(false, cx);
                }
            });
        })
        .detach();
    }

    /// The last read of past runs came back full, so reaching further back may need more.
    pub(super) fn more_past_runs(&self) -> bool {
        self.past.may_hold_more()
    }

    /// Reads more past runs while the ended conversations Home lists reach back further
    /// than the last read did, so each is named and dated, as `PastRuns::to_cover` says.
    /// `pressed`: the learner asked for the list just now.
    pub(super) fn cover_past(&mut self, pressed: bool, cx: &mut Context<Self>) {
        if self.home != Some(true) || self.earlier_shown == 0 {
            return;
        }
        let listed = model::conversations(self.views(), Local::now(), self.earlier_shown);
        if let Some(runs) = self
            .past
            .to_cover(self.past_wanted, listed.reaches, pressed)
        {
            self.past_wanted = runs;
            self.refresh(cx);
        }
    }

    /// Keeps a read of the sessions, and notifies of what started to wait for the learner
    /// since the read before, unless the learner turned that off or the window is the
    /// one in use, where it shows.
    pub(super) fn keep_sessions(
        &mut self,
        began: Instant,
        read: anyhow::Result<Vec<Session>>,
        cx: &mut Context<Self>,
    ) {
        let before = self.sessions.value.clone();
        self.sessions.set_read(began, read);
        self.sync_shown_messages();
        let Some(after) = &self.sessions.value else {
            return;
        };
        let summaries = model::to_notify(
            before.as_deref(),
            after,
            self.notifications,
            self.window_active,
        );
        if summaries.is_empty() {
            return;
        }
        cx.background_executor()
            .spawn(async move {
                for summary in summaries {
                    if let Err(error) = alert::send(&summary) {
                        eprintln!("could not notify: {error:#}");
                    }
                }
            })
            .detach();
    }

    /// Keeps a read of the messages, with where their files are found in the vault.
    pub(super) fn keep_messages(
        &mut self,
        began: Instant,
        read: (anyhow::Result<Vec<Message>>, confine::Found),
    ) {
        let (messages, files) = read;
        self.messages.set_read(began, messages);
        if self.messages.read == Some(began) {
            self.attachment_files = Rc::new(files);
        }
        self.sync_shown_messages();
    }

    /// Reads opsi's limits on attached files. An opsi that gives none cannot attach
    /// them, and no box offers to.
    pub(super) fn read_limits(&self, cx: &mut Context<Self>) {
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let config = cx
                .background_executor()
                .spawn(async move { opsi.config() })
                .await;
            let _ = this.update(cx, |this, cx| {
                // A read that failed keeps what was known; the next refresh asks again.
                if let Ok(config) = config {
                    this.limits = config.attachments;
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Reads a lesson's sources once, for the top bar's link and the Subjects sheet.
    pub(super) fn want_reading(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.reading_asked.insert(key.clone()) {
            return;
        }
        let opsi = self.opsi.clone();
        cx.spawn(async move |this, cx| {
            let asked = key.clone();
            let sources = cx
                .background_executor()
                .spawn(async move { opsi.reading(&asked) })
                .await;
            let _ = this.update(cx, |this, cx| {
                match sources {
                    Ok(sources) => {
                        this.readings.insert(key, sources);
                    }
                    Err(_) => {
                        this.reading_asked.remove(&key);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// The last good read of past runs, and how many runs that read asked for.
#[derive(Default)]
pub(super) struct PastRuns {
    pub(super) runs: Loaded<Vec<PastRun>>,
    asked: usize,
}

impl PastRuns {
    /// Keeps a read that began at `began` and asked for `asked` runs. A read that failed
    /// leaves the runs held, so what they were asked with stays too.
    fn keep(&mut self, began: Instant, asked: usize, read: anyhow::Result<Vec<PastRun>>) {
        let gave = read.is_ok();
        self.runs.set_read(began, read);
        if gave && self.runs.read == Some(began) {
            self.asked = asked;
        }
    }

    /// The runs held may leave older ones out: the last read that gave any came back full,
    /// or none has given any.
    fn may_hold_more(&self) -> bool {
        self.runs
            .value
            .as_ref()
            .is_none_or(|runs| may_hold_more(runs.len(), self.asked))
    }

    /// How many runs to read so they reach back to `reaches`, when that takes a read:
    /// twice what the last read that gave runs asked for, or `wanted` if that is more. A
    /// read of `wanted` still on its way is not asked for again. After a read that failed,
    /// only the learner's press, `pressed`, asks again, so a failing opsi is not asked
    /// over and over.
    fn to_cover(&self, wanted: usize, reaches: Option<Time>, pressed: bool) -> Option<usize> {
        let asked = self.asked.max(PAST_RUNS);
        let failed = self.runs.error.is_some();
        if (failed && !pressed) || (!failed && wanted > asked) {
            return None;
        }
        let held = self.runs.value.as_deref().unwrap_or_default();
        if model::past_covers(reaches, held, self.may_hold_more()) {
            return None;
        }
        Some(wanted.max(asked * 2))
    }
}

/// What a read on its own thread gave, or why it gave nothing.
fn joined<T>(handle: std::thread::ScopedJoinHandle<'_, anyhow::Result<T>>) -> anyhow::Result<T> {
    handle.join().unwrap_or_else(|_| {
        Err(anyhow::anyhow!(
            "reading your study folder stopped unexpectedly"
        ))
    })
}

/// How many past runs a read asks for while the thread reaches `days_back` earlier days.
fn past_runs_asked(days_back: usize) -> usize {
    PAST_RUNS + days_back * PAST_RUNS_PER_DAY
}

/// A read that gave `held` runs of the `asked` may have left older ones out; one that gave
/// fewer holds them all.
fn may_hold_more(held: usize, asked: usize) -> bool {
    held >= asked
}

#[cfg(test)]
mod tests {
    use super::{PAST_RUNS, PastRuns, may_hold_more, past_runs_asked};
    use crate::views::{PastRun, Role};
    use chrono::DateTime;
    use std::time::{Duration, Instant};

    fn runs(count: usize) -> Vec<PastRun> {
        let run = DateTime::parse_from_rfc3339("2026-11-24T09:00:00+00:00").unwrap();
        (0..count)
            .map(|n| PastRun {
                id: format!("t{n}"),
                role: Role::Examiner,
                run,
                closed: None,
                results: None,
                follows: None,
            })
            .collect()
    }

    #[test]
    fn a_failed_read_of_past_runs_leaves_reaching_further_back_as_it_was() {
        let mut past = PastRuns::default();
        let first = Instant::now();
        past.keep(first, past_runs_asked(0), Ok(runs(past_runs_asked(0))));
        assert!(past.may_hold_more());
        past.keep(
            first + Duration::from_secs(1),
            past_runs_asked(1),
            Err(anyhow::anyhow!("opsi timed out")),
        );
        assert!(
            past.may_hold_more(),
            "a read that gave nothing says nothing about older runs"
        );
        past.keep(
            first + Duration::from_secs(2),
            past_runs_asked(1),
            Ok(runs(past_runs_asked(0) + 3)),
        );
        assert!(!past.may_hold_more(), "a short read holds every run");
    }

    #[test]
    fn a_failed_read_of_past_runs_is_asked_for_again_at_the_next_press() {
        let reaches = DateTime::parse_from_rfc3339("2026-11-20T09:00:00+00:00").unwrap();
        let first = Instant::now();
        let later = |seconds| first + Duration::from_secs(seconds);
        let failed = || Err(anyhow::anyhow!("opsi timed out"));
        let mut past = PastRuns::default();
        past.keep(first, past_runs_asked(0), failed());
        assert_eq!(
            past.to_cover(0, Some(reaches), false),
            None,
            "a read that comes back failed does not ask again by itself"
        );
        assert_eq!(
            past.to_cover(0, Some(reaches), true),
            Some(2 * PAST_RUNS),
            "the first read failed: a press asks"
        );
        past.keep(later(1), PAST_RUNS, Ok(runs(PAST_RUNS)));
        assert_eq!(
            past.to_cover(0, Some(reaches), false),
            Some(2 * PAST_RUNS),
            "a full read that stops short of the list"
        );
        assert_eq!(
            past.to_cover(2 * PAST_RUNS, Some(reaches), true),
            None,
            "a read on its way is not asked for again"
        );
        past.keep(later(2), 2 * PAST_RUNS, failed());
        assert_eq!(past.to_cover(2 * PAST_RUNS, Some(reaches), false), None);
        assert_eq!(
            past.to_cover(2 * PAST_RUNS, Some(reaches), true),
            Some(2 * PAST_RUNS),
            "it failed: the next press asks again"
        );
        assert_eq!(past.to_cover(0, None, true), None, "nothing listed");
    }

    #[test]
    fn past_runs_are_read_again_only_when_the_last_read_was_filled() {
        let first = past_runs_asked(0);
        assert!(
            may_hold_more(first, first),
            "a full read may have left some out"
        );
        assert!(
            !may_hold_more(first - 1, first),
            "a short read holds every run"
        );
        let one_day_back = past_runs_asked(1);
        assert!(one_day_back > first);
        assert!(
            !may_hold_more(first + 5, one_day_back),
            "more than the first read asked for, but fewer than this one did"
        );
        assert!(may_hold_more(one_day_back, one_day_back));
    }
}
