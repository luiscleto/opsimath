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
/// the next such line closes, and a line that is `$$`, a formula and `$$` is one; each is
/// code with the info string `math`, and a `$$` that nothing closes is prose. A placing line
/// is `![caption](name)` after at most three spaces with only spaces after it, where the
/// caption runs to the first `](` and the name holds only ASCII letters, digits, `.`, `-`
/// and `_`.
///
/// A list item, and a quote, holds the lines after it that are indented to its content,
/// and a line of words that continues its paragraph; a blank line followed by a line less
/// indented, or a fence, heading, rule or `$$` line, ends it. Everything in one is prose:
/// its fences, formulas and placing lines too.
fn pieces(text: &str) -> Vec<(usize, Piece<'_>)> {
    let mut out = Vec::new();
    // The first line with words of the prose being read; blank lines before it go with
    // the piece before.
    let mut prose: Option<usize> = None;
    let mut fenced: Option<Fenced> = None;
    let mut indented: Option<(usize, Vec<String>)> = None;
    // Blank lines met inside an indented block, which stay in it only if code follows.
    let mut blanks = 0;
    // The line before was blank, or there was none, or it ended a block.
    let mut after_break = true;
    let mut previous_blank = false;
    // The column the content of the open list item starts at.
    let mut list: Option<usize> = None;
    let mut quote = false;
    // The line before was words of a paragraph, which a line of words may continue.
    let mut paragraph = false;
    let all: Vec<&str> = lines(text).map(|(_, line)| line).collect();
    // A formula between lines of two dollars: its first line and its lines so far.
    let mut math: Option<(usize, Vec<&str>)> = None;
    for (index, line) in all.iter().copied().enumerate() {
        if let Some((_, formula)) = &mut math {
            if is_dollars(line) {
                if let Some((first, formula)) = math.take() {
                    out.push((first, math_piece(formula.join("\n"))));
                }
                after_break = true;
                previous_blank = false;
                paragraph = false;
            } else {
                formula.push(line);
            }
            continue;
        }
        if let Some(block) = &mut fenced {
            let column = indent(line);
            let closing = column >= block.base
                && column - block.base < 4
                && closes(line.trim(), block.mark, block.count);
            if !closing {
                block.lines.push(strip_spaces(line, block.indent));
                continue;
            }
            if let Some(block) = fenced.take()
                && !block.in_prose
            {
                out.push((block.first, block.into_piece()));
                after_break = true;
            }
            previous_blank = false;
            paragraph = false;
            continue;
        }
        if let Some((_, code)) = &mut indented {
            if line.trim().is_empty() {
                blanks += 1;
                continue;
            }
            if let Some(more) = outdent(line) {
                code.extend(std::iter::repeat_n(String::new(), blanks));
                code.push(more.to_string());
                blanks = 0;
                continue;
            }
            if let Some((first, code)) = indented.take() {
                out.push((
                    first,
                    Piece::Code {
                        info: String::new(),
                        text: code.join("\n"),
                    },
                ));
            }
            after_break = blanks > 0;
            previous_blank = blanks > 0;
            blanks = 0;
        }
        if line.trim().is_empty() {
            after_break = true;
            previous_blank = true;
            quote = false;
            paragraph = false;
            continue;
        }
        let column = indent(line);
        let block_start = column < 4
            && (opening(line.trim_start()).is_some()
                || is_heading(line)
                || is_rule(line)
                || line.trim() == "$$"
                || one_line_formula(line).is_some());
        let lazy = paragraph && !previous_blank && !block_start;
        let item = !is_rule(line) && (column < 4 || list.is_some()) && is_list_item(line);
        if item {
            list = Some(content_column(line));
        } else if list.is_some_and(|content| column < content && !lazy) {
            list = None;
        }
        let quoted = column < 4 && line.trim_start().starts_with('>');
        quote = quoted || (quote && lazy);
        previous_blank = false;
        if let Some(content) = list.filter(|_| !quote) {
            if !item
                && column >= content
                && column - content < 4
                && let Some((mark, count, _)) = opening(line.trim_start())
            {
                fenced = Some(Fenced {
                    first: index,
                    mark,
                    count,
                    base: content,
                    indent: column,
                    info: String::new(),
                    lines: Vec::new(),
                    in_prose: true,
                });
                paragraph = false;
            } else {
                paragraph = true;
            }
            prose.get_or_insert(index);
            after_break = false;
            continue;
        }
        if quote || list.is_some() {
            prose.get_or_insert(index);
            after_break = false;
            paragraph = true;
            continue;
        }
        if after_break && let Some(code) = outdent(line) {
            flush(&mut prose, &mut out);
            indented = Some((index, vec![code.to_string()]));
            continue;
        }
        if column < 4
            && let Some((mark, count, info)) = opening(line.trim_start())
        {
            flush(&mut prose, &mut out);
            fenced = Some(Fenced {
                first: index,
                mark,
                count,
                base: 0,
                indent: column,
                info: info.trim().to_string(),
                lines: Vec::new(),
                in_prose: false,
            });
            continue;
        }
        if column < 4 {
            if let Some(formula) = one_line_formula(line) {
                flush(&mut prose, &mut out);
                out.push((index, math_piece(formula.to_string())));
                after_break = true;
                paragraph = false;
                continue;
            }
            if is_dollars(line) && all[index + 1..].iter().any(|later| is_dollars(later)) {
                flush(&mut prose, &mut out);
                math = Some((index, Vec::new()));
                continue;
            }
        }
        if let Some((caption, name)) = placement(line) {
            flush(&mut prose, &mut out);
            out.push((index, Piece::Place { caption, name }));
            after_break = true;
            paragraph = false;
            continue;
        }
        prose.get_or_insert(index);
        after_break = false;
        paragraph = !is_heading(line) && !is_rule(line);
    }
    if let Some(block) = fenced
        && !block.in_prose
    {
        out.push((block.first, block.into_piece()));
    }
    if let Some((first, code)) = indented {
        out.push((
            first,
            Piece::Code {
                info: String::new(),
                text: code.join("\n"),
            },
        ));
    }
    flush(&mut prose, &mut out);
    out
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
/// letters, digits, `.`, `-` and `_`, `)`, then only spaces.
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
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_'));
    plain.then_some((caption.trim(), name))
}

/// How far a line is indented, a tab reaching the next multiple of four.
fn indent(line: &str) -> usize {
    let mut column = 0;
    for c in line.chars() {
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

/// The column a list item's content starts at: past its marker and the space after it.
fn content_column(line: &str) -> usize {
    let words = line.trim_start();
    indent(line) + marker_width(words).unwrap_or(0) + 1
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
            [prose(unclosed), file(0, "")],
            "a fence the item never closes runs to the end, as Markdown reads it"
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
