//! Markdown set in a voice: a session's, the learner's, or a grade's reason, with links
//! that only open web addresses.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::text::{MarkdownExtensions, TextViewState};
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::*;

use gpui_kit::component::tooltip::Tooltip;

use crate::files;
use crate::markdown::{is_plain, plain_as_markdown};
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
/// read as the text they are.
pub fn prose(id: &str, text: String, voice: Voice, frame: &Frame) -> AnyElement {
    Prose {
        id: id.to_string(),
        text,
        voice,
        frame: frame.clone(),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct Prose {
    id: String,
    text: String,
    voice: Voice,
    frame: Frame,
}

thread_local! {
    static AWAY: RefCell<viewed::Away> = RefCell::default();
}

/// What the view is given for `text`, and whether that is final: words already as typed as
/// they are, and other prose checked while the window waits when `viewed` says it may be
/// and it settles soon, otherwise checked away from it and shown as typed until then.
fn given(text: &str, cx: &mut App) -> (String, bool) {
    if is_plain(text) {
        return (text.to_string(), true);
    }
    if let Some(kept) = viewed::kept(text) {
        return (kept.to_string(), true);
    }
    match viewed::check_for(text) {
        viewed::Check::AsTyped => return (plain_as_markdown(text), true),
        viewed::Check::Waiting if !AWAY.with(|away| away.borrow().is_slow(text)) => {
            if let Some(given) = viewed::waited(text) {
                return (given.to_string(), true);
            }
            AWAY.with(|away| away.borrow_mut().slowed(text));
        }
        _ => {}
    }
    want(text, cx);
    (plain_as_markdown(text), false)
}

/// Asks for `text` to be checked away from the window.
fn want(text: &str, cx: &mut App) {
    if AWAY.with(|away| away.borrow_mut().want(text)) {
        cx.defer(start_check);
    }
}

/// What a piece of prose last gave the view: its text, the pieces of what the view was
/// given for it, each with whether the view may parse it while the window waits, and
/// whether they are final or wait for a check away from the window.
#[derive(Default)]
struct Shown {
    text: String,
    pieces: Rc<Vec<(SharedString, bool)>>,
    settled: bool,
}

/// The pieces the view is given for `text`, worked out again only when the text changes
/// or the check away from the window it waits for is done: working them out takes time
/// that grows with the text, and prose is drawn on nearly every frame.
fn shown(id: &str, text: &str, window: &mut Window, cx: &mut App) -> Rc<Vec<(SharedString, bool)>> {
    let shown = window.use_keyed_state(SharedString::from(format!("{id}/shown")), cx, |_, _| {
        Shown::default()
    });
    let last = shown.read(cx);
    if last.text == text && last.settled {
        return last.pieces.clone();
    }
    if last.text == text && viewed::kept(text).is_none() {
        let pieces = last.pieces.clone();
        want(text, cx);
        return pieces;
    }
    let (given, settled) = given(text, cx);
    let pieces: Rc<Vec<_>> = Rc::new(
        viewed::pieces(&given)
            .into_iter()
            .map(|piece| (SharedString::from(piece.text), piece.waited))
            .collect(),
    );
    shown.update(cx, |shown, _| {
        *shown = Shown {
            text: text.to_string(),
            pieces: pieces.clone(),
            settled,
        }
    });
    pieces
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
        } = self;
        // Prose is drawn on nearly every frame, and a frame that draws no picture or
        // formula lets go of those kept.
        files::end_frame_once_drawn(window, cx);
        formulas::end_frame_once_drawn(window, cx);
        let pieces = shown(&id, &text, window, cx);
        let mut column = div()
            .w_full()
            .font_family(voice.family)
            .text_size(px(voice.size))
            .line_height(relative(voice.line))
            .text_color(voice.ink);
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
