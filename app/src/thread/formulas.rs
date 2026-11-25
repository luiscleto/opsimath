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

use super::Frame;
use super::figures::{CopyButton, FIGURE, Figure, code_figure};
use super::prose::Voice;

/// A formula's size beside the text around it. One in a sentence matches the text's
/// capitals; one on its own line is a little larger, as display math is.
const INLINE_SCALE: f32 = 1.;
const DISPLAY_SCALE: f32 = 1.15;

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
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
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
        // Each size is a picture of its own; half pixels keep a resize from making hundreds.
        let size = (size * 2.).floor() / 2.;
        let Some(drawn) = drawn(&formula, true, size, voice.ink, window.scale_factor()) else {
            return source();
        };
        let width = px(drawn.width).max(look.narrowest).min(look.widest);
        // At its floor and still too wide, it sits on a figure's ground and fades at the
        // right edge, as code that scrolls does, so the cut shows there is more.
        let scrolls = px(drawn.width) > look.widest;
        div()
            .group(FIGURE)
            .relative()
            .w(width)
            .flex_none()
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
            .child(div().absolute().top_0().right_0().child(CopyButton {
                id: SharedString::from(format!("{id}-copy")),
                text: formula.trim().to_string().into(),
                ground: look.code,
                ink: look.ink,
                hover: look.rule,
            }))
            .into_any_element()
    }
}

/// Claims `$…$` in a session's prose, as `math::escape_stray_dollars` leaves it, and draws
/// it on the line's baseline. A span whose formula does not parse stays the text it was.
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
        let formula = math::drawn_inline(source)?;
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
        _: &mut App,
    ) -> Option<InlineElement> {
        let formula = node.data::<String>()?;
        let size = f32::from(context.font_size()) * INLINE_SCALE;
        let ink = context.text_style().color;
        let drawn = drawn(formula, false, size, ink, window.scale_factor())?;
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
    static DRAWN: RefCell<HashMap<Key, Option<Drawn>>> = RefCell::new(HashMap::new());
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

fn drawn(formula: &str, display: bool, size: f32, ink: Hsla, scale: f32) -> Option<Drawn> {
    let Rgba { r, g, b, a } = ink.into();
    let key = (
        formula.to_string(),
        display,
        size.to_bits(),
        [r.to_bits(), g.to_bits(), b.to_bits(), a.to_bits()],
        scale.to_bits(),
    );
    if let Some(kept) = DRAWN.with(|all| all.borrow().get(&key).cloned()) {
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
    DRAWN.with(|all| {
        let mut all = all.borrow_mut();
        if all.len() > KEPT {
            all.clear();
        }
        all.insert(key, made.clone());
    });
    made
}
