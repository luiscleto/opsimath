//! Markdown set in a voice: a session's, the learner's, or a grade's reason, with links
//! that only open web addresses.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::text::{MarkdownExtensions, TextViewState};
use gpui_kit::base::{
    TextSelectionHandle, TextSelectionRegistration, TextSelectionRun, TextView, TextViewStyle,
};
use gpui_kit::*;

use gpui_kit::component::tooltip::Tooltip;

use crate::files;
use crate::markdown::{Typed, is_plain, plain_as_markdown};
use crate::model;
use crate::theme::{MONO, SANS, SERIF};
use crate::viewed;

use super::Frame;
use super::asides::with_callouts;
use super::figures::{code_in_prose, prose_highlighter};
use super::formulas::{self, DisplayFormula, InlineFormula};

/// How a piece of prose reads: its type, size, ink, and the fill behind its inline code.
#[derive(Clone, Copy)]
pub struct Voice {
    pub family: &'static str,
    pub size: f32,
    pub line: f32,
    pub ink: Hsla,
    pub code: Hsla,
}

impl Voice {
    /// A session: the serif at reading size.
    pub fn session(frame: &Frame) -> Voice {
        Voice {
            family: SERIF,
            size: 17.5,
            line: 1.55,
            ink: frame.palette.ink,
            code: frame.palette.sunk,
        }
    }

    pub(super) fn learner(frame: &Frame) -> Voice {
        Voice {
            family: SANS,
            size: 15.5,
            line: 1.55,
            ink: frame.palette.ink,
            code: frame.palette.raised,
        }
    }

    pub(super) fn reason(frame: &Frame) -> Voice {
        Voice {
            size: 16.,
            ..Voice::session(frame)
        }
    }
}

/// Markdown in a voice, selectable, with inline code in the mono face and a session's `$…$`
/// formulas typeset. Nothing in it draws a picture or loads an address: `![a](b)` and HTML
/// read as the text they are. Prose `viewed` shows as typed is drawn as `typed` draws it.
pub fn prose(id: &str, text: String, voice: Voice, frame: &Frame) -> AnyElement {
    Prose {
        id: id.to_string(),
        text,
        voice,
        frame: frame.clone(),
        typed: false,
    }
    .into_any_element()
}

/// Words in a voice exactly as typed, selectable: every space, tab, blank line and line
/// break where it was typed, wrapped at spaces, and copied as typed.
pub fn typed(id: &str, text: String, voice: Voice, frame: &Frame) -> AnyElement {
    Prose {
        id: id.to_string(),
        text,
        voice,
        frame: frame.clone(),
        typed: true,
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Prose {
    id: String,
    text: String,
    voice: Voice,
    frame: Frame,
    typed: bool,
}

thread_local! {
    static AWAY: RefCell<viewed::Away> = RefCell::default();
}

/// What the view is given for `text`, none for text shown as typed, and whether that is
/// final: prose `viewed` shows as typed, words already as plain as Markdown gets as they
/// are, and other prose checked while the window waits when `viewed` says it may be and it
/// settles soon, otherwise checked away from it and shown as typed until then.
fn given(text: &str, cx: &mut App) -> (Option<String>, bool) {
    let check = viewed::check_for(text);
    if check == viewed::Check::AsTyped {
        return (None, true);
    }
    if is_plain(text) {
        return (Some(text.to_string()), true);
    }
    if let Some(kept) = viewed::kept(text) {
        return (as_markdown(text, &kept), true);
    }
    if check == viewed::Check::Waiting && !AWAY.with(|away| away.borrow().is_slow(text)) {
        if let Some(given) = viewed::waited(text) {
            return (as_markdown(text, &given), true);
        }
        AWAY.with(|away| away.borrow_mut().slowed(text));
    }
    want(text, cx);
    (None, false)
}

/// What the view is given for `text` when the check gives `given`: none when the check
/// shows it as typed.
fn as_markdown(text: &str, given: &str) -> Option<String> {
    (given == text || given != plain_as_markdown(text)).then(|| given.to_string())
}

/// Asks for `text` to be checked away from the window.
fn want(text: &str, cx: &mut App) {
    if AWAY.with(|away| away.borrow_mut().want(text)) {
        cx.defer(start_check);
    }
}

/// What a piece of prose last drew: its text, how it was drawn, and whether that is final
/// or waits for a check away from the window.
#[derive(Default)]
struct Shown {
    text: String,
    look: Look,
    settled: bool,
}

#[derive(Clone)]
enum Look {
    /// The pieces of what the view was given, each with whether the view may parse it
    /// while the window waits.
    Pieces(Rc<Vec<(SharedString, bool)>>),
    Typed(Rc<Words>),
}

impl Default for Look {
    fn default() -> Look {
        Look::Pieces(Rc::default())
    }
}

/// Words as typed, with what is drawn for them.
struct Words {
    text: SharedString,
    typed: Typed,
    shown: SharedString,
}

/// How `text` is drawn, worked out again only when the text changes or the check away from
/// the window it waits for is done: working it out takes time that grows with the text,
/// and prose is drawn on nearly every frame.
fn shown(id: &str, text: &str, typed: bool, window: &mut Window, cx: &mut App) -> Look {
    let shown = window.use_keyed_state(SharedString::from(format!("{id}/shown")), cx, |_, _| {
        Shown::default()
    });
    let last = shown.read(cx);
    if last.text == text && last.settled {
        return last.look.clone();
    }
    if last.text == text && viewed::kept(text).is_none() {
        let look = last.look.clone();
        want(text, cx);
        return look;
    }
    let (given, settled) = if typed { (None, true) } else { given(text, cx) };
    let look = match given {
        Some(given) => Look::Pieces(Rc::new(
            viewed::pieces(&given)
                .into_iter()
                .map(|piece| (SharedString::from(piece.text), piece.waited))
                .collect(),
        )),
        None => {
            let typed = Typed::new(text);
            Look::Typed(Rc::new(Words {
                text: SharedString::from(text.to_string()),
                shown: SharedString::from(typed.shown.clone()),
                typed,
            }))
        }
    };
    shown.update(cx, |shown, _| {
        *shown = Shown {
            text: text.to_string(),
            look: look.clone(),
            settled,
        }
    });
    look
}

/// Checks the text wanted last away from the window, keeps what it gives, and draws the
/// windows again, whose frames ask for what they still need.
fn start_check(cx: &mut App) {
    let Some(text) = AWAY.with(|away| away.borrow_mut().start()) else {
        return;
    };
    let check = cx.background_executor().spawn(async move {
        let given = viewed::escaped_for_view(&text);
        (text, given)
    });
    cx.spawn(async move |cx| {
        let (text, given) = check.await;
        viewed::keep(&text, &given);
        AWAY.with(|away| away.borrow_mut().done());
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

/// What the view last parsed away from the window for a piece of prose, and the text
/// handed to it.
struct ParsedAway {
    view: Entity<TextViewState>,
    handed: SharedString,
}

/// A view of `text` that parses it away from the window. The text is handed over once the
/// frame is drawn, when the view holds the parser options the element gives it, so it is
/// parsed once. Up to `WAITED_BYTES`, the view parses a text that replaces another while
/// the window waits, so the old text is cleared first and the new one added to nothing.
fn parsed_away(key: String, text: SharedString, window: &mut Window, cx: &mut App) -> TextView {
    let away = window.use_keyed_state(SharedString::from(key), cx, |_, cx| ParsedAway {
        view: cx.new(|cx| TextViewState::markdown("", cx)),
        handed: SharedString::default(),
    });
    let view = away.read(cx).view.clone();
    if away.read(cx).handed != text {
        window.defer(cx, move |_, cx| {
            away.update(cx, |away, cx| {
                if away.handed == text {
                    return;
                }
                away.view.update(cx, |view, cx| {
                    if text.len() <= viewed::WAITED_BYTES {
                        view.set_text("", cx);
                        view.push_str(&text, cx);
                    } else {
                        view.set_text(&text, cx);
                    }
                });
                away.handed = text;
            });
        });
    }
    TextView::new(&view)
}

impl RenderOnce for Prose {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Prose {
            id,
            text,
            voice,
            frame,
            typed,
        } = self;
        // Prose is drawn on nearly every frame, and a frame that draws no picture or
        // formula lets go of those kept.
        files::end_frame_once_drawn(window, cx);
        formulas::end_frame_once_drawn(window, cx);
        let look = shown(&id, &text, typed, window, cx);
        let column = div()
            .w_full()
            .font_family(voice.family)
            .text_size(px(voice.size))
            .line_height(relative(voice.line))
            .text_color(voice.ink);
        let pieces = match look {
            Look::Pieces(pieces) => pieces,
            Look::Typed(words) => {
                // The sans face's ligatures would draw `-->` as one arrow.
                return column
                    .font_features(FontFeatures(Arc::new(vec![
                        ("liga".into(), 0),
                        ("calt".into(), 0),
                    ])))
                    .child(TypedWords {
                        id: ElementId::from(SharedString::from(format!("{id}/typed"))),
                        styled: StyledText::new(words.shown.clone()),
                        words,
                        selection: frame.palette.selection,
                    });
            }
        };
        let mut column = column;
        for (at, (piece, waited)) in pieces.iter().enumerate() {
            let key = if at == 0 {
                id.clone()
            } else {
                format!("{id}/{at}")
            };
            let view = if *waited {
                TextView::markdown(SharedString::from(key), piece.clone())
            } else {
                parsed_away(format!("{key}/away"), piece.clone(), window, cx)
            };
            column = column.child(dressed(view, &id, voice, &frame));
        }
        column
    }
}

/// Words as typed, laid out as plain text so nothing folds their spaces, and selectable
/// with the rest of the window: Copy gives the bytes typed behind what is selected.
struct TypedWords {
    id: ElementId,
    words: Rc<Words>,
    styled: StyledText,
    selection: Hsla,
}

/// What words as typed keep between frames: their part in the window's selection, and
/// what of them is selected, for Copy.
struct Kept {
    handle: TextSelectionHandle,
    selected: Rc<RefCell<Selected>>,
    // A drag changes the selection without a frame of its own.
    _refresh: Subscription,
}

#[derive(Default)]
struct Selected {
    words: Option<Rc<Words>>,
    shown: Option<Range<usize>>,
}

impl Kept {
    fn new(window: &mut Window, cx: &mut App) -> Kept {
        let handle = TextSelectionHandle::new(String::new(), cx);
        let selected = Rc::new(RefCell::new(Selected::default()));
        let copied = selected.clone();
        handle.copy_with(
            move |_| {
                let selected = copied.borrow();
                let (Some(words), Some(shown)) = (&selected.words, &selected.shown) else {
                    return String::new();
                };
                let typed = words.typed.typed(shown.clone());
                words.text.get(typed).unwrap_or_default().to_string()
            },
            cx,
        );
        Kept {
            _refresh: handle.refresh_window_on_change(window, cx),
            handle,
            selected,
        }
    }
}

impl Element for TypedWords {
    type RequestLayoutState = (TextSelectionHandle, Rc<RefCell<Selected>>);
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let (handle, selected) = match global_id {
            Some(global_id) => {
                window.with_element_state(global_id, |kept: Option<Kept>, window| {
                    let kept = kept.unwrap_or_else(|| Kept::new(window, cx));
                    ((kept.handle.clone(), kept.selected.clone()), kept)
                })
            }
            None => {
                let kept = Kept::new(window, cx);
                (kept.handle, kept.selected)
            }
        };
        selected.borrow_mut().words = Some(self.words.clone());
        let (layout, ()) = self
            .styled
            .request_layout(global_id, inspector_id, window, cx);
        (layout, (handle, selected))
    }

    fn prepaint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (handle, _): &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.styled
            .prepaint(global_id, inspector_id, bounds, &mut (), window, cx);
        let hitbox = window.insert_hitbox(bounds, HitboxBehavior::Normal);
        let registration = TextSelectionRegistration::new(hitbox, bounds)
            .with_text_bounds(vec![bounds])
            .with_rendered_element(handle, window, cx);
        handle.register(registration, window, cx);
    }

    fn paint(
        &mut self,
        global_id: Option<&GlobalElementId>,
        inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (handle, selected): &mut Self::RequestLayoutState,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let layout = self.styled.layout().clone();
        let run = TextSelectionRun::new(self.words.shown.clone(), layout.clone(), bounds);
        let projection = handle.update_runs(&[run], cx);
        let shown = projection.ranges().first().cloned().flatten();
        selected.borrow_mut().shown = shown.clone();
        if let Some(shown) = shown {
            paint_selection(&layout, shown, self.selection, window);
        }
        self.styled.paint(
            global_id,
            inspector_id,
            bounds,
            &mut (),
            &mut (),
            window,
            cx,
        );
    }
}

/// The selection's fill behind `shown`, line by line.
fn paint_selection(layout: &TextLayout, shown: Range<usize>, color: Hsla, window: &mut Window) {
    let (Some(start), Some(end)) = (
        layout.position_for_index(shown.start),
        layout.position_for_index(shown.end),
    ) else {
        return;
    };
    let line = layout.line_height();
    let edges = layout.bounds();
    let quads = if start.y == end.y {
        vec![Bounds::from_corners(start, point(end.x, end.y + line))]
    } else {
        vec![
            Bounds::from_corners(start, point(edges.right(), start.y + line)),
            Bounds::from_corners(
                point(edges.left(), start.y + line),
                point(edges.right(), end.y),
            ),
            Bounds::from_corners(point(edges.left(), end.y), point(end.x, end.y + line)),
        ]
    };
    for bounds in quads {
        window.paint_quad(fill(bounds, color));
    }
}

/// `view` in `voice`, selectable, with its code, formulas, callouts and links as prose has
/// them.
fn dressed(view: TextView, id: &str, voice: Voice, frame: &Frame) -> TextView {
    let p = frame.palette;
    let inline = StyleRefinement::default()
        .bg(voice.code)
        .rounded(px(4.))
        .px(px(5.))
        .font_family(MONO)
        .text_size(rems(0.84))
        .font_features(FontFeatures::disable_ligatures());
    let style = TextViewStyle::default()
        .with_foreground(voice.ink)
        .with_muted_foreground(p.muted)
        .with_link(p.accent)
        .with_selection(p.selection)
        .with_code_background(voice.code)
        .with_border(p.rule)
        .with_inline_code(HighlightStyle::default())
        .with_paragraph_gap(rems(0.7))
        .with_dark(frame.dark);
    view.selectable(true)
        .style(code_in_prose(style))
        .shared_code_block_highlighter(prose_highlighter(frame.dark, p.syntax))
        .inline_code_style(inline)
        // Raw HTML shows as the text it is written as and loads nothing: a session's
        // `<img>` would draw an address of its own choosing.
        .markdown_extensions(with_callouts(
            MarkdownExtensions::default().raw_html(false),
            voice,
        ))
        .plugin(InlineFormula)
        .plugin(DisplayFormula {
            prose: SharedString::from(id.to_string()),
            size: voice.size,
            ink: voice.ink,
        })
        // Anything a session wrote may hold a link: only a web address is one, with where
        // it leads shown before it is followed. `escaped_for_view` leaves no picture in
        // prose; should one get past it, it loads nothing.
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| Some(Err(no_picture())))))
        .link(|link, _| model::web_link(&link.url).then(|| link.clone()))
        .link_tooltip(|url, window, cx| web_tooltip(url, window, cx))
        .on_link_click(|url, _, _, cx| open_web(url, cx))
}

fn no_picture() -> ImageCacheError {
    ImageCacheError::Other(Arc::new(anyhow::anyhow!("prose draws no picture")))
}

/// Opens a web address with the system's browser, and nothing that is not one.
pub fn open_web(url: &str, cx: &mut App) {
    if model::web_link(url) {
        cx.open_url(url);
    }
}

/// Where a link leads, shown while the pointer is over it.
pub fn web_tooltip(url: &str, window: &mut Window, cx: &mut App) -> AnyView {
    Tooltip::new(url.to_string()).build(window, cx)
}

#[cfg(test)]
mod tests {
    use super::as_markdown;
    use crate::viewed::escaped_for_view;

    #[test]
    fn prose_the_check_shows_as_typed_is_drawn_as_typed_and_markdown_keeps_its_rule() {
        for markdown in ["a    b", "*a*    b", "1  2\n\n    code"] {
            assert_eq!(
                as_markdown(markdown, &escaped_for_view(markdown)),
                Some(escaped_for_view(markdown)),
                "{markdown:?}"
            );
        }
        let tangled = "a$b    c ".repeat(20);
        assert_eq!(as_markdown(&tangled, &escaped_for_view(&tangled)), None);
    }
}
