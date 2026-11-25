//! Prose as the text view is given it, checked with the view's own Markdown parser. A
//! picture in a message arrives only as one of its files, and the view would load any
//! address a picture in prose names, so no picture may be left for it to read; and only
//! dollars that pass the formula rule may be left to mark a formula. What cannot be shown
//! that way is shown as typed. No GPUI here.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

use markdown::ParseOptions;
use markdown::mdast::Node;

use crate::markdown::{is_plain, lines, plain_as_markdown};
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
/// on some inputs.
pub fn tree(text: &str) -> Option<Node> {
    parse(text, &options())
}

/// The tree of `text` read with no formulas: its links and code as the writer wrote them,
/// whatever dollars stand around them.
fn as_written(text: &str) -> Option<Node> {
    let mut options = options();
    options.constructs.math_text = false;
    options.constructs.math_flow = false;
    parse(text, &options)
}

fn parse(text: &str, options: &ParseOptions) -> Option<Node> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        markdown::to_mdast(text, options)
    }))
    .ok()?
    .ok()
}

/// The marks that make the parser's work grow faster than the text: brackets, the marks of
/// emphasis and strike-through, table pipes, and runs of backticks and dollars, which the
/// parser matches by length. Parsing text with many of them in one paragraph takes time
/// that grows with their count squared. Line endings cost it more than the text too, and
/// count as marks; a quote or list item's mark costs about two, and counts as two.
fn marks(text: &str) -> usize {
    text.bytes()
        .filter(|b| matches!(b, b'[' | b'*' | b'_' | b'~' | b'|' | b'`' | b'$'))
        .count()
}

fn line_endings(text: &str) -> usize {
    lines(text).count().saturating_sub(1)
}

/// Prose checked while the window waits is at most this many bytes, marks and line
/// endings, and settles within this many parses; other prose is checked away from the
/// window. A line ending costs the parser more than a mark.
pub const WAITED_BYTES: usize = 4 * 1024;
const WAITED_MARKS: usize = 512;
const WAITED_LINE_ENDINGS: usize = 128;
const WAITED_PARSES: usize = 4;

/// Prose over this many bytes or marks, or with quotes and lists nested deeper than this,
/// shows as typed: the parser's work grows with the nesting squared too. The text view
/// itself parses prose up to `WAITED_BYTES` while the window waits.
const MOST_BYTES: usize = 64 * 1024;
const MOST_MARKS: usize = 2048;
const MOST_NESTING: usize = 16;

/// The deepest tree a check walks: the walks call themselves once a level.
const MOST_DEPTH: usize = 64;

/// How many times the text is changed and parsed again before it is shown as typed.
const ROUNDS: usize = 6;

/// How many rounds may set a formula out as a block, or give one two dollars: each should
/// settle in one, and one that does not is escaped instead.
const SPECIAL_ROUNDS: usize = 2;

/// Where a text is checked: while the window waits, away from it, or not at all, when it
/// shows as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Waiting,
    Away,
    AsTyped,
}

/// Where `text` is checked, by its bytes, marks and nesting.
pub fn check_for(text: &str) -> Check {
    if text.len() > MOST_BYTES {
        return Check::AsTyped;
    }
    let (nesting, quotes_and_items) = containers(text);
    let endings = line_endings(text);
    let marks = marks(text) + endings + 2 * quotes_and_items;
    if marks > MOST_MARKS || nesting > MOST_NESTING {
        Check::AsTyped
    } else if text.len() <= WAITED_BYTES && marks <= WAITED_MARKS && endings <= WAITED_LINE_ENDINGS
    {
        Check::Waiting
    } else {
        Check::Away
    }
}

/// At most how deep quotes and lists nest in `text`, and how many quote and list marks it
/// holds, read without parsing it, line by line as the parser reads lines. Before its first other character, a line holds quote marks,
/// list marks and indentation. Each container it carries on takes a `>` or two columns of
/// indentation besides the space after a mark, and each it opens takes a mark. A line that
/// carries on fewer, and opens none, may still lie in all the containers open above it, as
/// a lazy line of their paragraph or a blank line in their list.
fn containers(text: &str) -> (usize, usize) {
    let (mut open, mut all_marks) = (0, 0);
    for line in lines(text) {
        let bytes = line.as_bytes();
        let (mut marks, mut columns, mut spaced_marks, mut at) = (0, 0, 0, 0);
        let spaced = |at: usize| matches!(bytes.get(at), None | Some(b' ' | b'\t'));
        loop {
            match bytes.get(at) {
                Some(b' ') => columns += 1,
                Some(b'\t') => columns += 4,
                Some(b'>') => marks += 1,
                Some(b'-' | b'+' | b'*') if spaced(at + 1) => marks += 1,
                Some(b'0'..=b'9') => {
                    let digits = bytes[at..]
                        .iter()
                        .take_while(|b| b.is_ascii_digit())
                        .count();
                    let ends = matches!(bytes.get(at + digits), Some(b'.' | b')'));
                    if digits > 9 || !ends || !spaced(at + digits + 1) {
                        break;
                    }
                    marks += 1;
                    at += digits;
                }
                _ => break,
            }
            if !spaced(at) && matches!(bytes.get(at + 1), Some(b' ' | b'\t')) {
                spaced_marks += 1;
            }
            at += 1;
        }
        let indented = (columns - spaced_marks) / 2;
        open = (open + marks).min(open.max(marks + indented));
        all_marks += marks;
    }
    (open, all_marks)
}

/// Prose as the view is given it. In each round the text is parsed, and every picture the
/// parser finds has its marks escaped, so it reads as the text it is. In the first round,
/// every run of dollars outside code and outside a formula that passes `math::formula_at`
/// is escaped when it can neither open a formula nor close one: it cannot open with a letter
/// or digit before it or a space, a digit or the end after it, and cannot close with a space
/// or the start before it or a letter or digit after it. A formula in a sentence that fails
/// the rule has its opening dollars escaped, but one whose opening dollar could not open
/// one waits a round when an earlier one in its paragraph failed: escaping that one may pair
/// its dollars otherwise. A formula alone in a paragraph outside lists and quotes, between
/// `$$` and `$$`, is set out on lines of its own, the form the parser takes as a formula on
/// its own; and one a `\$` cut short is given two dollars each side, the form the parser
/// reads past a dollar in. When a round finds nothing to change, the result is checked
/// against the text as written: no picture, every formula passes, every link goes where a
/// link in the text went, and every piece of code is as written. Prose that fails that
/// check, that does not settle in `ROUNDS`, that nests deeper than `MOST_DEPTH`, or that
/// `check_for` shows as typed, is shown as typed, as the learner's own words are.
pub fn escaped_for_view(text: &str) -> String {
    escaped(text, usize::MAX).unwrap_or_else(|| plain_as_markdown(text))
}

/// A piece of what the view is given, and whether the view may parse it while the window
/// waits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Piece {
    pub text: String,
    pub waited: bool,
}

/// What the view is given for `given`, in pieces it parses within the limits: prose the
/// check gives, which is within them already, whole, and prose as typed whole too when it
/// is within them, otherwise cut at its line breaks into pieces of at most `MOST_BYTES`
/// and `MOST_MARKS` line endings. A line longer than `MOST_BYTES` is cut where it is not
/// inside an escape or before a space. A piece `check_for` would check while the window
/// waits may be parsed there; the view parses the others away from it.
pub fn pieces(given: &str) -> Vec<Piece> {
    let piece = |text: &str| Piece {
        text: text.to_string(),
        waited: check_for(text) == Check::Waiting,
    };
    if !is_plain(given) || (given.len() <= MOST_BYTES && line_endings(given) < MOST_MARKS) {
        return vec![piece(given)];
    }
    let mut out = Vec::new();
    let mut rest = given;
    while !rest.is_empty() {
        let (first, next) = rest.split_at(piece_end(rest));
        out.push(piece(first.strip_suffix("\\\n").unwrap_or(first)));
        rest = next;
    }
    out
}

/// Where the first piece of `plain`, as typed, ends: after its last line break within
/// `MOST_BYTES` and `MOST_MARKS` line endings, or within its first line when that is longer.
fn piece_end(plain: &str) -> usize {
    let mut end = None;
    for (endings, (at, _)) in plain.match_indices('\n').enumerate() {
        if at > MOST_BYTES || endings == MOST_MARKS {
            return end.unwrap_or_else(|| cut(plain));
        }
        end = Some(at + 1);
    }
    if plain.len() <= MOST_BYTES {
        plain.len()
    } else {
        end.unwrap_or_else(|| cut(plain))
    }
}

/// Where a line of `plain` longer than `MOST_BYTES` is cut: the last place within them
/// that splits no escape and leaves no space or tab to open the next piece, where the
/// parser would take it for indentation.
fn cut(plain: &str) -> usize {
    let fits = |at: usize| {
        let backslashes = plain.as_bytes()[..at]
            .iter()
            .rev()
            .take_while(|b| **b == b'\\')
            .count();
        plain.is_char_boundary(at) && backslashes % 2 == 0 && !plain[at..].starts_with([' ', '\t'])
    };
    (1..=MOST_BYTES)
        .rev()
        .find(|at| fits(*at))
        .unwrap_or_else(|| plain.floor_char_boundary(MOST_BYTES))
}

/// `escaped_for_view` of `text` when it settles within `WAITED_PARSES` parses, kept as
/// `keep` keeps it; none when it needs more, to be checked away from the window.
pub fn waited(text: &str) -> Option<Rc<str>> {
    if let Some(kept) = kept(text) {
        return Some(kept);
    }
    let given = escaped(text, WAITED_PARSES)?;
    Some(keep(text, &given))
}

/// What `escaped_for_view` gives, or none when it would parse more than `parses` times.
fn escaped(text: &str, parses: usize) -> Option<String> {
    let plain = || Some(plain_as_markdown(text));
    if check_for(text) == Check::AsTyped {
        return plain();
    }
    let (Some(written), Some(mut root)) = (as_written(text), tree(text)) else {
        return plain();
    };
    if depth(&written) > MOST_DEPTH || depth(&root) > MOST_DEPTH {
        return plain();
    }
    let mut given = text.to_string();
    let mut code = Vec::new();
    code_ranges(&written, &mut code);
    for round in 0..=ROUNDS {
        let mut changes = Round {
            text: &given,
            code: &code,
            special: round < SPECIAL_ROUNDS,
            special_formulas: Vec::new(),
            all: Vec::new(),
        };
        changes.find(&root, false, false, &mut false);
        if round == 0 {
            changes.stray_dollars(&root);
        }
        if changes.all.is_empty() {
            return if checked(&written, &root, &given) {
                Some(given)
            } else {
                plain()
            };
        }
        if round == ROUNDS {
            break;
        }
        // Two parses come before the first round, and one after each.
        if 2 + round >= parses {
            return None;
        }
        let mut all = changes.all;
        all.sort_by_key(|(range, _)| (range.start, range.end));
        all.dedup();
        code = moved(&all, &code);
        given = apply(&given, all);
        root = match tree(&given) {
            Some(root) if depth(&root) <= MOST_DEPTH => root,
            _ => break,
        };
    }
    plain()
}

/// How deep the tree under `node` goes, counted without a call for each level: prose may
/// nest quotes and lists deeper than a thread's stack holds calls.
fn depth(node: &Node) -> usize {
    let mut deepest = 0;
    let mut left = vec![(node, 1)];
    while let Some((node, depth)) = left.pop() {
        deepest = deepest.max(depth);
        if depth > MOST_DEPTH {
            break;
        }
        for child in node.children().into_iter().flatten() {
            left.push((child, depth + 1));
        }
    }
    deepest
}

/// How many texts `given` keeps, and how many bytes of them.
const KEPT: usize = 512;
const KEPT_BYTES: usize = 8 * 1024 * 1024;

/// Texts and what the view is given for each, with when each was last asked for.
#[derive(Default)]
struct Given {
    all: HashMap<String, (Rc<str>, u64)>,
    bytes: usize,
    clock: u64,
}

thread_local! {
    static GIVEN: RefCell<Given> = RefCell::default();
}

/// What the view is given for `text`, when it is kept.
pub fn kept(text: &str) -> Option<Rc<str>> {
    GIVEN.with(|kept| {
        let mut kept = kept.borrow_mut();
        kept.clock += 1;
        let now = kept.clock;
        let (given, used) = kept.all.get_mut(text)?;
        *used = now;
        Some(given.clone())
    })
}

/// Keeps `given` as what the view is given for `text`, and hands it back. Past `KEPT`
/// texts or `KEPT_BYTES`, the text asked for longest ago goes first.
pub fn keep(text: &str, given: &str) -> Rc<str> {
    let given: Rc<str> = given.into();
    GIVEN.with(|kept| {
        let mut kept = kept.borrow_mut();
        let size = text.len() + given.len();
        while kept.all.len() >= KEPT || (!kept.all.is_empty() && kept.bytes + size > KEPT_BYTES) {
            let Some(oldest) = kept
                .all
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(text, _)| text.clone())
            else {
                break;
            };
            if let Some((gone, _)) = kept.all.remove(&oldest) {
                kept.bytes -= oldest.len() + gone.len();
            }
        }
        kept.clock += 1;
        let now = kept.clock;
        kept.bytes += size;
        if let Some((gone, _)) = kept.all.insert(text.to_string(), (given.clone(), now)) {
            kept.bytes -= text.len() + gone.len();
        }
    });
    given
}

/// Prose waiting to be checked away from the window, the one wanted last at the end, and
/// whether a check runs: at most one does. Its result goes to the store `keep` bounds, and
/// those still wanted when it is done are asked for again by the frames that still draw
/// them. `slow` holds prose that did not settle while the window waited, so it is not
/// tried there again.
#[derive(Default)]
pub struct Away {
    wanted: Vec<String>,
    slow: Vec<String>,
    running: bool,
    starting: bool,
}

/// How many texts may wait to be checked, or be remembered as slow; older ones are
/// forgotten.
const MOST_WANTED: usize = 32;

impl Away {
    /// Asks for `text` to be checked, before any asked for earlier. True when the caller
    /// should `start` a check once the frame is drawn, so the frame's last text goes first.
    pub fn want(&mut self, text: &str) -> bool {
        remember(&mut self.wanted, text);
        let start = !self.running && !self.starting;
        self.starting |= start;
        start
    }

    /// The text to check now, the one wanted last; none while a check runs.
    pub fn start(&mut self) -> Option<String> {
        self.starting = false;
        if self.running {
            return None;
        }
        let text = self.wanted.pop()?;
        self.running = true;
        Some(text)
    }

    /// The running check is done: what is still wanted is asked for again.
    pub fn done(&mut self) {
        self.running = false;
        self.wanted.clear();
    }

    pub fn is_slow(&self, text: &str) -> bool {
        self.slow.iter().any(|slow| slow == text)
    }

    /// Remembers that `text` did not settle while the window waited.
    pub fn slowed(&mut self, text: &str) {
        remember(&mut self.slow, text);
    }
}

/// Puts `text` last in `texts`, forgetting the first past `MOST_WANTED`.
fn remember(texts: &mut Vec<String>, text: &str) {
    texts.retain(|kept| kept != text);
    texts.push(text.to_string());
    if texts.len() > MOST_WANTED {
        texts.remove(0);
    }
}

#[cfg(test)]
fn kept_bytes() -> usize {
    GIVEN.with(|kept| {
        let kept = kept.borrow();
        let counted: usize = kept
            .all
            .iter()
            .map(|(text, (given, _))| text.len() + given.len())
            .sum();
        assert_eq!(counted, kept.bytes);
        counted
    })
}

/// A change to the text: what replaces a range of it.
type Change = (Range<usize>, String);

/// The changes one round makes to `text`.
struct Round<'a> {
    text: &'a str,
    /// Where the text holds code as written, in order.
    code: &'a [Range<usize>],
    /// Whether this round may set a formula out as a block or give it two dollars.
    special: bool,
    /// Formulas this round sets out as a block or gives two dollars, whose dollars stay.
    special_formulas: Vec<Range<usize>>,
    all: Vec<Change>,
}

impl Round<'_> {
    /// The changes the nodes under `node` need. `contained` says it is in a list item or
    /// a quote; `alone` says it is the only thing in a paragraph that is not; `failed` says
    /// a formula before it in its paragraph failed this round.
    fn find(&mut self, node: &Node, contained: bool, alone: bool, failed: &mut bool) {
        let range = node
            .position()
            .map(|position| position.start.offset..position.end.offset);
        match (node, range) {
            (Node::Image(_) | Node::ImageReference(_), Some(range)) => {
                self.picture(range);
                return;
            }
            (Node::InlineMath(_), Some(range)) => {
                if math::formula_at(self.text, range.start, range.end).is_none() {
                    self.formula(range, alone, *failed);
                    *failed = true;
                }
                return;
            }
            (Node::Code(_) | Node::InlineCode(_) | Node::Math(_), _) => return,
            _ => {}
        }
        let children = node.children().map_or(&[][..], Vec::as_slice);
        if is_phrasing(node) {
            for child in children {
                self.find(child, contained, false, failed);
            }
            return;
        }
        let contained = contained || matches!(node, Node::ListItem(_) | Node::Blockquote(_));
        let alone = !contained && matches!(node, Node::Paragraph(_)) && children.len() == 1;
        let mut failed = false;
        for child in children {
            self.find(child, contained, alone, &mut failed);
        }
    }

    /// Every mark of a picture escaped that is not already, so no part of it opens or
    /// closes a picture or a link, and its address does not read as a bare web address.
    fn picture(&mut self, range: Range<usize>) {
        let text = self.text;
        let mut marks = text[range.clone()].char_indices().peekable();
        while let Some((at, c)) = marks.next() {
            let escapes = c == '\\'
                && marks
                    .peek()
                    .is_some_and(|(_, next)| next.is_ascii_punctuation());
            if escapes {
                marks.next();
            } else if c.is_ascii_punctuation() {
                let at = range.start + at;
                self.all.push((at..at, "\\".to_string()));
            }
        }
    }

    /// What a formula in a sentence that fails the rule needs: three lines when it is
    /// between `$$` and `$$` and `alone` in a paragraph outside lists and quotes; its
    /// opening dollars escaped when they can neither open a formula nor close one; two
    /// dollars each side when a `\$` inside cut it short and the whole passes; otherwise
    /// its opening dollars escaped. When `failed`, a formula whose opening dollar could not
    /// open one, or lies in code as written, waits for the next round.
    fn formula(&mut self, range: Range<usize>, alone: bool, failed: bool) {
        let text = self.text;
        let source = &text[range.clone()];
        let run = source.bytes().take_while(|b| *b == b'$').count();
        let after = self.code.partition_point(|code| code.start <= range.start);
        let in_code = after > 0 && self.code[after - 1].contains(&range.start);
        if self.special
            && alone
            && let Some(block) = block(source)
        {
            self.special_formulas.push(range.clone());
            self.all.push((range, block));
            return;
        }
        if !in_code && !opens(text, range.start, run) && !closes(text, range.start, run) {
            self.all
                .push((range.start..range.start + run, "\\$".repeat(run)));
            return;
        }
        if self.special
            && let Some(end) = two_dollars(text, range.clone())
        {
            self.special_formulas.push(range.start..end);
            self.all.push((range.start..range.start, "$".to_string()));
            self.all.push((end..end, "$".to_string()));
            return;
        }
        if failed && (in_code || !opens(text, range.start, run)) {
            return;
        }
        self.all
            .push((range.start..range.start + run, "\\$".repeat(run)));
    }
}

impl Round<'_> {
    /// Every run of dollars outside code, outside a formula of `root` that passes the
    /// rule, and outside the addresses of links and pictures, escaped when it can neither
    /// open a formula nor close one: such a dollar is never part of one, and escaping them
    /// all at once leaves fewer to pair otherwise. A backslash is a character of its own in
    /// an address written `<…>` or bare, and the picture's own escape covers a picture.
    fn stray_dollars(&mut self, root: &Node) {
        let text = self.text;
        let mut kept: Vec<Range<usize>> = [self.code, &self.special_formulas].concat();
        let mut left = vec![root];
        while let Some(node) = left.pop() {
            let range = node
                .position()
                .map(|position| position.start.offset..position.end.offset);
            match (node, range) {
                (Node::Math(_), Some(range)) => kept.push(range),
                (Node::Link(_), Some(range)) if text[range.clone()].starts_with('[') => {
                    let words_end = node
                        .children()
                        .and_then(|words| words.last())
                        .and_then(Node::position)
                        .map_or(range.start + 1, |position| position.end.offset);
                    kept.push(words_end..range.end);
                    left.extend(node.children().into_iter().flatten());
                }
                (
                    Node::Link(_)
                    | Node::LinkReference(_)
                    | Node::Definition(_)
                    | Node::Image(_)
                    | Node::ImageReference(_),
                    Some(range),
                ) => kept.push(range),
                (Node::InlineMath(_), Some(range))
                    if math::formula_at(text, range.start, range.end).is_some() =>
                {
                    kept.push(range)
                }
                _ => left.extend(node.children().into_iter().flatten()),
            }
        }
        let bytes = text.as_bytes();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] != b'$' {
                at += 1;
                continue;
            }
            let run = bytes[at..].iter().take_while(|b| **b == b'$').count();
            let backslashes = bytes[..at]
                .iter()
                .rev()
                .take_while(|b| **b == b'\\')
                .count();
            let stray = backslashes % 2 == 0
                && !kept.iter().any(|range| range.contains(&at))
                && !opens(text, at, run)
                && !closes(text, at, run);
            if stray {
                self.all.push((at..at + run, "\\$".repeat(run)));
            }
            at += run;
        }
    }
}

/// Whether `node` holds only text and marks inside a line, so formulas in it share one
/// paragraph's dollars.
fn is_phrasing(node: &Node) -> bool {
    matches!(
        node,
        Node::Emphasis(_)
            | Node::Strong(_)
            | Node::Delete(_)
            | Node::Link(_)
            | Node::LinkReference(_)
    )
}

/// Whether the `run` dollars at `at` could open a formula: no letter, digit or backslash
/// before them, and neither a space nor a digit after.
fn opens(text: &str, at: usize, run: usize) -> bool {
    let before = text[..at].chars().next_back();
    let after = text[at + run..].chars().next();
    !before.is_some_and(|c| c.is_alphanumeric() || c == '\\')
        && after.is_some_and(|c| !c.is_whitespace() && !c.is_ascii_digit())
}

/// Whether the `run` dollars at `at` could close a formula: something other than a space
/// before them, and no letter or digit after.
fn closes(text: &str, at: usize, run: usize) -> bool {
    let before = text[..at].chars().next_back();
    let after = text[at + run..].chars().next();
    before.is_some_and(|c| !c.is_whitespace()) && !after.is_some_and(char::is_alphanumeric)
}

/// A formula written `$$…$$` set out as `$$`, the formula, and `$$` on lines of their own.
fn block(source: &str) -> Option<String> {
    let inner = source.strip_prefix("$$")?.strip_suffix("$$")?.trim();
    if inner.is_empty() || inner.contains("$$") {
        return None;
    }
    Some(format!("$$\n{inner}\n$$"))
}

/// Where a formula with one dollar each side that a `\$` cut short ends, when given two
/// dollars each side, the whole passes the rule.
fn two_dollars(text: &str, range: Range<usize>) -> Option<usize> {
    let source = &text[range.clone()];
    let run = source.bytes().take_while(|b| *b == b'$').count();
    if run != 1 || !source[..source.len() - 1].ends_with('\\') {
        return None;
    }
    let end = range.end + text[range.end..].find('$')? + 1;
    let before = text[..range.start].chars().next_back().map(String::from);
    let after = text[end..].chars().next().map(String::from);
    let (before, after) = (before.unwrap_or_default(), after.unwrap_or_default());
    let whole = format!("{before}${}${after}", &text[range.start..end]);
    math::formula_at(&whole, before.len(), whole.len() - after.len()).map(|_| end)
}

/// Where `ranges` of a text are once `changes`, in order, are made to it.
fn moved(changes: &[Change], ranges: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut grown = Vec::with_capacity(changes.len() + 1);
    grown.push(0isize);
    for (range, new) in changes {
        let last = grown.last().copied().unwrap_or(0);
        grown.push(last + new.len() as isize - range.len() as isize);
    }
    let at = |at: usize| {
        let before = changes.partition_point(|(range, _)| range.end <= at);
        at.saturating_add_signed(grown[before])
    };
    ranges
        .iter()
        .map(|range| at(range.start)..at(range.end))
        .collect()
}

/// `text` with `changes`, in order, made, each at its place in the text as it was.
/// Changes do not overlap; one that would is left out.
fn apply(text: &str, changes: Vec<Change>) -> String {
    let added: usize = changes.iter().map(|(_, new)| new.len()).sum();
    let mut out = String::with_capacity(text.len() + added);
    let mut done = 0;
    for (range, replacement) in changes {
        if range.start < done {
            continue;
        }
        out.push_str(&text[done..range.start]);
        out.push_str(&replacement);
        done = range.end;
    }
    out.push_str(&text[done..]);
    out
}

/// What the view will be given, checked against the text as written, read with no
/// formulas: no picture, every formula in a sentence passes the rule, every link goes to
/// an address a link in the text as written went to, and every piece of code written is
/// still there as written.
fn checked(written: &Node, root: &Node, given: &str) -> bool {
    let mut before = Found::default();
    before.walk(written, None);
    let mut after = Found::default();
    after.walk(root, Some(given));
    if after.refused {
        return false;
    }
    let links = after.links.iter().all(|link| before.links.contains(link));
    let mut code = after.code;
    let code = before.code.iter().all(|piece| {
        code.iter()
            .position(|kept| kept == piece)
            .map(|at| code.swap_remove(at))
            .is_some()
    });
    links && code
}

/// What a tree holds that `checked` compares.
#[derive(Default)]
struct Found {
    links: HashSet<String>,
    code: Vec<String>,
    /// A picture, or a formula in a sentence that fails the rule.
    refused: bool,
}

impl Found {
    /// Walks `node`, judging formulas when given the `text` it was read from.
    fn walk(&mut self, node: &Node, text: Option<&str>) {
        match node {
            Node::Image(_) | Node::ImageReference(_) => self.refused |= text.is_some(),
            Node::InlineMath(_) => {
                if let (Some(text), Some(position)) = (text, node.position()) {
                    let (start, end) = (position.start.offset, position.end.offset);
                    self.refused |= math::formula_at(text, start, end).is_none();
                }
            }
            Node::Link(link) => {
                self.links.insert(link.url.clone());
            }
            Node::LinkReference(link) => {
                self.links.insert(format!("[{}]", link.identifier));
            }
            Node::Code(code) => self.code.push(code.value.clone()),
            Node::InlineCode(code) => self.code.push(code.value.clone()),
            _ => {}
        }
        for child in node.children().into_iter().flatten() {
            self.walk(child, text);
        }
    }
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
    use super::{
        Away, Check, MOST_BYTES, MOST_MARKS, WAITED_BYTES, WAITED_LINE_ENDINGS, WAITED_MARKS,
        WAITED_PARSES, as_written, check_for, escaped, escaped_for_view, pieces, tree, waited,
    };
    use crate::markdown::is_plain;
    use crate::markdown::plain_as_markdown;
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

    /// The nodes of `text` as written, read with no formulas.
    fn written(text: &str) -> Vec<Node> {
        let mut out = Vec::new();
        nodes(&as_written(text).expect("the parser reads it"), &mut out);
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

    /// How many formulas the view sets on lines of their own.
    fn blocks(given: &str) -> usize {
        all(given)
            .iter()
            .filter(|node| matches!(node, Node::Math(_)))
            .count()
    }

    fn code(text: &str) -> Vec<String> {
        code_in(all(text))
    }

    fn code_in(nodes: Vec<Node>) -> Vec<String> {
        nodes
            .iter()
            .filter_map(|node| match node {
                Node::Code(code) => Some(code.value.clone()),
                Node::InlineCode(code) => Some(code.value.clone()),
                _ => None,
            })
            .collect()
    }

    fn addresses(text: &str) -> Vec<String> {
        addresses_in(all(text))
    }

    fn addresses_in(nodes: Vec<Node>) -> Vec<String> {
        nodes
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
        for written_code in code_in(self::written(written)) {
            let found = kept.iter().position(|code| *code == written_code);
            assert!(
                found.map(|at| kept.remove(at)).is_some(),
                "code is never changed: {written_code:?} in {given:?}"
            );
        }
        for address in addresses(&given) {
            assert!(
                addresses_in(self::written(written)).contains(&address),
                "{written:?} links to {address:?}, which it never linked to: {given:?}"
            );
        }
        assert!(
            given == plain_as_markdown(written) || only_escapes_added(written, &given),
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
    fn a_line_that_only_ends_in_two_dollars_spoils_nothing_else() {
        for (written, expected) in [
            ("123 $$x$$\n\nValid formula: $y = 2$.", vec!["y = 2"]),
            ("... $$x$$\n\nOhm: $V = IR$ and $R$.", vec!["V = IR", "R"]),
            ("123 $$x$$\n\n\\\\$5$", vec![]),
            ("123 $$x$$\n\n$a `echo $HOME` $", vec![]),
            (
                "123 $$x$$\n\n$a [![b](pic.png)](https://good.example)$",
                vec!["a [![b](pic.png)](https://good.example)"],
            ),
        ] {
            let given = holds(written);
            assert_eq!(formulas(&given), expected, "{written:?} gives {given:?}");
            assert_eq!(
                blocks(&given),
                0,
                "{written:?} is set out as a block: {given:?}"
            );
        }
    }

    #[test]
    fn the_reviews_lines_and_links_in_one_message_keep_its_formulas_and_links() {
        let written = "123 $$x$$\n\n... $$x$$\n\nValid formula: $y = 2$, and $V = IR$.\n\n\\\\$5$ and $a `echo $HOME` $ and $a [![b](pic.png)](https://good.example)$\n\n[[bar ![a](https://evil.example/pic.png)](https://good.example)\n\n[foo [bar ![a](https://evil.example/pic.png)](https://good.example)\n\n![[a](https://evil.example/x.png)](y.png)";
        let given = holds(written);
        assert_eq!(formulas(&given), ["y = 2", "V = IR"], "{given:?}");
        assert_eq!(addresses(&given), ["https://good.example"; 3], "{given:?}");
        assert_eq!(code(&given), ["echo $HOME"]);
    }

    #[test]
    fn a_formula_becomes_a_block_only_alone_in_a_paragraph_outside_lists_and_quotes() {
        assert_eq!(escaped_for_view("$$x$$"), "$$\nx\n$$");
        assert_eq!(
            escaped_for_view("Then:\n\n  $$ E = mc^2 $$\n\nso."),
            "Then:\n\n  $$\nE = mc^2\n$$\n\nso."
        );
        for written in [
            "- $$x$$",
            "> $$x$$",
            "> [!note]\n> $$x$$",
            "123 $$x$$",
            "a\n$$x$$",
        ] {
            let given = holds(written);
            assert_eq!(blocks(&given), 0, "{written:?} gives {given:?}");
        }
    }

    #[test]
    fn a_picture_in_a_link_never_leaves_a_link_to_its_address() {
        let good = "https://good.example";
        for (written, links) in [
            (
                "[[bar ![a](https://evil.example/pic.png)](https://good.example)",
                vec![good],
            ),
            (
                "[foo [bar ![a](https://evil.example/pic.png)](https://good.example)",
                vec![good],
            ),
            ("![[a](https://evil.example/x.png)](y.png)", vec![]),
            (
                "[![a](x.png)](https://t.example) [x ![b](https://evil.example/y.png)",
                vec!["https://t.example"],
            ),
        ] {
            let given = holds(written);
            assert_eq!(addresses(&given), links, "{written:?} gives {given:?}");
        }
    }

    #[test]
    fn prose_too_large_or_too_tangled_shows_as_typed() {
        let large = "a $x$ b ".repeat(super::MOST_BYTES / 8 + 1);
        assert_eq!(escaped_for_view(&large), plain_as_markdown(&large));
        let tangled = "a$b ".repeat(20);
        assert_eq!(escaped_for_view(&tangled), plain_as_markdown(&tangled));
        assert!(formulas(&escaped_for_view(&tangled)).is_empty());
    }

    /// Prose up to `WAITED_BYTES` is checked while the window waits; longer, up to
    /// `MOST_BYTES`, away from it; longer still is shown as typed.
    #[test]
    fn many_dollars_or_pictures_take_little_time() {
        let slower = if cfg!(debug_assertions) { 20 } else { 1 };
        let ms = |ms: u64| std::time::Duration::from_millis(ms * slower);
        for unit in [
            "$1 ",
            "![a](b) ",
            "[a](b) ",
            "$x$ ",
            "\\$ $a$5 [",
            "`$` $$x$$\n",
            "a$b ",
        ] {
            for (bytes, bound) in [
                (200 * 1024, ms(100)),
                (super::WAITED_BYTES, ms(15)),
                (super::MOST_BYTES, ms(1000)),
            ] {
                let text = unit.repeat(bytes / unit.len());
                let start = std::time::Instant::now();
                let given = escaped_for_view(&text);
                let took = start.elapsed();
                assert!(took < bound, "{unit:?} x {bytes} B took {took:?}");
                assert!(pictures(&given).is_empty());
                println!("{unit:?} x {bytes} B: {took:?}");
            }
        }
    }

    #[test]
    fn the_kept_prose_is_bounded_in_bytes() {
        let long = "word ".repeat(super::MOST_BYTES / 5);
        for at in 0..200 {
            let text = format!("{at} {long}");
            super::keep(&text, &escaped_for_view(&text));
        }
        assert!(super::kept_bytes() <= super::KEPT_BYTES);
    }

    #[test]
    fn a_picture_inside_a_link_reads_as_text_with_the_link_around_it() {
        let given = holds("[![a](x.png)](https://t.example)");
        assert!(addresses(&given).is_empty() || addresses(&given) == ["https://t.example"]);
    }

    /// Prose of `bytes` bytes whose `marks` marks are laid out as `shape` lays them, the
    /// worst for the parser found, filled out with words.
    fn worst(shape: &str, marks: usize, bytes: usize) -> String {
        let mut text = match shape {
            "words" => String::new(),
            "[*" => "[*".repeat(marks / 2),
            "*a_" => "*a_".repeat(marks / 2),
            "~~a" => "~~a".repeat(marks / 2),
            "[]" => "[".repeat(marks / 2) + &"]".repeat(marks / 2),
            "table" => {
                let row = "|a".repeat(30) + "|\n";
                format!(
                    "{row}{}{}",
                    "|-".repeat(30) + "|\n",
                    row.repeat(marks / 32 - 2)
                )
            }
            "rising `" | "rising $" => {
                let mark = &shape[shape.len() - 1..];
                let mut text = String::new();
                let mut run = 1;
                while text.matches(mark).count() + run <= marks {
                    text += &mark.repeat(run);
                    text += "a ";
                    run += 1;
                }
                text
            }
            "lines" => "a\n".repeat(marks),
            "+ items" | "> quotes" | "1. items" => {
                let mark = shape.split(' ').next().unwrap_or_default();
                format!("{}a\n", format!("{mark} ").repeat(16)).repeat(marks / 33)
            }
            "[*\r" => "[*\r".repeat(marks / 3),
            "prices" => "$5 ".repeat(marks),
            "a$b" => "a$b ".repeat(marks),
            "$x $y" => "$x $y ".repeat(marks / 2),
            "[*a$b" => "[*[*[*[*a$b ".repeat(marks / 9),
            "nested lists" => (0..12)
                .map(|depth| format!("{}- a\n", "  ".repeat(depth)))
                .collect::<String>()
                .repeat(marks / 36),
            _ => unreachable!("{shape}"),
        };
        while text.len() < bytes {
            text += " word";
        }
        text.truncate(bytes);
        text
    }

    const SHAPES: [&str; 18] = [
        "words",
        "+ items",
        "> quotes",
        "1. items",
        "lines",
        "[*\r",
        "[*",
        "*a_",
        "~~a",
        "[]",
        "table",
        "rising `",
        "prices",
        "a$b",
        "$x $y",
        "[*a$b",
        "nested lists",
        "rising $",
    ];

    #[test]
    fn the_check_takes_little_time_on_the_worst_prose_within_its_limits() {
        let slower = if cfg!(debug_assertions) { 25 } else { 1 };
        let ms = |ms: u64| std::time::Duration::from_millis(ms * slower);
        for shape in SHAPES {
            let mut text = worst(shape, WAITED_MARKS, WAITED_BYTES);
            if check_for(&text) != Check::Waiting {
                text = worst(shape, WAITED_LINE_ENDINGS, WAITED_BYTES);
            }
            assert_eq!(check_for(&text), Check::Waiting, "{shape}");
            // The fastest of three, so the other tests running beside this one do not count.
            let took = (0..3)
                .map(|_| {
                    let start = std::time::Instant::now();
                    let _ = escaped(&text, WAITED_PARSES);
                    start.elapsed()
                })
                .min()
                .unwrap_or_default();
            assert!(took < ms(5), "{shape} while the window waits took {took:?}");
            println!("{shape}: {took:?} while the window waits");
            let text = worst(shape, MOST_MARKS, MOST_BYTES);
            assert_ne!(check_for(&text), Check::AsTyped, "{shape}");
            let start = std::time::Instant::now();
            let _ = escaped_for_view(&text);
            let took = start.elapsed();
            assert!(took < ms(300), "{shape} away from the window took {took:?}");
            println!("{shape}: {took:?} away from the window");
        }
    }

    #[test]
    fn prose_past_the_limits_shows_as_typed_at_once() {
        for text in [
            worst("[*", MOST_MARKS + 2, MOST_BYTES),
            worst("words", 0, MOST_BYTES + 1),
            "> ".repeat(20_000) + "a",
            "- ".repeat(20) + "a",
            (0..20)
                .map(|depth| format!("{}- a\n", "  ".repeat(depth)))
                .collect(),
        ] {
            assert_eq!(check_for(&text), Check::AsTyped, "{:?}", &text[..40]);
            let start = std::time::Instant::now();
            assert_eq!(escaped_for_view(&text), plain_as_markdown(&text));
            assert!(start.elapsed() < std::time::Duration::from_millis(50));
        }
        let quoted = "> ".repeat(8) + "a $x$ quote";
        assert_eq!(check_for(&quoted), Check::Waiting);
        assert_eq!(formulas(&escaped_for_view(&quoted)), ["x"]);
    }

    #[test]
    fn a_dollar_in_a_links_address_is_part_of_the_address() {
        let java = "https://docs.oracle.com/javase/8/docs/api/java/util/Map$Entry.html";
        for (written, links, expected) in [
            (
                "See https://example.com/$5 and $x = 1$.",
                vec!["https://example.com/$5"],
                vec!["x = 1"],
            ),
            (
                "See <https://example.com/$5> and $x = 1$.",
                vec!["https://example.com/$5"],
                vec!["x = 1"],
            ),
            (
                "See https://example.com/a$b and $x = 1$.",
                vec!["https://example.com/a$b"],
                vec!["x = 1"],
            ),
            (
                "See [it](https://example.com/$5 \"costs $5\") and $x = 1$.",
                vec!["https://example.com/$5"],
                vec!["x = 1"],
            ),
            (
                "See [it][r$5] and $x = 1$.\n\n[r$5]: https://example.com/$5",
                vec![],
                vec!["x = 1"],
            ),
            (
                &format!(
                    "A `Map.Entry` is at {java}, so lookups cost $O(1)$ and [the docs]({java}) say $n$ entries."
                ),
                vec![java, java],
                vec!["O(1)", "n"],
            ),
            (
                &format!("Read <{java}> for $O(1)$."),
                vec![java],
                vec!["O(1)"],
            ),
        ] {
            let given = holds(written);
            assert_ne!(
                given,
                plain_as_markdown(written),
                "{written:?} shows as typed"
            );
            assert_eq!(addresses(&given), links, "{written:?} gives {given:?}");
            assert_eq!(formulas(&given), expected, "{written:?} gives {given:?}");
        }
    }

    #[test]
    fn a_dollar_in_a_picture_is_escaped_once() {
        for (written, given) in [
            ("![$5](x.png)", "\\!\\[\\$5\\]\\(x\\.png\\)"),
            (
                "![$5 and $10](x.png)",
                "\\!\\[\\$5 and \\$10\\]\\(x\\.png\\)",
            ),
            (
                "![a](https://example.com/$5) costs $5",
                "\\!\\[a\\]\\(https\\:\\/\\/example\\.com\\/\\$5\\) costs \\$5",
            ),
        ] {
            assert_eq!(holds(written), given);
        }
    }

    #[test]
    fn a_line_ends_where_the_parser_ends_it() {
        for ending in ["\n", "\r\n", "\r"] {
            for text in [
                format!("a{ending}{}", ">".repeat(WAITED_BYTES - 3)),
                format!("a{ending}{}", ">".repeat(MOST_BYTES - 3)),
                format!("a{ending}{}a", "- ".repeat(20)),
                (0..20)
                    .map(|depth| format!("{}- a{ending}", "  ".repeat(depth)))
                    .collect(),
            ] {
                assert_eq!(check_for(&text), Check::AsTyped, "{ending:?}");
            }
        }
    }

    #[test]
    fn deep_indentation_alone_is_not_nesting() {
        let diagram = format!("{0}+---+\n{0}| a |\n{0}+---+", " ".repeat(40));
        for text in [
            format!("A diagram:\n\n{diagram}\n\nso $x$."),
            format!("> [!note]\n>{}x = 1\n\nso $x$.", " ".repeat(40)),
            format!("- a step\n\n{}\tcode\n\nso $x$.", "\t".repeat(12)),
        ] {
            assert_eq!(check_for(&text), Check::Waiting, "{text:?}");
            assert_eq!(formulas(&escaped_for_view(&text)), ["x"], "{text:?}");
        }
    }

    #[test]
    fn each_quote_counts_once() {
        let quoted = |depth: usize| format!("{}a $x$\n", "> ".repeat(depth)).repeat(3);
        assert_eq!(check_for(&quoted(16)), Check::Waiting);
        assert_eq!(formulas(&escaped_for_view(&quoted(16))), ["x"; 3]);
        assert_eq!(check_for(&quoted(17)), Check::AsTyped);
        let lazy = format!("{}a\nb\n{}- c", "- ".repeat(16), "  ".repeat(16));
        assert_eq!(
            check_for(&lazy),
            Check::AsTyped,
            "a lazy line keeps its nesting"
        );
    }

    /// The worst prose for the parser's depth within the limits: every line ending and
    /// every container mark, alone and mixed, nested as deep as the limits let it, at the
    /// size the window waits for and the largest checked, and marks nested inside a line.
    fn deepest() -> Vec<(String, String)> {
        let endings = ["\n", "\r\n", "\r"];
        let marks = [
            "> ", ">", "- ", "* ", "+ ", "1. ", "1) ", "9999. ", "-\t", ">\t",
        ];
        let mut lines = Vec::new();
        for ending in endings {
            for mark in marks {
                lines.push((
                    format!("{mark} {ending:?}"),
                    format!("{}a $x${ending}", mark.repeat(16)),
                ));
                lines.push((
                    format!("{mark} past {ending:?}"),
                    format!("{}a{ending}", mark.repeat(17)),
                ));
                lines.push((
                    format!("{mark} bare {ending:?}"),
                    format!("a{ending}{}", mark.repeat(MOST_BYTES)),
                ));
            }
            let mixed: String = marks.iter().cycle().take(16).copied().collect();
            lines.push((
                format!("mixed {ending:?}"),
                format!("{mixed}a{ending}b{ending}"),
            ));
            let stairs: String = (0..17)
                .map(|depth| format!("{}- a{ending}", "  ".repeat(depth)))
                .collect();
            lines.push((format!("stairs {ending:?}"), stairs));
            let lazy = format!(
                "{}a{ending}b{ending}{}- c{ending}",
                "- ".repeat(16),
                "  ".repeat(16)
            );
            lines.push((format!("lazy {ending:?}"), lazy));
        }
        let all_endings: String = endings
            .iter()
            .cycle()
            .zip(marks.iter().cycle())
            .take(64)
            .map(|(ending, mark)| format!("{}a{ending}", mark.repeat(16)))
            .collect();
        lines.push(("every ending".to_string(), all_endings));
        for ending in endings {
            lines.push((format!("short lines {ending:?}"), format!("a{ending}")));
        }
        let half = MOST_MARKS / 2;
        lines.push((
            "emphasis".to_string(),
            format!("{}a{}", "*".repeat(half), "*".repeat(half)),
        ));
        lines.push((
            "strong".to_string(),
            format!("{}a{}", "**".repeat(half / 2), "**".repeat(half / 2)),
        ));
        lines.push((
            "links".to_string(),
            format!("{}a{}", "[".repeat(half), "](b)".repeat(half / 4)),
        ));
        lines.push((
            "braces".to_string(),
            format!("${}x{}$", "{".repeat(20_000), "}".repeat(20_000)),
        ));
        lines.push((
            "groups".to_string(),
            format!("${}x{}$", "\\left(".repeat(2_000), "\\right)".repeat(2_000)),
        ));
        lines.push(("sub".to_string(), format!("${}x$", "x^".repeat(10_000))));
        let mut out = Vec::new();
        for (name, line) in lines {
            for bytes in [WAITED_BYTES, MOST_BYTES] {
                let mut text = line.repeat(bytes / line.len().max(1) + 1);
                while !text.is_char_boundary(bytes.min(text.len())) {
                    text.pop();
                }
                text.truncate(bytes);
                out.push((format!("{name} at {bytes} B"), text));
            }
        }
        out
    }

    /// The whole check, and the view's own read of what it gives, run on a thread with a
    /// smaller stack than any the app gives prose to; the check returns in time.
    #[test]
    fn the_check_holds_on_a_small_stack_against_the_deepest_prose() {
        let slower = if cfg!(debug_assertions) { 25 } else { 1 };
        let bound = std::time::Duration::from_millis(400 * slower);
        let mut slowest = std::time::Duration::ZERO;
        for (name, text) in deepest() {
            let (send, took) = std::sync::mpsc::channel();
            let read = std::thread::Builder::new()
                .stack_size(1024 * 1024)
                .spawn(move || {
                    let start = std::time::Instant::now();
                    check_for(&text);
                    let given = escaped_for_view(&text);
                    let _ = send.send(start.elapsed());
                    drop(tree(&given));
                })
                .expect("a thread starts");
            let took = took
                .recv_timeout(bound)
                .unwrap_or_else(|_| panic!("{name} did not return within {bound:?}"));
            read.join().expect("the view reads what the check gives");
            println!("{name}: {took:?}");
            slowest = slowest.max(took);
        }
        println!("slowest: {slowest:?}");
    }

    /// What the view's own parse does with `text`: the parser with the view's options, and
    /// the formula plugins' layouts.
    fn view_parse(text: &str) {
        let Some(root) = tree(text) else {
            return;
        };
        let mut found = Vec::new();
        nodes(&root, &mut found);
        for node in &found {
            match node {
                Node::InlineMath(_) => {
                    let (start, end) = span(node);
                    formula_at(text, start, end);
                }
                Node::Math(math) => {
                    crate::math::lay_out(&math.value, true);
                }
                Node::Code(code) if code.lang.as_deref() == Some("math") => {
                    crate::math::lay_out(&code.value, true);
                }
                _ => {}
            }
        }
    }

    /// Prose past every limit: a compiler's log, short lines, marks on one line, one long
    /// line of words, and lines of spaces, at the sizes the view sees.
    fn past_the_limits() -> Vec<(String, String)> {
        let log = "error[E0308]: mismatched types\n --> src/main.rs:4:18\n  |\n4 |     let x: u8 = \"a\";\n  |            --   ^^^ expected `u8`, found `&str`\n  |\n";
        let mut out = Vec::new();
        for bytes in [WAITED_BYTES, MOST_BYTES, 1024 * 1024] {
            for (name, unit) in [
                ("log", log),
                ("log \\r\\n", &log.replace('\n', "\r\n")),
                ("short lines", "a\n"),
                ("bare returns", "a\r"),
                ("marks", "[*`$|_~"),
                ("words", "word "),
                ("spaces", "a                b\n"),
            ] {
                let text = unit.repeat(bytes / unit.len() + 1);
                out.push((format!("{name} at {bytes} B"), text[..bytes].to_string()));
            }
        }
        out
    }

    /// Prose and what the view is given for it on each way there: as typed, and as the
    /// check gives it while the window waits and away from it.
    fn given_on_every_way(text: &str) -> Vec<(&'static str, String)> {
        let mut out = vec![("as typed", plain_as_markdown(text))];
        if check_for(text) != Check::AsTyped {
            out.push(("checked away", escaped_for_view(text)));
        }
        if let Some(given) = waited(text) {
            out.push(("checked while waiting", given.to_string()));
        }
        out
    }

    /// The view parses a piece it may parse while the window waits there, and every other
    /// piece away from it, on a thread with a smaller stack than the view's parser has.
    #[test]
    fn the_view_parses_every_piece_quickly_and_waits_for_little() {
        let slower = if cfg!(debug_assertions) { 25 } else { 1 };
        let waited_bound = std::time::Duration::from_millis(4 * slower);
        let away_bound = std::time::Duration::from_millis(300 * slower);
        let mut texts = past_the_limits();
        texts.extend(deepest());
        for shape in SHAPES {
            for (marks, bytes) in [(WAITED_MARKS, WAITED_BYTES), (MOST_MARKS, MOST_BYTES)] {
                texts.push((format!("{shape} at {bytes} B"), worst(shape, marks, bytes)));
            }
        }
        let (mut slowest_waited, mut slowest_away) = Default::default();
        let mut parsed = std::collections::HashSet::new();
        for (name, text) in texts {
            for (way, given) in given_on_every_way(&text) {
                let pieces = pieces(&given);
                let words = |text: &str| text.replace("\\\n", "");
                let joined: String = pieces.iter().map(|piece| piece.text.as_str()).collect();
                assert_eq!(
                    words(&joined),
                    words(&given),
                    "{name} {way} keeps every word"
                );
                let waited = pieces.iter().filter(|piece| piece.waited).count();
                assert!(
                    waited <= 1,
                    "{name} {way}: {waited} pieces parsed while waiting"
                );
                for piece in pieces {
                    if !parsed.insert(piece.text.clone()) {
                        continue;
                    }
                    let label = format!("{name} {way}, a piece of {} B", piece.text.len());
                    if piece.waited {
                        assert_eq!(check_for(&piece.text), Check::Waiting, "{label}");
                        let took = (0..3)
                            .map(|_| {
                                let start = std::time::Instant::now();
                                view_parse(&piece.text);
                                start.elapsed()
                            })
                            .min()
                            .unwrap_or_default();
                        assert!(took < waited_bound, "{label} took {took:?} while waiting");
                        slowest_waited = (took, label).max(slowest_waited);
                        continue;
                    }
                    let (send, took) = std::sync::mpsc::channel();
                    let text = piece.text;
                    let read = std::thread::Builder::new()
                        .stack_size(1024 * 1024)
                        .spawn(move || {
                            let start = std::time::Instant::now();
                            view_parse(&text);
                            let _ = send.send(start.elapsed());
                        })
                        .expect("a thread starts");
                    let took = took
                        .recv_timeout(away_bound)
                        .unwrap_or_else(|_| panic!("{label} took longer than {away_bound:?}"));
                    read.join().expect("the view's parse returns");
                    slowest_away = (took, label).max(slowest_away);
                }
            }
        }
        println!("slowest while waiting: {slowest_waited:?}");
        println!("slowest away: {slowest_away:?}");
    }

    #[test]
    fn prose_as_typed_is_never_typed_again() {
        for (name, text) in past_the_limits() {
            let given = plain_as_markdown(&text);
            for piece in pieces(&given) {
                assert!(
                    is_plain(&piece.text),
                    "{name}: {:?}",
                    &piece.text[..40.min(piece.text.len())]
                );
            }
        }
    }

    #[test]
    fn short_prose_with_few_marks_is_checked_while_the_window_waits() {
        assert_eq!(check_for("Plain *words* and $x$."), Check::Waiting);
        let marked = worst("[*", WAITED_MARKS + 2, 2000);
        assert_eq!(check_for(&marked), Check::Away);
        assert_eq!(check_for(&"word ".repeat(1000)), Check::Away);
        for mark in ["+ ", "> ", "1. "] {
            let items = format!("{}a\n", mark.repeat(16)).repeat(40);
            assert_eq!(check_for(&items), Check::Away, "{mark:?}");
        }
    }

    #[test]
    fn a_shell_lesson_and_a_price_list_keep_their_formulas() {
        let mut shell = String::from("The cost grows as $n^2$ here:");
        for command in ["ls", "cd src", "cargo build", "cargo test", "git status"] {
            shell += &format!(" $ {command} then $ echo $HOME and");
        }
        shell += " so $O(n)$ holds.";
        let prices = "Tea is $3, coffee $4, cake $5.50, bread $2, jam $6, milk $1, eggs $7, \
                      and $x = 3 + 4$ is the sum of the first two."
            .to_string();
        for (text, expected) in [(shell, ["n^2", "O(n)"]), (prices, ["x = 3 + 4", ""])] {
            let given = waited(&text).expect("it settles while the window waits");
            let found = formulas(&given);
            let expected: Vec<&str> = expected.into_iter().filter(|f| !f.is_empty()).collect();
            assert_eq!(found, expected, "{given}");
            assert_ne!(*given, plain_as_markdown(&text));
            assert!(
                given.contains("$ echo") || given.contains("\\$3"),
                "{given}"
            );
        }
    }

    #[test]
    fn a_dollar_cut_short_by_an_escaped_one_reads_as_written() {
        let given = holds("It costs $5 (\\$10);$ and $x = 1$.");
        assert_eq!(formulas(&given), ["x = 1"], "{given}");
        let given = escaped_for_view("A formula $\\text{cost } \\$5$ stays one.");
        assert_eq!(formulas(&given), ["\\text{cost } \\$5"], "{given}");
        assert_eq!(formulas(&holds("Then $2x + 1$ grows.")), ["2x + 1"]);
    }

    #[test]
    fn checks_away_from_the_window_run_one_at_a_time_newest_wanted_first() {
        let mut away = Away::default();
        assert!(away.want("a"), "the first wanted starts a check");
        assert!(!away.want("b"), "one start is enough for the frame");
        assert!(!away.want("a"));
        assert_eq!(away.start().as_deref(), Some("a"), "wanted last goes first");
        assert!(!away.want("c"), "nothing starts while one runs");
        assert_eq!(away.start(), None);
        away.done();
        assert_eq!(
            away.start(),
            None,
            "the frames ask again for what they draw"
        );
        for at in 0..100 {
            away.want(&at.to_string());
        }
        assert_eq!(away.start().as_deref(), Some("99"));
        away.done();
        assert!(!away.is_slow("x"));
        away.slowed("x");
        assert!(away.is_slow("x"));
        for at in 0..100 {
            away.slowed(&at.to_string());
        }
        assert!(!away.is_slow("x"), "older slow texts are forgotten");
    }
}
