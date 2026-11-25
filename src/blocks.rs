//! A message's text as blocks: prose, code, and the files it places. Surfaces draw the
//! blocks, so the text is read for its structure once, here, and the log keeps it as
//! written.

use serde::Serialize;

/// One block of a message, in the order it shows, with its part of the text exactly as
/// written. The sources of a message's blocks, in order, give back its text.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Block {
    #[serde(flatten)]
    pub part: Part,
    /// Empty for a file the text does not place.
    pub source: String,
}

/// What a block is.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Part {
    Prose {
        text: String,
    },
    /// A fenced or indented code block, with the info string after its opening fence as
    /// written, empty when there is none. A formula between lines of `$$`, or between `$$`
    /// on a line of its own, is one with the info string `math`, as a fenced `math` block is.
    Code {
        info: String,
        text: String,
    },
    /// One of the message's files, by its place among them, with the caption the text
    /// gives it.
    File {
        file: usize,
        caption: String,
    },
}

/// What the text holds before its files are matched to the lines that place them, each
/// with the index of its first line.
#[derive(Debug, PartialEq)]
enum Piece<'t> {
    Prose,
    Code { info: String, text: String },
    Place { caption: &'t str, name: &'t str },
}

/// A session's text as blocks. A placing line, outside code, quotes and list items, places
/// the first file of that name in `files`, the names of the message's files in their
/// order, that no line placed before. A line that places nothing is prose. The files the
/// text does not place follow its words, in order.
pub fn session(text: &str, files: &[&str]) -> Vec<Block> {
    let mut placed = vec![false; files.len()];
    let mut out: Vec<Block> = Vec::new();
    for (piece, source) in with_sources(text) {
        let part = match piece {
            Piece::Prose => Part::Prose {
                text: prose_text(source),
            },
            Piece::Code { info, text } => Part::Code { info, text },
            Piece::Place { caption, name } => {
                match (0..files.len()).find(|&index| files[index] == name && !placed[index]) {
                    Some(index) => {
                        placed[index] = true;
                        Part::File {
                            file: index,
                            caption: caption.to_string(),
                        }
                    }
                    None => Part::Prose {
                        text: prose_text(source),
                    },
                }
            }
        };
        match (out.last_mut(), part) {
            (
                Some(Block {
                    part: Part::Prose { text },
                    source: before,
                }),
                Part::Prose { .. },
            ) => {
                before.push_str(source);
                text.clear();
            }
            (_, part) => out.push(Block {
                part,
                source: source.to_string(),
            }),
        }
    }
    for block in &mut out {
        if let Part::Prose { text } = &mut block.part
            && text.is_empty()
        {
            *text = prose_text(&block.source);
        }
    }
    out.extend(unplaced(&placed));
    out
}

/// The learner's message as blocks: their words as they wrote them, then their files.
pub fn learner(text: &str, files: usize) -> Vec<Block> {
    let mut out = Vec::new();
    if !text.is_empty() {
        out.push(Block {
            part: Part::Prose {
                text: text.to_string(),
            },
            source: text.to_string(),
        });
    }
    out.extend(unplaced(&vec![false; files]));
    out
}

fn unplaced(placed: &[bool]) -> impl Iterator<Item = Block> + '_ {
    placed
        .iter()
        .enumerate()
        .filter(|(_, placed)| !**placed)
        .map(|(file, _)| Block {
            part: Part::File {
                file,
                caption: String::new(),
            },
            source: String::new(),
        })
}

/// The names the lines of a session's text place, in order, whether or not a file of the
/// message has that name.
pub fn placed(text: &str) -> Vec<&str> {
    pieces(text)
        .into_iter()
        .filter_map(|(_, piece)| match piece {
            Piece::Place { name, .. } => Some(name),
            _ => None,
        })
        .collect()
}

/// Prose as its source without the blank lines around it.
fn prose_text(source: &str) -> String {
    let lines: Vec<&str> = source.lines().collect();
    let first = lines.iter().position(|line| !line.trim().is_empty());
    let last = lines.iter().rposition(|line| !line.trim().is_empty());
    match (first, last) {
        (Some(first), Some(last)) => lines[first..=last].join("\n"),
        _ => String::new(),
    }
}

/// Each piece with its source: from its first line to the next piece's, the first piece
/// from the start of the text and the last to its end, so blank lines between pieces go
/// with the piece before them.
fn with_sources(text: &str) -> Vec<(Piece<'_>, &str)> {
    let starts: Vec<usize> = lines(text).map(|(start, _)| start).collect();
    let pieces = pieces(text);
    if pieces.is_empty() {
        return if text.is_empty() {
            Vec::new()
        } else {
            vec![(Piece::Prose, text)]
        };
    }
    let mut bounds: Vec<usize> = pieces.iter().map(|(line, _)| starts[*line]).collect();
    bounds[0] = 0;
    bounds.push(text.len());
    pieces
        .into_iter()
        .enumerate()
        .map(|(index, (_, piece))| (piece, &text[bounds[index]..bounds[index + 1]]))
        .collect()
}

/// Each line's start in the text, and the line without its line break.
fn lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    text.split_inclusive('\n').scan(0, |start, line| {
        let at = *start;
        *start += line.len();
        let line = line.strip_suffix('\n').unwrap_or(line);
        Some((at, line.strip_suffix('\r').unwrap_or(line)))
    })
}

/// The text as prose, code and placing lines, each with the index of its first line, read
/// a line at a time as CommonMark reads code blocks, quotes and list items.
///
/// A fence of three or more backticks or tildes, after at most three spaces, opens a block
/// that a fence of at least as many of the same character, also after at most three
/// spaces, closes. Lines indented four spaces or a tab are code when they start the text or
/// follow a blank line or a block, outside a list. A line that is `$$` opens a formula that
/// the next `$$` line closes, when that line is outside code as the lines between read with
/// the first `$$` as prose; a `$$` that nothing closes is prose. A line that is `$$`, a
/// formula and `$$` is a formula too. Each formula is code with the info string `math`. A
/// placing line is `![caption](name)` after at most three spaces with only spaces after it,
/// where the caption runs to the first `](` and the name is a file name: ASCII letters,
/// digits, `.`, `-` and `_`, not starting with `.` or `-`, its stem perhaps ending in `@2x`
/// or `@3x`.
///
/// A list item, and a quote, holds the lines after it that are indented to its content,
/// and a line of words that continues its paragraph. A line less indented that continues
/// no paragraph ends it, as does a quote, fence, heading, rule or formula line. Everything
/// in one is prose: its fences, formulas and placing lines too.
fn pieces(text: &str) -> Vec<(usize, Piece<'_>)> {
    let all: Vec<&str> = lines(text).map(|(_, line)| line).collect();
    let mut reader = Reader::new();
    let mut out = Vec::new();
    for index in 0..all.len() {
        reader.read(&all, index, true, &mut out);
    }
    reader.finish(&mut out);
    out
}

/// What the lines read so far leave open.
#[derive(Clone)]
struct Reader {
    /// The first line with words of the prose being read; blank lines before it go with
    /// the piece before.
    prose: Option<usize>,
    fenced: Option<Fenced>,
    indented: Option<(usize, Vec<String>)>,
    /// Blank lines met inside an indented block, which stay in it only if code follows.
    blanks: usize,
    previous_blank: bool,
    /// The column the content of each open list item starts at, the innermost last.
    items: Vec<usize>,
    quote: bool,
    /// The fence open in the quote: its character and how many of it.
    quote_fence: Option<(char, usize)>,
    /// The line before was words of a paragraph, which a line of words may continue.
    paragraph: bool,
    /// The first line of a formula between lines of two dollars.
    math: Option<usize>,
}

impl Reader {
    fn new() -> Reader {
        Reader {
            prose: None,
            fenced: None,
            indented: None,
            blanks: 0,
            previous_blank: false,
            items: Vec::new(),
            quote: false,
            quote_fence: None,
            paragraph: false,
            math: None,
        }
    }

    /// Reads line `index` of `all`. A `$$` line may open a formula only when `formulas`
    /// is set.
    fn read<'t>(
        &mut self,
        all: &[&'t str],
        index: usize,
        formulas: bool,
        out: &mut Vec<(usize, Piece<'t>)>,
    ) {
        let line = all[index];
        if let Some(first) = self.math {
            if is_dollars(line) {
                out.push((first, math_piece(all[first + 1..index].join("\n"))));
                self.math = None;
                self.previous_blank = false;
                self.paragraph = false;
            }
            return;
        }
        let column = indent(line);
        if let Some(block) = &mut self.fenced {
            if block.in_prose && column < block.base && !line.trim().is_empty() {
                self.fenced = None;
                self.paragraph = false;
            } else if column >= block.base
                && column - block.base < 4
                && closes(line.trim(), block.mark, block.count)
            {
                if let Some(block) = self.fenced.take()
                    && !block.in_prose
                {
                    out.push((block.first, block.into_piece()));
                }
                self.previous_blank = false;
                self.paragraph = false;
                return;
            } else {
                block.lines.push(strip_spaces(line, block.indent));
                return;
            }
        }
        if let Some((_, code)) = &mut self.indented {
            if line.trim().is_empty() {
                self.blanks += 1;
                return;
            }
            if let Some(more) = outdent(line) {
                code.extend(std::iter::repeat_n(String::new(), self.blanks));
                code.push(more.to_string());
                self.blanks = 0;
                return;
            }
            if let Some((first, code)) = self.indented.take() {
                out.push((
                    first,
                    Piece::Code {
                        info: String::new(),
                        text: code.join("\n"),
                    },
                ));
            }
            self.previous_blank = self.blanks > 0;
            self.blanks = 0;
        }
        if line.trim().is_empty() {
            self.previous_blank = true;
            self.quote = false;
            self.quote_fence = None;
            self.paragraph = false;
            return;
        }
        let words = line.trim_start();
        let opens = formulas && is_dollars(line) && self.closes_formula(all, index);
        let block_start = column < 4
            && (opening(words).is_some()
                || is_heading(line)
                || is_rule(line)
                || words.starts_with('>')
                || opens
                || one_line_formula(line).is_some());
        let held = self.items.last().is_some_and(|content| column >= *content);
        let open = self.quote || !self.items.is_empty();
        // A paragraph this line would only lazily continue is no paragraph the item breaks.
        let breaks = self.paragraph && !self.previous_blank && (held || !open);
        let item = !is_rule(line)
            && is_list_item(line)
            && column - self.container(column) < 4
            && (!breaks || interrupts(words));
        let lazy = self.paragraph && !self.previous_blank && !block_start && !item && !held;
        if !lazy {
            self.items.retain(|content| *content <= column);
        }
        let quoted = words.starts_with('>') && column - self.container(column) < 4;
        if item {
            self.items.push(content_column(line));
        }
        let was_quote = self.quote;
        self.quote = quoted || (self.quote && lazy);
        if !self.quote {
            self.quote_fence = None;
        }
        let after_blank = self.previous_blank;
        self.previous_blank = false;
        if self.quote || !self.items.is_empty() {
            if quoted {
                if !was_quote {
                    self.paragraph = false;
                }
                self.read_quote(line);
            } else if !lazy {
                self.read_item(line, index, item, after_blank);
            }
            self.prose.get_or_insert(index);
            return;
        }
        if !self.paragraph
            && let Some(code) = outdent(line)
        {
            flush(&mut self.prose, out);
            self.indented = Some((index, vec![code.to_string()]));
            return;
        }
        if column < 4
            && let Some((mark, count, info)) = opening(words)
        {
            flush(&mut self.prose, out);
            self.fenced = Some(Fenced {
                first: index,
                mark,
                count,
                base: 0,
                indent: column,
                info: info.trim().to_string(),
                lines: Vec::new(),
                in_prose: false,
            });
            return;
        }
        if column < 4
            && let Some(formula) = one_line_formula(line)
        {
            flush(&mut self.prose, out);
            out.push((index, math_piece(formula.to_string())));
            self.paragraph = false;
            return;
        }
        if opens {
            flush(&mut self.prose, out);
            self.math = Some(index);
            return;
        }
        if let Some((caption, name)) = placement(line) {
            flush(&mut self.prose, out);
            out.push((index, Piece::Place { caption, name }));
            self.paragraph = true;
            return;
        }
        self.prose.get_or_insert(index);
        self.paragraph = !is_heading(line) && !is_rule(line);
    }

    /// Whether the `$$` line at `index` opens a formula: the next `$$` line is outside
    /// code when the lines up to it are read with this one as prose.
    fn closes_formula(&self, all: &[&str], index: usize) -> bool {
        let Some(close) = (index + 1..all.len()).find(|&later| is_dollars(all[later])) else {
            return false;
        };
        let mut ahead = self.clone();
        let mut ignored = Vec::new();
        for later in index..close {
            ahead.read(all, later, false, &mut ignored);
        }
        match &ahead.fenced {
            Some(block) => block.in_prose && indent(all[close]) < block.base,
            None => true,
        }
    }

    /// The column the content of the innermost list item that holds a line at `column`
    /// starts at, 0 outside any.
    fn container(&self, column: usize) -> usize {
        self.items
            .iter()
            .rev()
            .find(|content| **content <= column)
            .copied()
            .unwrap_or(0)
    }

    /// Reads a line of the innermost list item, its first when `item` is set, for whether
    /// it opens a fence or holds words a later line may continue.
    fn read_item(&mut self, line: &str, index: usize, item: bool, after_blank: bool) {
        let Some(&content) = self.items.last() else {
            return;
        };
        let (inner, relative) = if item {
            let start = indent(line) + marker_width(line.trim_start()).unwrap_or(0);
            let rest = &line.trim_start()[start - indent(line)..];
            let spaces = indent_from(start, rest) - start;
            (rest.trim_start(), if spaces > 4 { spaces - 1 } else { 0 })
        } else {
            (line.trim_start(), indent(line) - content)
        };
        if relative >= 4 {
            self.paragraph &= !after_blank && !item;
            return;
        }
        if let Some((mark, count)) = contained_fence(inner) {
            self.fenced = Some(Fenced {
                first: index,
                mark,
                count,
                base: content,
                indent: content,
                info: String::new(),
                lines: Vec::new(),
                in_prose: true,
            });
            self.paragraph = false;
            return;
        }
        self.paragraph = !inner.is_empty() && !is_heading(inner) && !is_rule(inner);
    }

    /// Reads a line of a quote, for whether it opens or closes a fence or holds words a
    /// later line may continue.
    fn read_quote(&mut self, line: &str) {
        let mut inner = line;
        while let Some(rest) = inner.trim_start_matches(' ').strip_prefix('>') {
            inner = rest.strip_prefix(' ').unwrap_or(rest);
        }
        let words = inner.trim_start();
        if let Some((mark, count)) = self.quote_fence {
            if indent(inner) < 4 && closes(words, mark, count) {
                self.quote_fence = None;
            }
            self.paragraph = false;
        } else if indent(inner) < 4 {
            match contained_fence(words) {
                Some((mark, count)) => {
                    self.quote_fence = Some((mark, count));
                    self.paragraph = false;
                }
                None => {
                    self.paragraph = !words.is_empty() && !is_heading(words) && !is_rule(words);
                }
            }
        }
    }

    /// Ends what is still open at the end of the text.
    fn finish<'t>(mut self, out: &mut Vec<(usize, Piece<'t>)>) {
        if let Some(block) = self.fenced
            && !block.in_prose
        {
            out.push((block.first, block.into_piece()));
        }
        if let Some((first, code)) = self.indented {
            out.push((
                first,
                Piece::Code {
                    info: String::new(),
                    text: code.join("\n"),
                },
            ));
        }
        flush(&mut self.prose, out);
    }
}

/// A formula on its own line, given as a fenced block with the info string `math` gives it.
fn math_piece<'t>(formula: String) -> Piece<'t> {
    Piece::Code {
        info: "math".to_string(),
        text: formula,
    }
}

/// A line that opens or closes a formula: `$$` after at most three spaces.
fn is_dollars(line: &str) -> bool {
    indent(line) < 4 && line.trim() == "$$"
}

/// The formula of a line that is `$$`, the formula, and `$$`, with nothing else on it.
fn one_line_formula(line: &str) -> Option<&str> {
    let formula = line.trim().strip_prefix("$$")?.strip_suffix("$$")?.trim();
    (!formula.is_empty() && !formula.contains("$$")).then_some(formula)
}

/// A fenced code block being read: its first line, its fence's character and how many of
/// it, the column its container's content starts at and the fence's own, and its lines.
/// One inside a list item stays in the item's prose.
#[derive(Clone)]
struct Fenced {
    first: usize,
    mark: char,
    count: usize,
    base: usize,
    indent: usize,
    info: String,
    lines: Vec<String>,
    in_prose: bool,
}

impl Fenced {
    fn into_piece<'t>(self) -> Piece<'t> {
        Piece::Code {
            info: self.info,
            text: self.lines.join("\n"),
        }
    }
}

/// Ends the prose read so far, which began at line `prose`.
fn flush<'t>(prose: &mut Option<usize>, out: &mut Vec<(usize, Piece<'t>)>) {
    if let Some(first) = prose.take() {
        out.push((first, Piece::Prose));
    }
}

/// A line that opens a code block: three or more backticks or tildes, then the info
/// string. A backtick fence's info string holds no backtick.
fn opening(line: &str) -> Option<(char, usize, &str)> {
    let mark = line.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let count = line.chars().take_while(|c| *c == mark).count();
    let info = &line[count..];
    (count >= 3 && !(mark == '`' && info.contains('`'))).then_some((mark, count, info))
}

/// A line that opens a fence in a quote or a list item, its character and how many of it:
/// a code fence, or two or more dollars and words without one, which open a formula that
/// runs to a line of at least as many dollars or to the end of the quote or item.
fn contained_fence(line: &str) -> Option<(char, usize)> {
    if let Some((mark, count, _)) = opening(line) {
        return Some((mark, count));
    }
    let count = line.chars().take_while(|c| *c == '$').count();
    (count >= 2 && !line[count..].contains('$')).then_some(('$', count))
}

/// A line that closes a block opened with `count` of `mark`: at least as many, and
/// nothing after them, so a line such as "```rust" inside the block is code.
fn closes(line: &str, mark: char, count: usize) -> bool {
    let run = line.chars().take_while(|c| *c == mark).count();
    run >= count && line[run..].trim().is_empty()
}

/// The line without up to `spaces` of the spaces that start it.
fn strip_spaces(line: &str, spaces: usize) -> String {
    let leading = line.len() - line.trim_start_matches(' ').len();
    line[leading.min(spaces)..].to_string()
}

/// A heading: one to six `#` after at most three spaces, then a space or nothing.
fn is_heading(line: &str) -> bool {
    let words = line.trim_start();
    let marks = words.chars().take_while(|c| *c == '#').count();
    indent(line) < 4
        && (1..=6).contains(&marks)
        && words[marks..]
            .chars()
            .next()
            .is_none_or(|c| c == ' ' || c == '\t')
}

/// A rule: three or more of one of `-`, `*` and `_`, with spaces between them if any.
fn is_rule(line: &str) -> bool {
    let words: Vec<char> = line.chars().filter(|c| !c.is_whitespace()).collect();
    indent(line) < 4
        && words.len() >= 3
        && matches!(words[0], '-' | '*' | '_')
        && words.iter().all(|c| *c == words[0])
}

/// The caption and the name of a placing line: at most three spaces, `![`, the caption,
/// which runs to the first `](` and so may hold brackets but no `](`, a name of only ASCII
/// letters, digits, `.`, `-` and `_` that starts with none of `.` and `-` and may end its
/// stem in `@2x` or `@3x`, `)`, then only spaces.
fn placement(line: &str) -> Option<(&str, &str)> {
    let words = line.trim_start_matches(' ');
    if line.len() - words.len() > 3 {
        return None;
    }
    let inner = words
        .trim_end_matches(' ')
        .strip_prefix("![")?
        .strip_suffix(')')?;
    let (caption, name) = inner.split_once("](")?;
    let (bare, _) = crate::attach::split_scale(name);
    let plain = !bare.is_empty()
        && !bare.starts_with(['.', '-'])
        && bare
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    plain.then_some((caption.trim(), name))
}

/// How far a line is indented, a tab reaching the next multiple of four.
fn indent(line: &str) -> usize {
    indent_from(0, line)
}

/// The column past the spaces and tabs that start `text`, which starts at column `start`.
fn indent_from(start: usize, text: &str) -> usize {
    let mut column = start;
    for c in text.chars() {
        match c {
            ' ' => column += 1,
            '\t' => column += 4 - column % 4,
            _ => break,
        }
    }
    column
}

/// The line without its first four columns of indentation, if it has them.
fn outdent(line: &str) -> Option<&str> {
    if indent(line) < 4 {
        return None;
    }
    let mut column = 0;
    for (at, c) in line.char_indices() {
        if column >= 4 {
            return Some(&line[at..]);
        }
        column += if c == '\t' { 4 - column % 4 } else { 1 };
    }
    Some("")
}

/// A line that starts a list item: `-`, `*` or `+`, or a number and `.` or `)`, then a
/// space, a tab or nothing.
fn is_list_item(line: &str) -> bool {
    marker_width(line.trim_start()).is_some()
}

/// Whether the list item that starts `words` may start in the middle of a paragraph: it
/// holds words, and its marker is a bullet or the number 1.
fn interrupts(words: &str) -> bool {
    let width = marker_width(words).unwrap_or(0);
    !words[width..].trim().is_empty() && (width == 1 || words.starts_with('1') && width == 2)
}

/// How wide the list marker that starts `words` is.
fn marker_width(words: &str) -> Option<usize> {
    let digits = words.chars().take_while(char::is_ascii_digit).count();
    let width = match words.chars().next()? {
        '-' | '*' | '+' => 1,
        _ if (1..=9).contains(&digits) && words[digits..].starts_with(['.', ')']) => digits + 1,
        _ => return None,
    };
    let rest = &words[width..];
    (rest.is_empty() || rest.starts_with([' ', '\t'])).then_some(width)
}

/// The column a list item's content starts at: past its marker and the one to four spaces
/// after it, or one space past the marker when the item holds no words on that line or
/// they are indented code.
fn content_column(line: &str) -> usize {
    let words = line.trim_start();
    let width = marker_width(words).unwrap_or(0);
    let marker_end = indent(line) + width;
    let rest = &words[width..];
    let start = indent_from(marker_end, rest);
    if start - marker_end <= 4 && !rest.trim().is_empty() {
        start
    } else {
        marker_end + 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prose(text: &str) -> Part {
        Part::Prose { text: text.into() }
    }

    fn code(info: &str, text: &str) -> Part {
        Part::Code {
            info: info.into(),
            text: text.into(),
        }
    }

    fn file(index: usize, caption: &str) -> Part {
        Part::File {
            file: index,
            caption: caption.into(),
        }
    }

    /// The blocks of a session's text, without their sources, after checking that the
    /// sources give back the text.
    fn parts(text: &str, files: &[&str]) -> Vec<Part> {
        let blocks = session(text, files);
        let sources: String = blocks.iter().map(|block| block.source.as_str()).collect();
        assert_eq!(sources, text, "the sources give back the text");
        blocks.into_iter().map(|block| block.part).collect()
    }

    #[test]
    fn code_and_its_output_are_blocks_between_the_prose() {
        let body =
            "Look:\n\n```rust\nfn main() {}\n```\n\n```text\nerror[E0308]\n```\n\nThen this.";
        assert_eq!(
            parts(body, &[]),
            [
                prose("Look:"),
                code("rust", "fn main() {}"),
                code("text", "error[E0308]"),
                prose("Then this."),
            ]
        );
        assert_eq!(
            parts("```\na\n```\nand\n```\nb\n```", &[]),
            [code("", "a"), prose("and"), code("", "b")]
        );
    }

    #[test]
    fn a_blocks_text_is_its_lines_as_written() {
        let body = "Run:\n\n```console\n$ cargo build\n   Compiling demo\n\n```\n\n```make\nall:\n\tcc -o x x.c  \n```";
        assert_eq!(
            parts(body, &[]),
            [
                prose("Run:"),
                code("console", "$ cargo build\n   Compiling demo\n"),
                code("make", "all:\n\tcc -o x x.c  "),
            ]
        );
    }

    #[test]
    fn an_unclosed_fence_still_holds_its_code() {
        assert_eq!(
            parts("```rust\nlet x = 1;", &[]),
            [code("rust", "let x = 1;")]
        );
    }

    #[test]
    fn a_longer_fence_holds_a_shorter_one_and_tildes_fence_too() {
        let body = "````markdown\n```rust\nfn main() {}\n```\n````\n\nAfter.";
        assert_eq!(
            parts(body, &[]),
            [
                code("markdown", "```rust\nfn main() {}\n```"),
                prose("After."),
            ]
        );
        let heredoc = "```sh\ncat <<EOF\n```rust is text here\nEOF\n```";
        assert_eq!(
            parts(heredoc, &[]),
            [code("sh", "cat <<EOF\n```rust is text here\nEOF")],
            "a fence line with words after it does not close the block"
        );
        assert_eq!(parts("~~~\n```\n~~~", &[]), [code("", "```")]);
    }

    #[test]
    fn a_formula_between_lines_of_two_dollars_is_a_math_block() {
        let body = "The roots:\n\n$$\nx = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}\n$$\n\nSo two.";
        assert_eq!(
            parts(body, &[]),
            [
                prose("The roots:"),
                code("math", "x = \\frac{-b \\pm \\sqrt{b^2 - 4ac}}{2a}"),
                prose("So two."),
            ]
        );
        let aligned =
            "Then\n  $$  \n\\begin{aligned}\na &= b \\\\\n  &= c\n\\end{aligned}\n$$\nhence";
        assert_eq!(
            parts(aligned, &[]),
            [
                prose("Then"),
                code(
                    "math",
                    "\\begin{aligned}\na &= b \\\\\n  &= c\n\\end{aligned}"
                ),
                prose("hence"),
            ],
            "the lines between are the formula as written"
        );
    }

    #[test]
    fn two_dollars_around_a_formula_on_one_line_are_a_math_block() {
        assert_eq!(
            parts("Energy:\n$$ E = mc^2 $$\nand more.", &[]),
            [
                prose("Energy:"),
                code("math", "E = mc^2"),
                prose("and more.")
            ]
        );
        let inline = "Use $$E = mc^2$$ inline.\n$$a$$ and $$b$$\n$$ $$";
        assert_eq!(
            parts(inline, &[]),
            [prose(inline)],
            "only a line that is the formula and nothing else"
        );
    }

    #[test]
    fn a_fenced_math_block_and_a_dollar_block_are_the_same_block() {
        let fenced = session("```math\n\\sum_{i=1}^n i\n```", &[]);
        let dollars = session("$$\n\\sum_{i=1}^n i\n$$", &[]);
        assert_eq!(fenced[0].part, dollars[0].part);
        assert_eq!(dollars[0].source, "$$\n\\sum_{i=1}^n i\n$$");
    }

    #[test]
    fn two_dollars_inside_code_are_code() {
        let body = "```tex\n$$\nx\n$$\n```\n\nThen:\n\n    $$\n    y\n    $$";
        assert_eq!(
            parts(body, &[]),
            [
                code("tex", "$$\nx\n$$"),
                prose("Then:"),
                code("", "$$\ny\n$$"),
            ]
        );
    }

    #[test]
    fn two_dollars_that_never_close_are_prose() {
        let body = "Costs:\n$$\nfive of them\n\n```sh\necho $$\n```";
        assert_eq!(
            parts(body, &[]),
            [prose("Costs:\n$$\nfive of them"), code("sh", "echo $$")]
        );
    }

    #[test]
    fn two_dollars_in_a_quote_or_a_list_item_stay_in_it() {
        for body in ["> $$\n> x\n> $$", "- A step\n  $$\n  x\n  $$"] {
            assert_eq!(parts(body, &[]), [prose(body)], "{body:?}");
        }
    }

    #[test]
    fn lines_indented_after_a_blank_line_are_code_unless_they_continue_a_list() {
        let body = "Try:\n\n    let x = 1;\n\n\tlet y = x;\n\nThen.\n    still prose\n\n- an item\n\n    more of the item";
        assert_eq!(
            parts(body, &[]),
            [
                prose("Try:"),
                code("", "let x = 1;\n\nlet y = x;"),
                prose("Then.\n    still prose\n\n- an item\n\n    more of the item"),
            ]
        );
    }

    #[test]
    fn a_line_that_places_a_file_is_a_block_of_its_own() {
        let body = "Here is the circuit.\n![The circuit, switch open](circuit.svg)\nWhat flows?\n\n\
                    \x20 ![](plot_1.png)  \n\
                    ![V[out] against f [Hz]](bode.png)";
        assert_eq!(
            parts(body, &["plot_1.png", "circuit.svg", "bode.png"]),
            [
                prose("Here is the circuit."),
                file(1, "The circuit, switch open"),
                prose("What flows?"),
                file(0, ""),
                file(2, "V[out] against f [Hz]"),
            ]
        );
    }

    #[test]
    fn a_placing_line_has_at_most_three_spaces_before_it_and_only_spaces_after() {
        let body = "One.\n   ![three spaces](a.png)   \nTwo.\n    ![four spaces](b.png)\n\
                    ![a tab after](c.png)\t\n![words after](d.png) here\n![no name]()";
        assert_eq!(
            parts(body, &["a.png", "b.png", "c.png", "d.png"]),
            [
                prose("One."),
                file(0, "three spaces"),
                prose(
                    "Two.\n    ![four spaces](b.png)\n![a tab after](c.png)\t\n\
                     ![words after](d.png) here\n![no name]()"
                ),
                file(1, ""),
                file(2, ""),
                file(3, ""),
            ]
        );
    }

    #[test]
    fn a_placing_line_in_a_quote_or_a_list_item_is_prose() {
        let files = ["a.png"];
        for body in [
            "> ![quoted](a.png)",
            "> A quote\n![lazy, still the quote](a.png)",
            "- ![an item](a.png)",
            "- An item\n![lazy, still the item](a.png)",
            "- An item\n\n  ![in the item](a.png)",
            "1. A step\n   ![in the step](a.png)",
        ] {
            assert_eq!(parts(body, &files), [prose(body), file(0, "")], "{body:?}");
        }
        assert_eq!(
            parts("- An item\n\n![after the list](a.png)", &files),
            [prose("- An item"), file(0, "after the list")]
        );
        assert_eq!(
            parts("> A quote\n\n![after the quote](a.png)", &files),
            [prose("> A quote"), file(0, "after the quote")]
        );
    }

    #[test]
    fn files_the_text_does_not_place_follow_the_words_in_their_order() {
        let body = "Two recordings and a plot.\n\n![The plot](plot.png)\n\nListen to both.";
        assert_eq!(
            parts(body, &["low.ogg", "plot.png", "high.ogg"]),
            [
                prose("Two recordings and a plot."),
                file(1, "The plot"),
                prose("Listen to both."),
                file(0, ""),
                file(2, ""),
            ]
        );
    }

    #[test]
    fn a_placement_in_code_of_a_file_not_attached_or_placed_before_stays_text() {
        let body = "```markdown\n![shown](plot.png)\n```\n\
                    ![elsewhere](other.png)\n\
                    See ![inline](plot.png) here.\n\
                    ![first](plot.png)\n\
                    ![again](plot.png)\n\
                    ![unclosed](plot.png";
        assert_eq!(
            parts(body, &["plot.png"]),
            [
                code("markdown", "![shown](plot.png)"),
                prose("![elsewhere](other.png)\nSee ![inline](plot.png) here."),
                file(0, "first"),
                prose("![again](plot.png)\n![unclosed](plot.png"),
            ]
        );
        assert_eq!(
            placed(body),
            ["other.png", "plot.png", "plot.png"],
            "what a session's message is checked against"
        );
    }

    #[test]
    fn a_line_that_places_nothing_reads_as_prose_from_any_log() {
        let older = "Look at this:\n![a picture never sent](gone.png)\n\n![](also-gone.png)";
        assert_eq!(parts(older, &[]), [prose(older)]);
        assert_eq!(parts("", &[]), []);
        assert_eq!(parts("\n\n", &[]), [prose("")]);
        let words = "![mine](plot.png)";
        assert_eq!(learner(words, 0)[0].part, prose(words));
    }

    #[test]
    fn the_sources_in_order_give_back_the_text() {
        let texts = [
            "\n\nLead.\n\n\n```rust\nx\n```\n\n\n    code\n\n![p](p.png)\n\nend\n\n",
            "a\r\nb\r\n\r\n```\r\nc\r\n```\r\n",
            "```\nunclosed\n\n",
            "    only code",
            "![p](p.png)",
        ];
        for text in texts {
            parts(text, &["p.png"]);
        }
        let blocks = session("![p](p.png)\n\nWords.", &["p.png", "q.pdf"]);
        assert_eq!(blocks[0].source, "![p](p.png)\n\n");
        assert_eq!(blocks[2].source, "", "a file the text does not place");
    }

    #[test]
    fn the_learners_words_are_one_block_whatever_they_hold() {
        let words = "```rust\nfn f() {}\n```\n![mine](plot.png)";
        let blocks = learner(words, 2);
        let found: Vec<&Part> = blocks.iter().map(|block| &block.part).collect();
        assert_eq!(found, [&prose(words), &file(0, ""), &file(1, "")]);
        assert_eq!(blocks[0].source, words);
        assert_eq!(learner("", 1).len(), 1);
    }

    #[test]
    fn blocks_read_as_json_by_their_kind() {
        let blocks = session(
            "```rust\nfn f() {}\n```\n![The plot](plot.png)",
            &["plot.png"],
        );
        assert_eq!(
            serde_json::to_value(blocks).unwrap(),
            serde_json::json!([
                {"kind": "code", "info": "rust", "text": "fn f() {}", "source": "```rust\nfn f() {}\n```\n"},
                {"kind": "file", "file": 0, "caption": "The plot", "source": "![The plot](plot.png)"},
            ])
        );
    }

    #[test]
    fn a_list_or_a_quote_ends_where_markdown_ends_it() {
        let files = ["plot.png"];
        for (body, before) in [
            (
                "- item\n```rust\nlet x = 1;\n```\n![The plot](plot.png)",
                "- item",
            ),
            (
                "> quote\n```rust\nlet x = 1;\n```\n![The plot](plot.png)",
                "> quote",
            ),
        ] {
            assert_eq!(
                parts(body, &files),
                [
                    prose(before),
                    code("rust", "let x = 1;"),
                    file(0, "The plot")
                ],
                "{body:?}"
            );
        }
        assert_eq!(
            parts("- item\n## Heading\n![The plot](plot.png)", &files),
            [prose("- item\n## Heading"), file(0, "The plot")]
        );
        assert_eq!(
            parts("> quote\n---\n![The plot](plot.png)", &files),
            [prose("> quote\n---"), file(0, "The plot")]
        );
        assert_eq!(
            parts("- item\n$$\nx^2\n$$\n![The plot](plot.png)", &files),
            [prose("- item"), code("math", "x^2"), file(0, "The plot")],
            "two dollars end a list as a fence does"
        );
        assert_eq!(
            parts("- item\nmore of it\n![lazy](plot.png)", &files),
            [prose("- item\nmore of it\n![lazy](plot.png)"), file(0, "")],
            "a line of words after an item still continues it"
        );
    }

    #[test]
    fn a_fence_opens_and_closes_only_with_at_most_three_spaces_before_it() {
        let files = ["plot.png"];
        let shown = "````markdown\n    ```\n![leaked?](plot.png)\n````";
        assert_eq!(
            parts(shown, &files),
            [
                code("markdown", "    ```\n![leaked?](plot.png)"),
                file(0, "")
            ],
            "a fence indented four spaces does not close the block"
        );
        let after_words = "Words\n    ```rust\nfn f() {}";
        assert_eq!(parts(after_words, &[]), [prose(after_words)]);
        assert_eq!(
            parts("   ```sh\n   echo hi\n     two\n   ```", &[]),
            [code("sh", "echo hi\n  two")],
            "lines lose as much indentation as the opening fence had"
        );
        assert_eq!(
            parts("   $$\nx\n   $$", &[]),
            [code("math", "x")],
            "two dollars too"
        );
    }

    #[test]
    fn a_placing_line_is_one_picture_and_nothing_else() {
        let files = ["a.png", "b.png"];
        for body in [
            "![first](a.png) ![second](b.png)",
            "![first](a.png) see [docs](https://example.com)",
            "![a](b) c](a.png)",
            "![x](a b.png)",
            "![x](caf\u{e9}.png)",
            "![x](sub/a.png)",
        ] {
            assert_eq!(
                parts(body, &files),
                [prose(body), file(0, ""), file(1, "")],
                "{body:?}"
            );
            assert!(placed(body).is_empty(), "{body:?} is not refused");
        }
        assert_eq!(
            parts("![V[out] against f [Hz]](a.png)", &files),
            [file(0, "V[out] against f [Hz]"), file(1, "")]
        );
    }

    #[test]
    fn indented_code_that_starts_with_a_list_marker_is_code() {
        assert_eq!(
            parts(
                "A diff:\n\n    - old\n    + new\n\nAnd:\n\n    * p = 1;\n    1. x",
                &[]
            ),
            [
                prose("A diff:"),
                code("", "- old\n+ new"),
                prose("And:"),
                code("", "* p = 1;\n1. x"),
            ]
        );
    }

    #[test]
    fn a_fence_in_a_list_item_and_a_tab_after_a_marker_stay_in_the_list() {
        let list = "- An item\n\n  ```rust\n  let x = 1;\n  ```\n- Next";
        assert_eq!(parts(list, &[]), [prose(list)]);
        let numbered = "1. Run:\n   ```sh\n   cargo build\n   ```\n2. Then";
        assert_eq!(parts(numbered, &[]), [prose(numbered)]);
        let tabbed = "-\tAn item\n![a](a.png)";
        assert_eq!(parts(tabbed, &["a.png"]), [prose(tabbed), file(0, "")]);
        let unclosed = "- Step\n  ```\n  code\n\nAfter.\n![a](a.png)";
        assert_eq!(
            parts(unclosed, &["a.png"]),
            [prose("- Step\n  ```\n  code\n\nAfter."), file(0, "a")],
            "a line less indented than the item ends it and the fence it never closed"
        );
    }

    #[test]
    fn two_dollars_close_only_outside_code() {
        let body = "Costs:\n$$\nfive\n\n```tex\n$$\nx\n$$\n```\n![a](a.png)";
        assert_eq!(
            parts(body, &["a.png"]),
            [
                prose("Costs:\n$$\nfive"),
                code("tex", "$$\nx\n$$"),
                file(0, "a")
            ]
        );
        let tildes = "$$\nfive\n~~~\n$$\n~~~\n$$\ny\n$$";
        assert_eq!(
            parts(tildes, &[]),
            [prose("$$\nfive"), code("", "$$"), code("math", "y")],
            "two dollars after the fence open a formula of their own"
        );
    }

    #[test]
    fn a_list_item_or_a_quote_ends_where_markdown_ends_it() {
        let files = ["a.png"];
        assert_eq!(
            parts("- item\n> quote\n\n  ![a](a.png)", &files),
            [prose("- item\n> quote"), file(0, "a")],
            "a quote ends the list"
        );
        let code_in_item = "- item\n\n      - old\n\n  ![in list](a.png)";
        assert_eq!(
            parts(code_in_item, &files),
            [prose(code_in_item), file(0, "")],
            "a list marker in the item's indented code starts no item"
        );
        assert_eq!(
            parts("- # Heading\n![a](a.png)", &files),
            [prose("- # Heading"), file(0, "a")],
            "a heading in an item is no paragraph to continue"
        );
        assert_eq!(
            parts("> # Heading\n![a](a.png)", &files),
            [prose("> # Heading"), file(0, "a")]
        );
        assert_eq!(
            parts("- item\n  ```rust\n  x\n```\n![a](a.png)", &files),
            [
                prose("- item\n  ```rust\n  x"),
                code("", "![a](a.png)"),
                file(0, "")
            ],
            "a fence at the margin ends the item and its fence, and opens one of its own"
        );
        assert_eq!(
            parts("> ```\n![a](a.png)", &files),
            [prose("> ```"), file(0, "a")],
            "a fence in a quote is no paragraph to continue"
        );
    }

    #[test]
    fn a_formula_in_a_quote_or_a_list_item_is_no_paragraph_to_continue() {
        let files = ["a.png"];
        for inside in [
            "> $$\n> x\n> $$",
            "- item\n  $$\n  x\n  $$",
            "> $$\n> x",
            "- item\n  $$\n  x",
            "> words\n> $$\n> x\n> $$",
            "- $$\n  x\n  $$",
            "> $$$\n> x\n> $$",
            "> $$ meta\n> x\n> $$$",
            "> $$\n> x\n> $$ not a close",
        ] {
            let body = format!("{inside}\n![a](a.png)");
            assert_eq!(
                parts(&body, &files),
                [prose(inside), file(0, "a")],
                "{body:?}"
            );
        }
        for paragraph in ["> $$x$$", "> $$ a $ b", "- item\n  $$x$$"] {
            let body = format!("{paragraph}\n![a](a.png)");
            assert_eq!(
                parts(&body, &files),
                [prose(&body), file(0, "")],
                "{body:?}"
            );
        }
    }

    #[test]
    fn code_and_items_start_where_markdown_starts_them() {
        let files = ["a.png"];
        assert_eq!(
            parts("> # Quote\n    code", &[]),
            [prose("> # Quote"), code("", "code")],
            "indented code may follow anything but a paragraph"
        );
        assert_eq!(
            parts("![a](a.png)\n    more", &files),
            [file(0, "a"), prose("    more")],
            "a placing line is a paragraph's line, which an indented line continues"
        );
        assert_eq!(
            parts("Words\n2. not an item\n![a](a.png)", &files),
            [prose("Words\n2. not an item"), file(0, "a")],
            "only an item numbered 1 or bulleted breaks a paragraph"
        );
        assert_eq!(
            parts("10. item\n    ```\n    ```\n![a](a.png)", &files),
            [prose("10. item\n    ```\n    ```"), file(0, "a")],
            "a fence indented to the item's content is in the item"
        );
        let nested = "- a\n  - b\n\n  ![in the outer item](a.png)";
        assert_eq!(parts(nested, &files), [prose(nested), file(0, "")]);
        assert_eq!(
            parts("1. a\n  b\n$$\nx\n$$", &[]),
            [prose("1. a\n  b"), code("math", "x")],
            "a formula breaks a paragraph it would only lazily continue"
        );
    }

    #[test]
    fn a_placing_name_is_a_file_name() {
        for body in [
            "![a](.)",
            "![a](..)",
            "![a](.hidden.png)",
            "![a](-x.png)",
            "![a](me@home.png)",
            "![a](plot@4x.png)",
            "![a](plot@2x)",
            "![a](@2x.png)",
        ] {
            assert_eq!(parts(body, &[]), [prose(body)], "{body:?}");
            assert!(placed(body).is_empty(), "{body:?} is not refused");
        }
        assert_eq!(placed("![a](a-b.c.png)"), ["a-b.c.png"]);
        assert_eq!(
            placed("![a](plot@2x.png)\n![b](plot@3x.png)"),
            ["plot@2x.png", "plot@3x.png"]
        );
    }

    #[test]
    fn joining_many_lines_that_place_nothing_takes_time_in_proportion() {
        let body = "![x](gone.png)\n".repeat(20_000);
        let started = std::time::Instant::now();
        let blocks = session(&body, &[]);
        assert_eq!(blocks.len(), 1);
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
    }
}
