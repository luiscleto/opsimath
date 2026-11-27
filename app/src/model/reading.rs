//! A lesson's reading from Home: the lessons of the day's plan, what a lesson step's link
//! says, and where the sheet it opens stands.

use crate::views::{Source, StepKind, Today};

/// The narrowest the sheet stands beside Home's plan; narrower, it covers the page.
const NARROWEST_BESIDE: f32 = 320.;
/// The room left between the plan and the sheet.
const GAP: f32 = 24.;

/// The lessons of the day's plan, each once, in its order: those whose reading and lab
/// Home reads.
pub fn plan_lessons(today: &Today) -> Vec<String> {
    let mut lessons: Vec<String> = Vec::new();
    let keys = today
        .agenda
        .iter()
        .filter(|step| step.kind == StepKind::Lesson)
        .filter_map(|step| step.nodes.first());
    for key in keys {
        if !lessons.contains(key) {
            lessons.push(key.clone());
        }
    }
    lessons
}

/// What a lesson step's link says, as the thread's top bar names the same: "Lab and
/// reading" for a lesson with a lab, "Reading" for one with sources. Nothing for a lesson
/// with neither, or while either read is on its way, so the link never changes its words.
pub fn reading_link(sources: Option<&[Source]>, has_lab: Option<bool>) -> Option<&'static str> {
    match (sources?, has_lab?) {
        (_, true) => Some("Lab and reading"),
        (sources, false) if !sources.is_empty() => Some("Reading"),
        _ => None,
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
    use super::{plan_lessons, pressed_link, reading_link, sheet_beside};
    use crate::model::fixtures::{lesson_step, step, today};
    use crate::views::{Source, StepKind, StepStatus};

    #[test]
    fn the_plan_reads_the_reading_of_its_lessons_only_each_once() {
        let plan = today(vec![
            step(StepKind::Gate, StepStatus::Today, &["rust/r9.1"], None),
            lesson_step(),
            step(StepKind::Diagnostic, StepStatus::Today, &["go/g3.1"], None),
            step(StepKind::Lesson, StepStatus::Beyond, &["go/g2.1"], None),
            lesson_step(),
        ]);
        assert_eq!(plan_lessons(&plan), ["rust/r9.2", "go/g2.1"]);
    }

    #[test]
    fn the_link_names_the_lab_and_waits_for_both_reads() {
        let book = [Source {
            text: "Book 9.2".into(),
            url: Some("https://doc.rust-lang.org/book/ch09-02.html".into()),
        }];
        assert_eq!(reading_link(Some(&book), Some(false)), Some("Reading"));
        assert_eq!(
            reading_link(Some(&book), Some(true)),
            Some("Lab and reading")
        );
        assert_eq!(
            reading_link(Some(&[]), Some(true)),
            Some("Lab and reading"),
            "a lab with no sources listed"
        );
        assert_eq!(reading_link(Some(&[]), Some(false)), None);
        assert_eq!(
            reading_link(None, Some(true)),
            None,
            "the reading is unread"
        );
        assert_eq!(reading_link(Some(&book), None), None, "the lab is unread");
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
}
