//! Markdown set in a voice: a session's, the learner's, or a grade's reason, with links
//! that only open web addresses.

use std::cell::RefCell;
use std::rc::Rc;

use std::sync::Arc;

use gpui_kit::base::text::{MarkdownExtensions, MarkdownPlugin, TextViewState};
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::*;

use gpui_kit::component::tooltip::Tooltip;

use crate::markdown::{is_plain, typed_views};
use crate::model;
use crate::theme::{Ground, MONO, SANS, SERIF};
use crate::viewed;

use super::Frame;
use super::asides::with_callouts;
use super::figures::{code_in_prose, prose_highlighter};
use super::formulas::{DisplayFormula, InlineFormula};

/// How a piece of prose reads: its type, size, ink, the fill behind its inline code, and
/// the ground it sits on.
#[derive(Clone, Copy)]
pub struct Voice {
    pub family: &'static str,
    pub size: f32,
    pub line: f32,
    pub ink: Hsla,
    pub code: Hsla,
    pub ground: Ground,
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
            ground: Ground::Page,
        }
    }

    pub(super) fn learner(frame: &Frame) -> Voice {
        Voice {
            family: SANS,
            size: 15.5,
            line: 1.55,
            ink: frame.palette.ink,
            code: frame.palette.raised,
            ground: Ground::Page,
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
    (!viewed::shows_as_typed(text, given)).then(|| given.to_string())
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
    /// What the view was given, and whether it may parse it while the window waits.
    Markdown(SharedString, bool),
    /// Words as typed, as `typed_views` gives them, each with the same.
    Typed(Rc<Vec<(SharedString, bool)>>),
}

impl Look {
    fn typed(text: &str) -> Look {
        let views = typed_views(text).into_iter().map(|given| {
            let waited = viewed::check_for(&given) == viewed::Check::Waiting;
            (SharedString::from(given), waited)
        });
        Look::Typed(Rc::new(views.collect()))
    }
}

impl Default for Look {
    fn default() -> Look {
        Look::Markdown(SharedString::default(), true)
    }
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
        Some(given) => {
            let waited = viewed::check_for(&given) == viewed::Check::Waiting;
            Look::Markdown(SharedString::from(given), waited)
        }
        None => Look::typed(text),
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
fn parsed_away(
    key: String,
    text: SharedString,
    window: &mut Window,
    cx: &mut App,
) -> (TextView, bool) {
    let away = window.use_keyed_state(SharedString::from(key), cx, |_, cx| ParsedAway {
        view: cx.new(|cx| TextViewState::markdown("", cx)),
        handed: SharedString::default(),
    });
    let view = away.read(cx).view.clone();
    let landed = view.read(cx).rendered_text().source() == text.as_str();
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
    (TextView::new(&view), landed)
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
        let look = shown(&id, &text, typed, window, cx);
        let column = div()
            .w_full()
            .font_family(voice.family)
            .text_size(px(voice.size))
            .line_height(relative(voice.line))
            .text_color(voice.ink);
        match look {
            Look::Typed(views) => {
                column.children(views_as_typed(&id, &views, voice, &frame, window, cx))
            }
            Look::Markdown(given, waited) => {
                let (view, landed) = view(&id, given, waited, window, cx);
                let view = dressed(view, &id, voice, &frame);
                if landed {
                    return column.child(view);
                }
                // The words stay as typed until the view has parsed what replaces them, and
                // the view, out of sight, holds the parser options it parses with.
                let Look::Typed(views) = Look::typed(&text) else {
                    return column.child(view);
                };
                column
                    .children(views_as_typed(&id, &views, voice, &frame, window, cx))
                    .child(div().h(px(0.)).overflow_hidden().child(view))
            }
        }
    }
}

/// The views of words as typed, each keyed apart from the view of the Markdown that may
/// replace them.
fn views_as_typed(
    id: &str,
    views: &[(SharedString, bool)],
    voice: Voice,
    frame: &Frame,
    window: &mut Window,
    cx: &mut App,
) -> Vec<TextView> {
    views
        .iter()
        .enumerate()
        .map(|(at, (given, waited))| {
            let key = format!("{id}/typed/{at}");
            let (view, _) = view(&key, given.clone(), *waited, window, cx);
            as_typed(view, voice, frame)
        })
        .collect()
}

/// A view of `given`, parsed while the window waits when `waited` says it may be, and
/// otherwise away from it, with whether what it shows is `given` parsed.
fn view(
    key: &str,
    given: SharedString,
    waited: bool,
    window: &mut Window,
    cx: &mut App,
) -> (TextView, bool) {
    if waited {
        (
            TextView::markdown(SharedString::from(key.to_string()), given),
            true,
        )
    } else {
        parsed_away(format!("{key}/away"), given, window, cx)
    }
}

/// `view` of words as typed, selectable, in `voice`: the code block that holds them reads
/// as the words around it, and wraps.
fn as_typed(view: TextView, voice: Voice, frame: &Frame) -> TextView {
    let block = StyleRefinement::default()
        .p(px(0.))
        .border_0()
        .bg(transparent_black())
        .font_family(voice.family)
        .text_size(px(voice.size))
        .line_height(relative(voice.line))
        .whitespace_normal()
        // The sans face's ligatures would draw `-->` as one arrow.
        .font_features(FontFeatures(Arc::new(vec![
            ("liga".into(), 0),
            ("calt".into(), 0),
        ])));
    let style = TextViewStyle::default()
        .with_foreground(voice.ink)
        .with_selection(frame.palette.selection_on(voice.ground))
        .with_paragraph_gap(rems(0.))
        .with_code_block(block)
        .with_dark(voice.ground.is_dark(frame.dark));
    read_with(view.selectable(true).style(style), Reading::new())
}

/// What a view reads Markdown with: the extensions it parses with, built whole, and the
/// names of the plugins among them. A view takes them once, in `read_with`. A view's own
/// `plugin` adds to the extensions it holds and its `markdown_extensions` replaces them,
/// so plugins given to a view before its extensions are lost; nothing here gives a view
/// either.
struct Reading {
    extensions: MarkdownExtensions,
    plugins: Vec<String>,
}

impl Reading {
    /// Reading that refuses raw HTML, which shows as the text it is written as.
    fn new() -> Reading {
        Reading {
            extensions: MarkdownExtensions::default().raw_html(false),
            plugins: Vec::new(),
        }
    }

    fn plugin<P: MarkdownPlugin>(self, plugin: P) -> Reading {
        let mut plugins = self.plugins;
        plugins.push(plugin.name().to_string());
        Reading {
            extensions: self.extensions.plugin(plugin),
            plugins,
        }
    }

    fn callouts(self, dark_ground: bool) -> Reading {
        Reading {
            extensions: with_callouts(self.extensions, dark_ground),
            ..self
        }
    }
}

/// What a session's prose reads with: callouts, and formulas in a line and on their own.
fn prose_reading(id: &str, voice: Voice, dark_ground: bool) -> Reading {
    Reading::new()
        .callouts(dark_ground)
        .plugin(InlineFormula)
        .plugin(DisplayFormula {
            prose: SharedString::from(id.to_string()),
            size: voice.size,
            ink: voice.ink,
        })
}

/// `view` reading Markdown with `reading`, and refusing what prose may not do: no picture
/// loads, and only a web address is a link, with where it leads shown before it is
/// followed. A session's `<img>` would draw an address of its own choosing;
/// `escaped_for_view` leaves no picture in prose, nor does a fence.
fn read_with(view: TextView, reading: Reading) -> TextView {
    view.markdown_extensions(reading.extensions)
        .image_source(|_| ImageSource::Custom(Arc::new(|_, _| Some(Err(no_picture())))))
        .link(|link, _| model::web_link(&link.url).then(|| link.clone()))
        .link_tooltip(|url, window, cx| web_tooltip(url, window, cx))
        .on_link_click(|url, _, _, cx| open_web(url, cx))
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
    let on_room = voice.ground == Ground::Room;
    let dark_ground = voice.ground.is_dark(frame.dark);
    let style = TextViewStyle::default()
        .with_foreground(voice.ink)
        .with_muted_foreground(if on_room {
            p.room.ground_muted
        } else {
            p.muted
        })
        .with_link(if on_room { p.room.accent } else { p.accent })
        .with_selection(p.selection_on(voice.ground))
        .with_code_background(voice.code)
        .with_border(if on_room { p.room.ground_rule } else { p.rule })
        .with_inline_code(HighlightStyle::default())
        .with_paragraph_gap(rems(0.7))
        .with_dark(dark_ground);
    let view = view
        .selectable(true)
        .style(code_in_prose(style))
        .shared_code_block_highlighter(prose_highlighter(dark_ground, p.syntax_on(voice.ground)))
        .inline_code_style(inline);
    read_with(view, prose_reading(id, voice, dark_ground))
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
    use super::{InlineFormula, MarkdownPlugin, Reading, Voice, as_markdown, prose_reading};
    use crate::theme::{Ground, SERIF};
    use crate::viewed::escaped_for_view;
    use gpui_kit::Hsla;

    #[test]
    fn prose_reads_formulas_and_words_as_typed_read_nothing() {
        let voice = Voice {
            family: SERIF,
            size: 17.5,
            line: 1.55,
            ink: Hsla::default(),
            code: Hsla::default(),
            ground: Ground::Page,
        };
        let display = super::DisplayFormula {
            prose: "m1".into(),
            size: voice.size,
            ink: voice.ink,
        };
        assert_eq!(
            prose_reading("m1", voice, false).plugins,
            [InlineFormula.name(), display.name()]
        );
        assert!(Reading::new().plugins.is_empty());
    }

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
