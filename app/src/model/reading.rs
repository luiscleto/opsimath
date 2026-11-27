//! A lesson's reading from Home: what a lesson step's link says, where the sheet it opens
//! stands, and what the sheet has read of its lesson.

use crate::views::{Lab, Source, StepKind, Today};

/// The narrowest the sheet stands beside Home's plan; narrower, it covers the page.
const NARROWEST_BESIDE: f32 = 320.;
/// The room left between the plan and the sheet.
const GAP: f32 = 24.;

/// The links of the day's plan: each lesson with something to read, once, with its link's
/// words, in the plan's order.
pub fn plan_links(today: &Today) -> Vec<(String, &'static str)> {
    let mut links: Vec<(String, &'static str)> = Vec::new();
    for step in today.agenda.iter().filter(|s| s.kind == StepKind::Lesson) {
        let Some(key) = step.nodes.first() else {
            continue;
        };
        if links.iter().any(|(lesson, _)| lesson == key) {
            continue;
        }
        if let Some(words) = reading_link(step.sources, step.has_lab) {
            links.push((key.clone(), words));
        }
    }
    links
}

/// Whether the sheet reads `key`'s lab: not for a lesson whose step says it has none, so a
/// lesson with only reading never says a lab it does not have could not be read.
pub fn lab_to_read(today: &Today, key: &str) -> bool {
    !today.agenda.iter().any(|step| {
        step.kind == StepKind::Lesson
            && step.nodes.first().is_some_and(|lesson| lesson == key)
            && step.has_lab == Some(false)
    })
}

/// What a lesson step's link says, from what the plan says the lesson has, as the thread's
/// top bar names the same: "Lab and reading" for a lesson with a lab, "Reading" for one
/// with sources. Nothing for a lesson with neither, or from an opsi that does not say.
pub fn reading_link(sources: Option<usize>, has_lab: Option<bool>) -> Option<&'static str> {
    match (sources.unwrap_or(0), has_lab.unwrap_or(false)) {
        (_, true) => Some("Lab and reading"),
        (sources, false) if sources > 0 => Some("Reading"),
        _ => None,
    }
}

/// What becomes of the keyboard's focus as the sheet covers Home or stops covering it.
#[derive(Debug, PartialEq)]
pub enum SheetFocus {
    /// The sheet takes it, so no key reaches a box it covers.
    Take,
    /// It goes back to where it was before the sheet took it.
    Return,
    Stay,
}

/// What becomes of the focus: `covers`, the sheet covers Home; `inside`, the sheet or
/// something in it has the focus, such as text selected in its lab task; `nowhere`, nothing
/// has it; `before`, where it was before the sheet took it is known. Once the sheet no
/// longer covers, focus the learner moved elsewhere stays there.
pub fn sheet_focus(covers: bool, inside: bool, nowhere: bool, before: bool) -> SheetFocus {
    match (covers, inside) {
        (true, true) => SheetFocus::Stay,
        (true, false) => SheetFocus::Take,
        (false, _) if before && (inside || nowhere) => SheetFocus::Return,
        (false, _) => SheetFocus::Stay,
    }
}

/// What the open sheet has read of its lesson: its sources and its lab, each once its read
/// answers, and whether a read failed. Each opening asks again, and only the answers to the
/// latest ask count, so of two reads for one lesson the later one wins.
#[derive(Debug, Default)]
pub struct SheetReads {
    asked: u64,
    key: String,
    pub sources: Option<Vec<Source>>,
    pub lab: Option<Lab>,
    pub failed: bool,
}

impl SheetReads {
    /// Asks for `key`'s sources, and its lab `with_lab`, and gives the number their answers
    /// bring. What shows of the same lesson stays until they answer.
    pub fn ask(&mut self, key: &str, with_lab: bool) -> u64 {
        if self.key != key {
            *self = SheetReads {
                asked: self.asked,
                key: key.to_string(),
                ..SheetReads::default()
            };
        }
        if !with_lab {
            self.lab = None;
        }
        self.failed = false;
        self.asked += 1;
        self.asked
    }

    /// What was read of `key`, when it is the lesson last asked for.
    pub fn of(&self, key: &str) -> Option<&SheetReads> {
        (self.key == key).then_some(self)
    }

    pub fn sources_read(&mut self, asked: u64, read: anyhow::Result<Vec<Source>>) {
        if asked == self.asked {
            match read {
                Ok(sources) => self.sources = Some(sources),
                Err(_) => self.failed = true,
            }
        }
    }

    pub fn lab_read(&mut self, asked: u64, read: anyhow::Result<Lab>) {
        if asked == self.asked {
            match read {
                Ok(lab) => self.lab = Some(lab),
                Err(_) => self.failed = true,
            }
        }
    }
}

/// Where a press was, in pixels from the window's top left corner.
pub type Press = (f32, f32);

/// The lesson whose sheet is open after a click on `lesson`'s link, pressed at `at`, none
/// for a key: it opens the lesson's sheet in place of any other, or closes its own. When
/// `closed` says the press that made this click also closed the sheet from outside it,
/// that press was on this lesson's own link and it stays closed.
pub fn pressed_link(
    open: Option<&str>,
    closed: Option<(Press, &str)>,
    lesson: &str,
    at: Option<Press>,
) -> Option<String> {
    let reclicked = at.is_some_and(|at| closed == Some((at, lesson)));
    (!reclicked && open != Some(lesson)).then(|| lesson.to_string())
}

/// The sheet's width beside Home's plan, which ends `plan_right` from the window's left
/// edge, so every Start stays in sight; none where the window has no room for it beside
/// the plan, or Home stands in one column, and the sheet covers the page.
pub fn sheet_beside(window: f32, plan_right: Option<f32>, wanted: f32) -> Option<f32> {
    let room = window - plan_right? - GAP;
    (room >= NARROWEST_BESIDE).then(|| wanted.min(room))
}

#[cfg(test)]
mod tests {
    use super::{
        SheetFocus, SheetReads, lab_to_read, plan_links, pressed_link, reading_link, sheet_beside,
        sheet_focus,
    };
    use crate::model::fixtures::{lesson_step, step, today};
    use crate::views::{Lab, Source, StepKind, StepStatus, parse};

    fn has(sources: usize, has_lab: bool, mut step: crate::views::Step) -> crate::views::Step {
        step.sources = Some(sources);
        step.has_lab = Some(has_lab);
        step
    }

    #[test]
    fn the_plans_lessons_with_something_to_read_have_a_link_each_once() {
        let plan = today(vec![
            step(StepKind::Gate, StepStatus::Today, &["rust/r9.1"], None),
            has(2, false, lesson_step()),
            step(StepKind::Diagnostic, StepStatus::Today, &["go/g3.1"], None),
            has(
                0,
                true,
                step(StepKind::Lesson, StepStatus::Beyond, &["go/g2.1"], None),
            ),
            has(
                0,
                false,
                step(StepKind::Lesson, StepStatus::Done, &["go/g1.1"], None),
            ),
            has(2, false, lesson_step()),
        ]);
        assert_eq!(
            plan_links(&plan),
            [
                ("rust/r9.2".to_string(), "Reading"),
                ("go/g2.1".to_string(), "Lab and reading")
            ]
        );
    }

    #[test]
    fn the_link_names_the_lab_and_says_nothing_the_plan_does_not() {
        assert_eq!(reading_link(Some(2), Some(false)), Some("Reading"));
        assert_eq!(reading_link(Some(2), Some(true)), Some("Lab and reading"));
        assert_eq!(
            reading_link(Some(0), Some(true)),
            Some("Lab and reading"),
            "a lab with no sources listed"
        );
        assert_eq!(reading_link(Some(0), Some(false)), None);
        assert_eq!(
            reading_link(None, Some(true)),
            Some("Lab and reading"),
            "sources that could not be read"
        );
        assert_eq!(reading_link(None, None), None, "an opsi that does not say");
    }

    fn book() -> Vec<Source> {
        vec![Source {
            text: "Book 9.2".into(),
            url: Some("https://doc.rust-lang.org/book/ch09-02.html".into()),
        }]
    }

    fn lab(task: &str) -> Lab {
        parse(
            "lab",
            &format!(
                r#"{{"node":"rust/r9.2","title":"Result","folder":"/v/rust/labs/r9.2",
                    "exists":true,"check":"code","task":"{task}"}}"#
            ),
        )
        .unwrap()
    }

    #[test]
    fn the_sheet_shows_what_its_reads_answer_and_says_when_one_fails() {
        let mut reads = SheetReads::default();
        let asked = reads.ask("rust/r9.2", true);
        let shown = reads.of("rust/r9.2").unwrap();
        assert_eq!(
            (&shown.sources, shown.failed),
            (&None, false),
            "the title alone"
        );
        reads.sources_read(asked, Ok(book()));
        reads.lab_read(asked, Err(anyhow::anyhow!("opsi lab took too long")));
        let shown = reads.of("rust/r9.2").unwrap();
        assert_eq!(shown.sources, Some(book()));
        assert!(shown.lab.is_none());
        assert!(shown.failed);
        assert!(reads.of("go/g2.1").is_none());

        let again = reads.ask("rust/r9.2", true);
        let shown = reads.of("rust/r9.2").unwrap();
        assert_eq!(
            (shown.sources.clone(), shown.failed),
            (Some(book()), false),
            "opened again, it keeps what it read until the new reads answer"
        );
        reads.lab_read(again, Ok(lab("Write it.")));
        assert_eq!(
            reads.lab.as_ref().unwrap().task.as_deref(),
            Some("Write it.")
        );

        reads.ask("go/g2.1", true);
        assert!(
            reads.of("go/g2.1").unwrap().sources.is_none(),
            "another lesson"
        );
    }

    #[test]
    fn of_two_reads_for_one_lesson_the_later_one_wins() {
        let mut reads = SheetReads::default();
        let first = reads.ask("rust/r9.2", true);
        let second = reads.ask("rust/r9.2", true);
        reads.lab_read(second, Ok(lab("The task now.")));
        reads.lab_read(first, Ok(lab("The task before.")));
        reads.sources_read(first, Err(anyhow::anyhow!("graph.toml is broken")));
        assert_eq!(
            reads.lab.as_ref().unwrap().task.as_deref(),
            Some("The task now.")
        );
        assert!(!reads.failed, "an earlier read's failure is old news");

        let gone = reads.ask("go/g2.1", true);
        reads.ask("rust/r9.2", true);
        reads.sources_read(gone, Ok(book()));
        assert!(reads.of("rust/r9.2").unwrap().sources.is_none());
    }

    #[test]
    fn the_sheet_stands_beside_the_plan_while_there_is_room_and_covers_the_page_otherwise() {
        assert_eq!(sheet_beside(1400., Some(564.), 392.), Some(392.));
        assert_eq!(sheet_beside(1100., Some(424.), 620.), Some(620.));
        assert_eq!(
            sheet_beside(1100., Some(424.), 700.),
            Some(652.),
            "as wide as the room leaves"
        );
        assert_eq!(sheet_beside(760., Some(424.), 392.), None, "no room");
        assert_eq!(sheet_beside(1050., None, 392.), None, "one column");
    }

    #[test]
    fn a_link_opens_its_sheet_in_place_of_another_and_closes_its_own() {
        let at = Some((300., 200.));
        assert_eq!(
            pressed_link(None, None, "rust/r9.2", at).as_deref(),
            Some("rust/r9.2")
        );
        assert_eq!(pressed_link(Some("rust/r9.2"), None, "rust/r9.2", at), None);
        assert_eq!(
            pressed_link(Some("go/g2.1"), None, "rust/r9.2", None).as_deref(),
            Some("rust/r9.2"),
            "by a key"
        );
    }

    #[test]
    fn the_press_that_closed_a_sheet_from_outside_does_not_open_it_again() {
        let on_link = (300., 200.);
        let closed = Some((on_link, "rust/r9.2"));
        assert_eq!(pressed_link(None, closed, "rust/r9.2", Some(on_link)), None);
        assert_eq!(
            pressed_link(None, Some((on_link, "go/g2.1")), "rust/r9.2", Some(on_link)).as_deref(),
            Some("rust/r9.2"),
            "another lesson's sheet closed as this link was pressed"
        );
        assert_eq!(
            pressed_link(
                None,
                Some(((80., 90.), "rust/r9.2")),
                "rust/r9.2",
                Some(on_link)
            )
            .as_deref(),
            Some("rust/r9.2"),
            "an earlier press elsewhere closed it"
        );
        assert_eq!(
            pressed_link(None, closed, "rust/r9.2", None).as_deref(),
            Some("rust/r9.2"),
            "a key presses nowhere"
        );
    }

    #[test]
    fn the_sheet_holds_the_focus_while_it_covers_and_gives_it_back_from_anything_in_it() {
        assert_eq!(sheet_focus(true, false, false, false), SheetFocus::Take);
        assert_eq!(
            sheet_focus(true, true, false, true),
            SheetFocus::Stay,
            "text selected in the lab task is in the sheet"
        );
        assert_eq!(
            sheet_focus(false, true, false, true),
            SheetFocus::Return,
            "closed or widened with text selected in it"
        );
        assert_eq!(sheet_focus(false, false, true, true), SheetFocus::Return);
        assert_eq!(
            sheet_focus(false, false, false, true),
            SheetFocus::Stay,
            "the learner moved it elsewhere"
        );
        assert_eq!(
            sheet_focus(false, true, false, false),
            SheetFocus::Stay,
            "a sheet beside the plan the learner clicked into"
        );
    }

    #[test]
    fn a_lesson_the_plan_says_has_no_lab_is_not_read_for_one() {
        let plan = today(vec![
            has(2, false, lesson_step()),
            has(
                0,
                true,
                step(StepKind::Lesson, StepStatus::Beyond, &["go/g2.1"], None),
            ),
        ]);
        assert!(!lab_to_read(&plan, "rust/r9.2"));
        assert!(lab_to_read(&plan, "go/g2.1"));

        let mut reads = SheetReads::default();
        let asked = reads.ask("go/g2.1", true);
        reads.lab_read(asked, Ok(lab("Write it.")));
        reads.ask("go/g2.1", false);
        assert!(
            reads.lab.is_none(),
            "a lab the plan no longer says it has goes"
        );
    }
}
