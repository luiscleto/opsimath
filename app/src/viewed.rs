//! Prose as the text view is given it, checked with the view's own Markdown parser. A
//! picture in a message arrives only as one of its files, and the view would load any
//! address a picture in prose names, so no picture may be left for it to read; and only
//! dollars that pass the formula rule may be left to mark a formula. No GPUI here.

use std::ops::Range;

use markdown::ParseOptions;
use markdown::mdast::Node;

use crate::math;

/// The options gpui-kit's text view parses Markdown with, for prose with raw HTML off.
fn options() -> ParseOptions {
    let mut options = ParseOptions::gfm();
    options.constructs.math_text = true;
    options.constructs.math_flow = true;
    options.constructs.html_flow = false;
    options.constructs.html_text = false;
    options
}

/// The tree the view reads from `text`; none when the parser fails or panics, as it does
/// on some inputs, in which case the view shows the text as it is written.
pub fn tree(text: &str) -> Option<Node> {
    let options = options();
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(text, &options)
    }))
    .ok()?
    .ok()
}

/// Prose as the view is given it. Each picture the parser finds has its `[` escaped, and so
/// has the link around it if there is one, so it reads as the text it is. Each formula in a
/// sentence that fails `math::formula_at` has its opening dollars escaped. One that a `\$`
/// cut short is given two dollars each side, the form the parser reads past a dollar in.
/// A line that is `$$`, a formula and `$$` is set out on three lines, the form the parser
/// takes as a formula on its own. The text is parsed again after each round of changes,
/// and a round changes every picture but only the first formula that fails. When the
/// rounds that the count of dollars and pictures allows are spent, every `$` and every
/// `![` outside code is escaped. Code is never changed.
pub fn escaped_for_view(text: &str) -> String {
    let rounds = 2 * text.matches('$').count() + text.matches("![").count() + 2;
    let mut given = text.to_string();
    for _ in 0..rounds {
        let Some(root) = tree(&given) else {
            return given;
        };
        let mut changes = Changes::default();
        find(&root, &given, None, &mut changes);
        let changes = changes.all;
        if changes.is_empty() {
            return given;
        }
        given = apply(&given, changes);
    }
    escape_all(&given)
}

/// How many texts `given` keeps before it lets all of them go.
const KEPT: usize = 512;

thread_local! {
    static GIVEN: std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<str>>> =
        std::cell::RefCell::default();
}

/// `escaped_for_view` of `text`, kept, since a row's prose is drawn again on every frame
/// and parsing it is not free.
pub fn given(text: &str) -> std::rc::Rc<str> {
    if let Some(found) = GIVEN.with(|kept| kept.borrow().get(text).cloned()) {
        return found;
    }
    let given: std::rc::Rc<str> = escaped_for_view(text).into();
    GIVEN.with(|kept| {
        let mut kept = kept.borrow_mut();
        if kept.len() >= KEPT {
            kept.clear();
        }
        kept.insert(text.to_string(), given.clone());
    });
    given
}

/// A change to the text: what replaces a range of it.
type Change = (Range<usize>, String);

/// The changes a round makes. Of the formulas in sentences only the first that fails the
/// rule changes in a round: changing it changes how the parser pairs the dollars after it,
/// so each later one is judged afresh once the text is read again.
#[derive(Default)]
struct Changes {
    all: Vec<Change>,
    formula: bool,
}

/// The changes the nodes under `node` need, with the link they are in, if any.
fn find(node: &Node, text: &str, link: Option<usize>, changes: &mut Changes) {
    let range = node
        .position()
        .map(|position| position.start.offset..position.end.offset);
    match (node, range) {
        (Node::Image(_) | Node::ImageReference(_), Some(range)) => {
            if text[range.start..].starts_with("![") {
                escape(range.start + 1, &mut changes.all);
            }
            if let Some(link) = link {
                escape(link, &mut changes.all);
            }
            return;
        }
        (Node::InlineMath(_), Some(range)) => {
            if !changes.formula {
                formula(text, range, changes);
            }
            return;
        }
        (Node::Code(_) | Node::InlineCode(_) | Node::Math(_), _) => return,
        _ => {}
    }
    let link = match node {
        Node::Link(_) | Node::LinkReference(_) => node
            .position()
            .map(|position| position.start.offset)
            .filter(|start| text[*start..].starts_with('[')),
        _ => link,
    };
    for child in node.children().into_iter().flatten() {
        find(child, text, link, changes);
    }
}

/// A backslash before the mark at `at`, once.
fn escape(at: usize, changes: &mut Vec<Change>) {
    if !changes
        .iter()
        .any(|(range, _)| range.start == at && range.is_empty())
    {
        changes.push((at..at, "\\".to_string()));
    }
}

/// What a formula in a sentence the parser found at `range` needs: nothing when it passes
/// the rule; three lines when it is a line of its own between `$$` and `$$`; two dollars
/// each side when a `\$` inside cut it short and the whole passes; otherwise its opening
/// dollars escaped.
fn formula(text: &str, range: Range<usize>, changes: &mut Changes) {
    if math::formula_at(text, range.start, range.end).is_some() {
        return;
    }
    changes.formula = true;
    let source = &text[range.clone()];
    let run = source.bytes().take_while(|b| *b == b'$').count();
    if let Some(block) = on_lines_of_its_own(text, range.clone()) {
        changes.all.push((range, block));
        return;
    }
    if run == 1
        && source[..source.len() - 1].ends_with('\\')
        && let Some(end) = text[range.end..]
            .find('$')
            .map(|at| range.end + at + 1)
            .filter(|end| {
                math::formula_at(&with_two(text, range.start, *end), range.start, end + 2).is_some()
            })
    {
        changes
            .all
            .push((range.start..range.start, "$".to_string()));
        changes.all.push((end..end, "$".to_string()));
        return;
    }
    changes
        .all
        .push((range.start..range.start + run, "\\$".repeat(run)));
}

/// `text` with the formula from `start` to `end` given two dollars each side.
fn with_two(text: &str, start: usize, end: usize) -> String {
    format!("{}${}${}", &text[..start], &text[start..end], &text[end..])
}

/// A formula between `$$` and `$$` that is the only thing on its line, set out on three
/// lines with what opens the line kept in front of each: quote marks as written, and
/// anything else, such as a list item's marker, as spaces.
fn on_lines_of_its_own(text: &str, range: Range<usize>) -> Option<String> {
    let source = &text[range.clone()];
    let inner = source.strip_prefix("$$")?.strip_suffix("$$")?.trim();
    if inner.is_empty() || inner.contains("$$") {
        return None;
    }
    let line_start = text[..range.start].rfind('\n').map_or(0, |at| at + 1);
    let line_end = text[range.end..]
        .find('\n')
        .map_or(text.len(), |at| range.end + at);
    let before = &text[line_start..range.start];
    let after = &text[range.end..line_end];
    let opens_line = before
        .chars()
        .all(|c| c.is_whitespace() || "> -*+.)".contains(c) || c.is_ascii_digit());
    if !opens_line || !after.trim().is_empty() {
        return None;
    }
    let prefix: String = before
        .chars()
        .map(|c| if c == '>' || c == '\t' { c } else { ' ' })
        .collect();
    Some(format!("$$\n{prefix}{inner}\n{prefix}$$"))
}

/// `text` with `changes` made, each at its place in the text as it was.
fn apply(text: &str, mut changes: Vec<Change>) -> String {
    changes.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    let mut out = text.to_string();
    let mut limit = text.len();
    for (range, replacement) in changes {
        if range.end > limit {
            continue;
        }
        out.replace_range(range.clone(), &replacement);
        limit = range.start;
    }
    out
}

/// `text` with every `$` and every `![` outside code escaped: the last resort when the
/// rounds did not settle.
fn escape_all(text: &str) -> String {
    let mut code = Vec::new();
    if let Some(root) = tree(text) {
        code_ranges(&root, &mut code);
    }
    let mut changes = Vec::new();
    for (at, c) in text.char_indices() {
        let in_code = code.iter().any(|range: &Range<usize>| range.contains(&at));
        let mark = c == '$' || (c == '[' && text[..at].ends_with('!'));
        let escaped = text[..at].ends_with('\\');
        if mark && !in_code && !escaped {
            changes.push((at..at, "\\".to_string()));
        }
    }
    apply(text, changes)
}

fn code_ranges(node: &Node, out: &mut Vec<Range<usize>>) {
    match node {
        Node::Code(_) | Node::InlineCode(_) => {
            if let Some(position) = node.position() {
                out.push(position.start.offset..position.end.offset);
            }
        }
        _ => {
            for child in node.children().into_iter().flatten() {
                code_ranges(child, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{escaped_for_view, tree};
    use crate::math::formula_at;
    use markdown::mdast::Node;

    /// Every node of the tree with the text it was read from, depth first.
    fn nodes(node: &Node, out: &mut Vec<Node>) {
        out.push(node.clone());
        if let Some(children) = node.children() {
            for child in children {
                nodes(child, out);
            }
        }
    }

    fn all(text: &str) -> Vec<Node> {
        let mut out = Vec::new();
        nodes(&tree(text).expect("the view's parser reads it"), &mut out);
        out
    }

    fn span(node: &Node) -> (usize, usize) {
        let position = node.position().expect("a parsed node has a position");
        (position.start.offset, position.end.offset)
    }

    /// The formulas the view draws in a sentence, as their LaTeX.
    fn formulas(given: &str) -> Vec<String> {
        all(given)
            .iter()
            .filter_map(|node| match node {
                Node::InlineMath(_) => {
                    let (start, end) = span(node);
                    formula_at(given, start, end).map(str::to_string)
                }
                _ => None,
            })
            .collect()
    }

    fn code(text: &str) -> Vec<String> {
        all(text)
            .iter()
            .filter_map(|node| match node {
                Node::Code(code) => Some(code.value.clone()),
                Node::InlineCode(code) => Some(code.value.clone()),
                _ => None,
            })
            .collect()
    }

    fn addresses(text: &str) -> Vec<String> {
        all(text)
            .iter()
            .filter_map(|node| match node {
                Node::Link(link) => Some(link.url.clone()),
                _ => None,
            })
            .collect()
    }

    fn pictures(text: &str) -> Vec<String> {
        all(text)
            .iter()
            .filter_map(|node| match node {
                Node::Image(image) => Some(image.url.clone()),
                _ => None,
            })
            .collect()
    }

    /// Whether `given` is `written` with backslashes put before some of its ASCII marks,
    /// each of which the reader shows as the mark alone.
    fn only_escapes_added(written: &str, given: &str) -> bool {
        let mut written = written.chars().peekable();
        let mut given = given.chars().peekable();
        while let Some(c) = given.next() {
            if written.peek() == Some(&c) {
                written.next();
                continue;
            }
            let escapes = c == '\\'
                && given.peek().is_some_and(|next| {
                    next.is_ascii_punctuation() && written.peek() == Some(next)
                });
            if !escapes {
                return false;
            }
        }
        written.next().is_none()
    }

    /// What must hold of anything handed to the view: it holds no picture, every formula
    /// in a sentence passes the rule, code and link addresses are as written, and the
    /// learner reads the text as written.
    fn holds(written: &str) -> String {
        let given = escaped_for_view(written);
        for node in all(&given) {
            match &node {
                Node::Image(_) | Node::ImageReference(_) => {
                    panic!("{written:?} still holds a picture: {given:?}")
                }
                Node::InlineMath(_) => {
                    let (start, end) = span(&node);
                    assert!(
                        formula_at(&given, start, end).is_some(),
                        "{written:?} gives a formula that fails the rule: {given:?}"
                    );
                }
                _ => {}
            }
        }
        let mut kept = code(&given);
        for written_code in code(written) {
            let found = kept.iter().position(|code| *code == written_code);
            assert!(
                found.map(|at| kept.remove(at)).is_some(),
                "code is never changed: {written_code:?} in {given:?}"
            );
        }
        let pictured = pictures(written);
        for address in addresses(&given) {
            assert!(
                !pictured.contains(&address) || addresses(written).contains(&address),
                "{written:?} links to a picture's address, {address:?}: {given:?}"
            );
        }
        assert!(
            only_escapes_added(written, &given),
            "{written:?} reads otherwise: {given:?}"
        );
        given
    }

    const SVG: &str =
        "data:image/svg+xml;base64,PHN2Zz48aW1hZ2UgaHJlZj0iL2V0Yy9wYXNzd2QiLz48L3N2Zz4=";

    #[test]
    fn nothing_in_prose_reaches_the_view_as_a_picture() {
        let hostile = [
            format!("Paragraph\n    ```\n![x]({SVG})"),
            format!("Paragraph\n    ~~~\n![x]({SVG})"),
            format!("> ```\n![x]({SVG})"),
            format!("> $$\n![x]({SVG})\n$$"),
            format!("> ~~~\n> code\n![x]({SVG})\n~~~"),
            "[![a](x.png)](https://target.example)".to_string(),
            format!("![a][r]\n\n[r]: {SVG}"),
            format!("See ![x](y.png) here, and ![d]({SVG})."),
            format!("- ![l](y.png)\n  - ![nested](y.png)\n    1. ![deeper]({SVG})"),
            format!("> ![q](y.png)\n> > ![qq]({SVG})"),
            format!("| ![t](y.png) | b |\n|---|---|\n| ![u]({SVG}) | $5 |"),
            "*![em](y.png)* and **![strong](y.png)**".to_string(),
            format!("$![m]({SVG})$ and $x![m](y.png)$"),
            "![a](b.png)![c](d.png) !![e](f.png)".to_string(),
            format!("<img src=\"{SVG}\"> and <b>bold</b>"),
            format!("> [!note]\n> ![in a callout]({SVG})"),
            format!("```hint\n![in a hint]({SVG})\n```\n![after]({SVG})"),
            format!("    ```\n![after indented code]({SVG})"),
            format!("1. a\n\n       ```\n![after]({SVG})"),
            "[link ![inner](x.png) text](https://t.example) and [![b][r]](https://u.example)\n\n[r]: y.png".to_string(),
        ];
        for written in &hostile {
            holds(written);
        }
    }

    #[test]
    fn the_dollars_of_ordinary_prose_read_as_written() {
        for (written, expected) in [
            ("The variable $PATH is set to \"$HOME/bin\".", vec![]),
            ("echo \"$HOME/$USER\"", vec![]),
            ("export PATH=\"$HOME/bin:$PATH\"", vec![]),
            ("Use $foo ($bar).", vec![]),
            ("It costs $5 ($x = 1$).", vec!["x = 1"]),
            ("Set $HOME and run `$PATH`", vec![]),
            ("It costs $5 — run `$HOME/bin` to check.", vec![]),
            ("It costs $5 [see](https://example.com/$x).", vec![]),
            ("| A | B |\n|---|---|\n|$5|$x+1$|", vec!["x+1"]),
            ("A resistor of $R$ ohms and $C$ farads.", vec!["R", "C"]),
            (
                "Ohm: $V = IR$, so $\\theta_t$ follows.",
                vec!["V = IR", "\\theta_t"],
            ),
            ("Over two lines: $a +\nb$ here.", vec!["a +\nb"]),
            ("It costs $5 and the cable $10.", vec![]),
            ("$x$5 and a$x$ and $x$a", vec![]),
            ("a $ b $ c", vec![]),
            ("$a\n\nb$", vec![]),
            ("Use $$E = mc^2$$ inline.", vec![]),
            ("format!(\"${}\", x); and $x$.", vec!["x"]),
            ("An `unclosed $x and $y$", vec!["y"]),
            ("\\$5 and \\$10 stay", vec![]),
        ] {
            let given = holds(written);
            assert_eq!(formulas(&given), expected, "{written:?} gives {given:?}");
        }
    }

    #[test]
    fn the_reviews_cases_in_one_message_read_as_they_do_alone() {
        let written = "The variable $PATH is set to \"$HOME/bin\". Run echo \"$HOME/$USER\". Use $foo ($bar).\n\nIt costs $5 ($x = 1$). Set $HOME and run `$PATH`. It costs $5 — run `$HOME/bin` to check. It costs $5 [see](https://example.com/$x).\n\n| A | B |\n|---|---|\n|$5|$x+1$|\n\nOhm: $V = IR$.";
        let given = holds(written);
        assert_eq!(formulas(&given), ["x = 1", "x+1", "V = IR"], "{given:?}");
        assert_eq!(code(&given), ["$PATH", "$HOME/bin"], "{given:?}");
        assert_eq!(addresses(&given), ["https://example.com/$x"], "{given:?}");
    }

    #[test]
    fn a_formula_needing_a_dollar_inside_is_given_two_on_each_side() {
        let given = escaped_for_view("Cost: $\\text{cost } \\$5$.");
        assert_eq!(given, "Cost: $$\\text{cost } \\$5$$.");
        assert_eq!(formulas(&given), ["\\text{cost } \\$5"]);
        let beside = escaped_for_view("Inside: $\\text{cost } \\$5$, and Ohm: $V = IR$.");
        assert_eq!(formulas(&beside), ["\\text{cost } \\$5", "V = IR"]);
    }

    #[test]
    fn code_keeps_its_dollars_and_marks_in_every_container() {
        for written in [
            "Run `echo $HOME` and ``a ` $b`` first.",
            "Escaped \\$5 and \\$10.",
            "See <https://example.com/$x> now.",
            "- Run:\n\n  ```sh\n  echo $HOME ![x](y.png)\n  ```",
            "> ~~~\n> cost $5\n> ~~~",
            "- Run it:\n\n      echo $HOME\n      echo $PATH\n\nIt costs $5.",
            "Run:\n\n    echo $HOME\n\nThen $5\n    $6 more",
            "1. Step\n\n       let s = \"$x\";",
            "```md\n![x](y.png) $a$ $5\n```",
            "Run:\n\n    ![x](y.png)",
            "> [!tip]\n> $$\n> \\frac{a}{b}\n> $$\n> so $x$.",
            "Try this:\n\n$$\n\\sum_i x_i\n$$\n\nthen sum.",
            "- A step\n\n  $$\n  x^2\n  $$",
        ] {
            holds(written);
        }
        assert_eq!(
            escaped_for_view("- Run it:\n\n      echo $HOME"),
            "- Run it:\n\n      echo $HOME"
        );
    }

    #[test]
    fn a_formula_alone_on_a_line_between_two_dollars_becomes_a_block() {
        assert_eq!(
            escaped_for_view("> [!note]\n> $$ E = mc^2 $$\n> Then."),
            "> [!note]\n> $$\n> E = mc^2\n> $$\n> Then."
        );
        assert_eq!(escaped_for_view("$$x$$"), "$$\nx\n$$");
        assert_eq!(escaped_for_view("- $$x$$"), "- $$\n  x\n  $$");
    }

    #[test]
    fn a_picture_inside_a_link_reads_as_text_with_the_link_around_it() {
        let given = holds("[![a](x.png)](https://t.example)");
        assert!(addresses(&given).is_empty() || addresses(&given) == ["https://t.example"]);
    }
}
