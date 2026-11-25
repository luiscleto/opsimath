//! Formulas a session wrote, typeset in the text's ink: one on its own line as a figure
//! that fits its column, with Copy, and one in a sentence on the line's baseline. A formula
//! that does not parse shows its source.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    markdown_ast,
};
use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::markdown::Part;
use crate::math::{self, Laid};
use crate::theme::SANS;

use super::Frame;
use super::figures::{COPY_WIDTH, CopyButton, FIGURE, Figure, code_figure};
use super::prose::Voice;

/// A formula's size beside the text around it. One in a sentence matches the text's
/// capitals; one on its own line is a little larger, as display math is.
const INLINE_SCALE: f32 = 1.;
const DISPLAY_SCALE: f32 = 1.15;

/// How tall the Copy button over a formula is, with the gap under it: its 14 px line and
/// its padding.
const COPY_HEIGHT: f32 = 24.;

/// A session's formula on its own line in the thread, centred in the column.
pub(super) fn formula_row(id: &str, formula: &str, frame: &Frame) -> AnyElement {
    h_flex()
        .w(frame.wide)
        .justify_center()
        .my(px(12.))
        .child(formula_figure(
            id,
            formula,
            Voice::session(frame),
            Figure::thread(frame),
            frame,
        ))
        .into_any_element()
}

/// A formula on its own line, in the voice's ink, centred in a box as wide as the figure's
/// narrowest. One wider than that may run to the figure's widest; past it, it sets smaller
/// down to a floor, and past the floor it scrolls sideways on a figure's ground. One that does not parse is a
/// code figure of its source.
pub fn formula_figure(
    id: &str,
    formula: &str,
    voice: Voice,
    look: Figure,
    frame: &Frame,
) -> AnyElement {
    FormulaFigure {
        id: id.to_string(),
        formula: formula.to_string(),
        voice,
        look,
        frame: frame.clone(),
    }
    .into_any_element()
}

#[derive(IntoElement)]
struct FormulaFigure {
    id: String,
    formula: String,
    voice: Voice,
    look: Figure,
    frame: Frame,
}

impl RenderOnce for FormulaFigure {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let FormulaFigure {
            id,
            formula,
            voice,
            look,
            frame,
        } = self;
        let source = || {
            let part = Part {
                label: "math".into(),
                code: formula.clone(),
            };
            code_figure(&id, &[part], look, &frame)
        };
        let Some(laid) = laid(&formula, true) else {
            return source();
        };
        let room = f32::from(look.widest);
        let size = math::fitted_size(laid.width, voice.size * DISPLAY_SCALE, room);
        let Some(drawn) = drawn(&formula, true, size, voice.ink, window, cx) else {
            return source();
        };
        let width = px(drawn.width).max(look.narrowest).min(look.widest);
        // At its floor and still too wide, it sits on a figure's ground and fades at the
        // right edge, as code that scrolls does, so the cut shows there is more.
        let scrolls = px(drawn.width) > look.widest;
        let above = math::room_above(drawn.width, f32::from(width), (COPY_WIDTH, COPY_HEIGHT));
        div()
            .group(FIGURE)
            .relative()
            .w(width)
            .flex_none()
            .pt(px(above))
            .when(scrolls, |el| {
                el.rounded(px(9.)).overflow_hidden().bg(look.code)
            })
            .child(
                div()
                    .id(SharedString::from(format!("{id}-formula")))
                    .w_full()
                    .flex()
                    .overflow_x_scroll()
                    .child(
                        div()
                            .flex_none()
                            .min_w(relative(1.))
                            .flex()
                            .justify_center()
                            .when(scrolls, |el| el.px(px(16.)).py(px(10.)))
                            .child(
                                img(drawn.image)
                                    .flex_none()
                                    .w(px(drawn.width))
                                    .h(px(drawn.height)),
                            ),
                    ),
            )
            .when(scrolls, |el| {
                el.child(div().absolute().top_0().right_0().bottom_0().w(px(48.)).bg(
                    linear_gradient(
                        90.,
                        linear_color_stop(look.code.opacity(0.), 0.),
                        linear_color_stop(look.code, 1.),
                    ),
                ))
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .font_family(SANS)
                    .text_size(px(11.5))
                    .line_height(px(14.))
                    .child(CopyButton {
                        id: SharedString::from(format!("{id}-copy")),
                        text: formula.trim().to_string().into(),
                        ground: look.code,
                        ink: look.ink,
                        hover: look.rule,
                    }),
            )
            .into_any_element()
    }
}

/// Claims a formula on lines of its own inside prose, as in a callout or an opened hint,
/// between `$$` lines or in a `math` fence, and draws it centred in `ink` at the display
/// size for `size`. One wider than the prose scrolls sideways. One that does not parse
/// stays a code block of its source. Selecting and copying it gives its source.
#[derive(Clone)]
pub struct DisplayFormula {
    /// The prose's own id, which names each formula in it apart from every other in the
    /// window.
    pub prose: SharedString,
    pub size: f32,
    pub ink: Hsla,
}

impl DisplayFormula {
    /// The id of the formula at byte `at` of the prose.
    fn element_id(&self, at: usize) -> SharedString {
        format!("{}-formula-{at}", self.prose).into()
    }
}

impl MarkdownPlugin for DisplayFormula {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        "display-formula"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let formula = match node {
            markdown_ast::Node::Math(math) => &math.value,
            markdown_ast::Node::Code(code) if code.lang.as_deref() == Some("math") => &code.value,
            _ => return None,
        };
        math::lay_out(formula, true)?;
        let source = cx.node_source(node).unwrap_or(formula);
        Some(
            MarkdownNode::new("display-formula", formula.clone())
                .text(source)
                .markdown(source)
                .accessibility_label(formula.clone()),
        )
    }

    fn render(&self, node: &MarkdownNode, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let at = node.source_range().map_or(0, |range| range.start);
        let drawn = node.data::<String>().and_then(|formula| {
            drawn(
                formula,
                true,
                self.size * DISPLAY_SCALE,
                self.ink,
                window,
                cx,
            )
        });
        let Some(drawn) = drawn else {
            return div().child(node.as_text().to_string()).into_any_element();
        };
        div()
            .id(self.element_id(at))
            .w_full()
            .my(px(4.))
            .flex()
            .overflow_x_scroll()
            .child(
                div()
                    .flex_none()
                    .min_w(relative(1.))
                    .flex()
                    .justify_center()
                    .child(
                        img(drawn.image)
                            .flex_none()
                            .w(px(drawn.width))
                            .h(px(drawn.height)),
                    ),
            )
            .into_any_element()
    }
}

/// Claims `$…$` in a session's prose, as `viewed::escaped_for_view` leaves it, when it
/// passes `math::formula_at`, and draws it on the line's baseline.
/// Selecting and copying it gives its source, dollars included.
pub struct InlineFormula;

impl MarkdownPlugin for InlineFormula {
    fn name(&self) -> &str {
        "formula"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::InlineMath(_) = node else {
            return None;
        };
        let source = cx.node_source(node)?;
        let position = node.position()?;
        let formula = math::formula_at(cx.source(), position.start.offset, position.end.offset)?;
        Some(
            MarkdownNode::new("formula", formula.to_string())
                .text(source)
                .markdown(source)
                .accessibility_label(formula),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        context: &InlineRenderContext,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let formula = node.data::<String>()?;
        let size = f32::from(context.font_size()) * INLINE_SCALE;
        let ink = context.text_style().color;
        let drawn = drawn(formula, false, size, ink, window, cx)?;
        // The picture's padding guards the glyphs' edges, not the space beside them.
        let picture = img(drawn.image)
            .w(px(drawn.width))
            .h(px(drawn.height))
            .mx(px(-math::PAD));
        Some(InlineElement::new(picture).with_baseline(px(drawn.baseline)))
    }
}

/// A formula's picture, ready to draw.
#[derive(Clone)]
struct Drawn {
    image: Arc<Image>,
    width: f32,
    height: f32,
    baseline: f32,
}

/// What `drawn` keeps a picture by: the formula, whether on its own line, and the bits of
/// its size, ink and scale.
type Key = (String, bool, u32, [u32; 4], u32);

/// A formula's layout, none when it does not parse.
type Laying = Option<Rc<Laid>>;

/// How many pictures stay kept before all are let go.
const KEPT: usize = 400;

thread_local! {
    static LAID: RefCell<HashMap<(String, bool), Laying>> = RefCell::new(HashMap::new());
    static DRAWN: RefCell<Kept> = RefCell::new(Kept::default());
}

/// Formula pictures by what drew them, at most `KEPT` of them. Past that all go at once, and
/// `keep` hands back the pictures it let go: GPUI keeps each picture an `img` has drawn, and
/// its texture, until told to let it go too.
#[derive(Default)]
struct Kept {
    all: HashMap<Key, Option<Drawn>>,
}

impl Kept {
    fn get(&self, key: &Key) -> Option<Option<Drawn>> {
        self.all.get(key).cloned()
    }

    fn keep(&mut self, key: Key, made: Option<Drawn>) -> Vec<Arc<Image>> {
        let gone = if self.all.len() >= KEPT && !self.all.contains_key(&key) {
            self.all
                .drain()
                .filter_map(|(_, drawn)| drawn.map(|drawn| drawn.image))
                .collect()
        } else {
            Vec::new()
        };
        self.all.insert(key, made);
        gone
    }
}

// Each frame draws every formula again; laying out and rasterising once per look keeps
// that to a lookup.
fn laid(formula: &str, display: bool) -> Option<Rc<Laid>> {
    LAID.with(|all| {
        let mut all = all.borrow_mut();
        if all.len() > KEPT {
            all.clear();
        }
        all.entry((formula.to_string(), display))
            .or_insert_with(|| math::lay_out(formula, display).map(Rc::new))
            .clone()
    })
}

/// A formula's picture at a size, ink and scale, made once and kept. Pictures let go are
/// taken out of GPUI's store and the window's textures.
fn drawn(
    formula: &str,
    display: bool,
    size: f32,
    ink: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Option<Drawn> {
    let scale = window.scale_factor();
    let Rgba { r, g, b, a } = ink.into();
    let key = (
        formula.to_string(),
        display,
        size.to_bits(),
        [r.to_bits(), g.to_bits(), b.to_bits(), a.to_bits()],
        scale.to_bits(),
    );
    if let Some(kept) = DRAWN.with(|all| all.borrow().get(&key)) {
        return kept;
    }
    let made = laid(formula, display)
        .and_then(|laid| math::typeset(&laid, size, [r, g, b, a], scale))
        .map(|typeset| Drawn {
            image: Arc::new(Image::from_bytes(ImageFormat::Png, typeset.png)),
            width: typeset.width,
            height: typeset.height,
            baseline: typeset.baseline,
        });
    let gone = DRAWN.with(|all| all.borrow_mut().keep(key, made.clone()));
    for image in gone {
        if let Some(render) = image.clone().get_render_image(window, cx) {
            cx.drop_image(render, Some(window));
        }
        image.remove_asset(cx);
    }
    made
}

#[cfg(test)]
mod tests {
    use super::{DisplayFormula, Drawn, KEPT, Kept};
    use gpui_kit::{Image, ImageFormat};
    use std::sync::Arc;

    fn picture(byte: u8) -> Option<Drawn> {
        Some(Drawn {
            image: Arc::new(Image::from_bytes(ImageFormat::Png, vec![byte])),
            width: 1.,
            height: 1.,
            baseline: 1.,
        })
    }

    #[test]
    fn a_formula_on_its_own_line_is_named_by_its_prose_and_its_place() {
        let one = DisplayFormula {
            prose: "m4-0".into(),
            size: 17.,
            ink: gpui_kit::black(),
        };
        let other = DisplayFormula {
            prose: "m9-2".into(),
            ..one.clone()
        };
        assert_ne!(one.element_id(0), other.element_id(0));
        assert_ne!(one.element_id(0), one.element_id(12));
    }

    #[test]
    fn pictures_let_go_are_handed_back_to_be_freed() {
        let mut kept = Kept::default();
        let key = |at: usize| (format!("x_{at}"), true, 0, [0; 4], 0);
        for at in 0..KEPT {
            assert!(kept.keep(key(at), picture(at as u8)).is_empty());
        }
        assert!(
            kept.keep(key(0), picture(0)).is_empty(),
            "the same one again"
        );
        let gone = kept.keep(key(KEPT), None);
        assert_eq!(gone.len(), KEPT, "every picture kept goes, to be freed");
        assert!(kept.get(&key(KEPT)).is_some());
        assert!(kept.get(&key(0)).is_none());
    }
}
