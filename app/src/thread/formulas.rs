//! Formulas a session wrote, typeset in the text's ink: one on its own line as a figure
//! that fits its column, with Copy, and one in a sentence on the line's baseline. A formula
//! that does not parse shows its source.

use std::cell::RefCell;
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
use crate::picture::Kept;
use crate::theme::SANS;

use super::Frame;
use super::figures::{COPY_WIDTH, CopyButton, Figure, code_figure};
use super::prose::Voice;

/// A formula's size beside the text around it. One in a sentence matches the text's
/// capitals; one on its own line is a little larger, as display math is.
const INLINE_SCALE: f32 = 1.;
const DISPLAY_SCALE: f32 = 1.15;

/// The most device pixels to a logical one a formula on its own line inside prose is
/// claimed for.
const MOST_SCALE: f32 = 4.;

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
        end_frame_once_drawn(window, cx);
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
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(look.label)
                    .child(CopyButton {
                        id: SharedString::from(format!("{id}-copy")),
                        text: formula.trim().to_string().into(),
                        ground: look.code,
                        ink: look.ink,
                        hover: look.rule,
                        on: look.ground,
                    }),
            )
            .into_any_element()
    }
}

/// Claims a formula on lines of its own inside prose, as in a callout or an opened hint,
/// between `$$` lines or in a `math` fence, and draws it centred in `ink` at the display
/// size for `size`. One wider than the prose scrolls sideways. One that does not parse, or
/// that would not fit one texture at `MOST_SCALE`, stays a code block of its source.
/// Selecting and copying it gives its source.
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
        let laid = math::lay_out(formula, true)?;
        if !math::fits(&laid, self.size * DISPLAY_SCALE, MOST_SCALE) {
            return None;
        }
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

/// How many layouts and pictures stay kept once a frame uses fewer.
const KEPT: usize = 400;

thread_local! {
    static LAID: RefCell<Kept<(String, bool), Laying>> = RefCell::new(Kept::new(KEPT, u64::MAX));
    static DRAWN: RefCell<Kept<Key, Option<Drawn>>> = RefCell::new(Kept::new(KEPT, u64::MAX));
}

// Each frame draws every formula again; laying out and rasterising once per look keeps
// that to a lookup.
fn laid(formula: &str, display: bool) -> Option<Rc<Laid>> {
    let key = (formula.to_string(), display);
    LAID.with(|all| {
        let mut all = all.borrow_mut();
        if let Some(kept) = all.get(&key) {
            return kept;
        }
        let laid = math::lay_out(formula, display).map(Rc::new);
        all.keep(key, laid.clone(), 1);
        laid
    })
}

/// A formula's picture at a size, ink and scale, made once and kept while it is drawn.
fn drawn(
    formula: &str,
    display: bool,
    size: f32,
    ink: Hsla,
    window: &mut Window,
    cx: &mut App,
) -> Option<Drawn> {
    end_frame_once_drawn(window, cx);
    let scale = window.scale_factor();
    let Rgba { r, g, b, a } = ink.into();
    let key = (
        formula.to_string(),
        display,
        size.to_bits(),
        [r.to_bits(), g.to_bits(), b.to_bits(), a.to_bits()],
        scale.to_bits(),
    );
    if let Some(kept) = DRAWN.with(|all| all.borrow_mut().get(&key)) {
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
    DRAWN.with(|all| all.borrow_mut().keep(key, made.clone(), 1));
    made
}

/// Once the frame being drawn is done, lets go of the layouts and pictures no recent frame
/// used, or of all when it used none, and takes each picture let go out of GPUI's store
/// and the window's textures: GPUI keeps each picture an `img` has drawn, and its texture,
/// until told to let it go. The window's root calls this on every frame, so a frame with
/// no formula is seen too.
pub fn end_frame_once_drawn(window: &mut Window, cx: &mut App) {
    if !DRAWN.with(|all| all.borrow_mut().frame_needs_ending()) {
        return;
    }
    window.defer(cx, |window, cx| {
        LAID.with(|all| all.borrow_mut().end_frame());
        let gone = DRAWN.with(|all| all.borrow_mut().end_frame());
        for image in gone.into_iter().flatten().map(|drawn| drawn.image) {
            if let Some(render) = image.clone().get_render_image(window, cx) {
                cx.drop_image(render, Some(window));
            }
            image.remove_asset(cx);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::DisplayFormula;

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
}
