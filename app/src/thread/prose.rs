//! Markdown set in a voice: a session's, the learner's, or a grade's reason, with links
//! that only open web addresses.

use std::sync::Arc;

use gpui_kit::base::text::MarkdownExtensions;
use gpui_kit::base::{TextView, TextViewStyle};
use gpui_kit::*;

use gpui_kit::component::tooltip::Tooltip;

use crate::markdown::plain_as_markdown;
use crate::model;
use crate::theme::{MONO, SANS, SERIF};
use crate::viewed;

use super::Frame;
use super::asides::with_callouts;
use super::figures::{code_in_prose, prose_highlighter};
use super::formulas::{DisplayFormula, InlineFormula};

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

/// Prose checked by `viewed::escaped_for_view` away from the window, for prose too long to
/// check while it waits.
enum Checking {}

impl Asset for Checking {
    type Source = String;
    type Output = Arc<str>;

    fn load(text: String, _: &mut App) -> impl Future<Output = Arc<str>> + Send + 'static {
        // Runs on GPUI's background threads, which take a future that holds no `App`.
        let check = move || viewed::escaped_for_view(&text).into();
        async move { check() }
    }
}

/// What the view is given for `text`: checked while the window waits when it is short or
/// too long to check, otherwise away from it, and shown as typed until that is done.
fn given(text: &str, window: &mut Window, cx: &mut App) -> String {
    let waits = text.len() <= viewed::WAITED_BYTES || text.len() > viewed::MOST_BYTES;
    if waits {
        return viewed::given(text).to_string();
    }
    if let Some(kept) = viewed::kept(text) {
        return kept.to_string();
    }
    let source = text.to_string();
    match window.use_asset::<Checking>(&source, cx) {
        Some(checked) => {
            cx.remove_asset::<Checking>(&source);
            viewed::keep(text, &checked).to_string()
        }
        None => plain_as_markdown(text),
    }
}

impl RenderOnce for Prose {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Prose {
            id,
            text,
            voice,
            frame,
        } = self;
        let text = given(&text, window, cx);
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
        div()
            .w_full()
            .font_family(voice.family)
            .text_size(px(voice.size))
            .line_height(relative(voice.line))
            .text_color(voice.ink)
            .child(
                TextView::markdown(SharedString::from(id.to_string()), text)
                    .selectable(true)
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
                    // Anything a session wrote may hold a link: only a web address is one,
                    // with where it leads shown before it is followed.
                    // `escaped_for_view` leaves no picture in prose; should one get past it, it
                    // loads nothing.
                    .image_source(|_| ImageSource::Custom(Arc::new(|_, _| Some(Err(no_picture())))))
                    .link(|link, _| model::web_link(&link.url).then(|| link.clone()))
                    .link_tooltip(|url, window, cx| web_tooltip(url, window, cx))
                    .on_link_click(|url, _, _, cx| open_web(url, cx)),
            )
    }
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
