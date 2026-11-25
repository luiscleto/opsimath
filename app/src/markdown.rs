//! What opsi split a message into, as the app draws it: prose, code figures, hints and
//! files; the callouts a session's prose may hold; and words as typed, as the window
//! draws them and as Markdown that reads as nothing else. No GPUI here.

use crate::views::{Message, TextBlock};

/// One code block of a figure: its info string and its text.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub label: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Block {
    Prose(String),
    /// Code blocks with nothing between them share one figure, such as code and the
    /// compiler's answer to it.
    Code(Vec<Part>),
    /// A formula on its own line, as LaTeX: a code block with the info string `math`.
    Math(String),
    /// One of the message's files, by its place among them, with the caption the text
    /// gives it.
    File {
        index: usize,
        caption: String,
    },
    /// A code block whose info string is `hint`: Markdown the learner opens when they ask.
    Hint(Hint),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    /// Its place among the message's hints, when it has more than one.
    pub number: Option<usize>,
    pub text: String,
}

impl Hint {
    /// The words of the row that opens it.
    pub fn opener(&self) -> String {
        match self.number {
            Some(number) => format!("Show hint {number}"),
            None => "Show hint".to_string(),
        }
    }

    /// What it is called once open.
    pub fn title(&self) -> String {
        match self.number {
            Some(number) => format!("Hint {number}"),
            None => "Hint".to_string(),
        }
    }
}

fn is_hint(info: &str) -> bool {
    info.eq_ignore_ascii_case("hint")
}

/// A quote that opens with `[!note]`, `[!tip]` or `[!warning]` on a line of its own, as
/// GitHub writes its alerts, is a callout of that kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Callout {
    Note,
    Tip,
    Warning,
}

impl Callout {
    /// Each marker a quote may open with, and the callout it draws as.
    pub const MARKERS: [(&str, Callout); 5] = [
        ("note", Callout::Note),
        ("important", Callout::Note),
        ("tip", Callout::Tip),
        ("warning", Callout::Warning),
        ("caution", Callout::Warning),
    ];

    pub fn title(self) -> &'static str {
        match self {
            Callout::Note => "Note",
            Callout::Tip => "Tip",
            Callout::Warning => "Warning",
        }
    }
}

/// What opsi split, as the app draws it: code blocks with nothing between them share one
/// figure, a formula or a hint is a block of its own, hints numbered when there are several,
/// and a block of a kind this app does not know is its source, as prose.
pub fn figures(split: &[TextBlock]) -> Vec<Block> {
    let hints = split
        .iter()
        .filter(|block| matches!(block, TextBlock::Code { info, .. } if is_hint(info)))
        .count();
    let mut out: Vec<Block> = Vec::new();
    for block in split {
        match block {
            TextBlock::Prose { text } => out.push(Block::Prose(text.clone())),
            TextBlock::Code { info, text } if is_hint(info) => {
                let before = out.iter().filter(|b| matches!(b, Block::Hint(_))).count();
                out.push(Block::Hint(Hint {
                    number: (hints > 1).then_some(before + 1),
                    text: text.clone(),
                }));
            }
            TextBlock::Code { info, text } if info == "math" => out.push(Block::Math(text.clone())),
            TextBlock::Code { info, text } => {
                let part = Part {
                    label: info.clone(),
                    code: text.clone(),
                };
                match out.last_mut() {
                    Some(Block::Code(parts)) => parts.push(part),
                    _ => out.push(Block::Code(vec![part])),
                }
            }
            TextBlock::File { file, caption } => out.push(Block::File {
                index: *file,
                caption: caption.clone(),
            }),
            TextBlock::Other { source } => {
                if !source.trim().is_empty() {
                    out.push(Block::Prose(source.clone()));
                }
            }
        }
    }
    out
}

/// A session's message as the app draws it: the blocks opsi gives, or from an opsi that
/// gives none, its text as prose and then its files.
pub fn message_blocks(message: &Message) -> Vec<Block> {
    if let Some(split) = &message.blocks {
        return figures(split);
    }
    let mut out = Vec::new();
    if !message.text.trim().is_empty() {
        out.push(Block::Prose(message.text.clone()));
    }
    out.extend((0..message.attachments.len()).map(|index| Block::File {
        index,
        caption: String::new(),
    }));
    out
}

/// What a part's Copy button puts on the clipboard: its text as written, without the
/// line breaks that end it.
pub fn copied_text(part: &Part) -> &str {
    part.code.trim_end_matches(['\n', '\r'])
}

/// What Copy puts on the clipboard for what is selected in the window: all of it, spaces
/// at either end too, but not the line break the text view adds after the last paragraph
/// it copies from. None when nothing is, or a text box has the keys, whose own Copy takes
/// its own selection.
pub fn copied_selection(selected: &str, in_text_box: bool) -> Option<String> {
    let selected = selected.strip_suffix('\n').unwrap_or(selected);
    (!in_text_box && !selected.is_empty()).then(|| selected.to_string())
}

pub fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// The lines of `text` as Markdown reads them: each ends at `\n`, `\r\n` or a bare `\r`,
/// and, as with `str::lines`, a last line break ends the last line rather than starting
/// an empty one.
pub fn lines(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = (!text.is_empty()).then_some(text);
    std::iter::from_fn(move || {
        let text = rest?;
        let Some(end) = text.find(['\n', '\r']) else {
            rest = None;
            return Some(text);
        };
        let ending = if text[end..].starts_with("\r\n") {
            2
        } else {
            1
        };
        rest = Some(&text[end + ending..]).filter(|rest| !rest.is_empty());
        Some(&text[..end])
    })
}

/// Whether `text` is words as `plain_as_markdown` gives them: every ASCII mark escaped, a
/// line ended only by a backslash before a line feed, and no line opening with a space or
/// a tab. The parser reads such text as words and line breaks, and nothing else.
pub fn is_plain(text: &str) -> bool {
    let mut chars = text.chars();
    let mut line_starts = true;
    while let Some(c) = chars.next() {
        if line_starts && matches!(c, ' ' | '\t') {
            return false;
        }
        line_starts = false;
        match c {
            '\\' => match chars.next() {
                Some('\n') => line_starts = true,
                Some(next) if next.is_ascii_punctuation() => {}
                _ => return false,
            },
            '\n' | '\r' => return false,
            c if c.is_ascii_punctuation() => return false,
            _ => {}
        }
    }
    true
}

/// Words as typed, as Markdown that reads as those words and their line breaks and
/// nothing else: every character Markdown could read as markup is escaped, and each line
/// break is kept.
pub fn plain_as_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (index, line) in lines(text).enumerate() {
        if index > 0 {
            out.push_str("\\\n");
        }
        // Markdown drops the spaces that open a line and the line that holds nothing;
        // no-break spaces keep the learner's indentation and blank lines.
        let words = line.trim_start_matches([' ', '\t']);
        for c in line[..line.len() - words.len()].chars() {
            let width = if c == '\t' { 4 } else { 1 };
            out.extend(std::iter::repeat_n('\u{a0}', width));
        }
        if line.is_empty() {
            out.push('\u{a0}');
        }
        for c in words.chars() {
            if c.is_ascii_punctuation() {
                out.push('\\');
            }
            out.push(c);
        }
    }
    out
}

/// Words as typed, as Markdown the text view draws as they were typed: one fenced code
/// block, whose text the parser keeps as it is, every space, tab and blank line, with each
/// line ending a line feed.
pub fn typed_as_markdown(text: &str) -> String {
    if text.is_empty() {
        return String::new();
    }
    let fence = "`".repeat(longest_backtick_run(text).max(2) + 1);
    let mut out = String::with_capacity(text.len() + 2 * fence.len() + 2);
    out.push_str(&fence);
    for line in lines(text) {
        out.push('\n');
        out.push_str(line);
    }
    if text.ends_with(['\n', '\r']) {
        out.push('\n');
    }
    out.push('\n');
    out.push_str(&fence);
    out
}

/// The most bytes and lines in one piece of words as typed: the view parses a piece within
/// them quickly.
const PIECE_BYTES: usize = 64 * 1024;
const PIECE_LINES: usize = 2048;

/// `text` in pieces of at most `PIECE_BYTES` and `PIECE_LINES` lines, each ending after a
/// line ending, so that together they are the text. A line longer than a piece is cut
/// within it.
pub fn typed_pieces(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let (mut end, mut count) = (0, 0);
        while end < rest.len() && count < PIECE_LINES {
            let next = match rest[end..].find(['\n', '\r']) {
                Some(at) if rest[end + at..].starts_with("\r\n") => end + at + 2,
                Some(at) => end + at + 1,
                None => rest.len(),
            };
            if next > PIECE_BYTES {
                if end == 0 {
                    end = rest.floor_char_boundary(PIECE_BYTES);
                }
                break;
            }
            end = next;
            count += 1;
        }
        let (piece, after) = rest.split_at(end);
        rest = after;
        Some(piece)
    })
}

#[cfg(test)]
mod tests {
    use super::{
        Block, Callout, Hint, Part, copied_selection, copied_text, figures, is_plain,
        message_blocks, plain_as_markdown, typed_as_markdown, typed_pieces,
    };
    use crate::viewed::escaped_for_view;
    use crate::views::{Message, TextBlock};
    use markdown::mdast::Node;

    fn code(info: &str, text: &str) -> TextBlock {
        TextBlock::Code {
            info: info.into(),
            text: text.into(),
        }
    }

    fn part(label: &str, code: &str) -> Part {
        Part {
            label: label.into(),
            code: code.into(),
        }
    }

    #[test]
    fn code_blocks_with_nothing_between_share_one_figure() {
        let split = [
            TextBlock::Prose {
                text: "Look:".into(),
            },
            code("rust", "fn main() {}"),
            code("text", "error[E0308]"),
            TextBlock::File {
                file: 0,
                caption: "The plot".into(),
            },
            code("", "a"),
            code("sh", "b"),
        ];
        assert_eq!(
            figures(&split),
            [
                Block::Prose("Look:".into()),
                Block::Code(vec![
                    part("rust", "fn main() {}"),
                    part("text", "error[E0308]")
                ]),
                Block::File {
                    index: 0,
                    caption: "The plot".into()
                },
                Block::Code(vec![part("", "a"), part("sh", "b")]),
            ]
        );
    }

    fn hint(number: Option<usize>, text: &str) -> Block {
        Block::Hint(Hint {
            number,
            text: text.into(),
        })
    }

    #[test]
    fn a_hint_is_a_block_of_its_own_beside_code() {
        let split = [
            code("rust", "let x = 1;"),
            code("hint", "Look at the type."),
            code("text", "error"),
        ];
        assert_eq!(
            figures(&split),
            [
                Block::Code(vec![part("rust", "let x = 1;")]),
                hint(None, "Look at the type."),
                Block::Code(vec![part("text", "error")]),
            ]
        );
    }

    #[test]
    fn several_hints_in_one_message_are_numbered_in_order() {
        let split = [
            code("hint", "First."),
            TextBlock::Prose {
                text: "Between.".into(),
            },
            code("Hint", "Second."),
        ];
        assert_eq!(
            figures(&split),
            [
                hint(Some(1), "First."),
                Block::Prose("Between.".into()),
                hint(Some(2), "Second."),
            ]
        );
    }

    #[test]
    fn a_hint_says_how_to_open_it_and_what_it_is() {
        let one = Hint {
            number: None,
            text: String::new(),
        };
        let second = Hint {
            number: Some(2),
            text: String::new(),
        };
        assert_eq!(
            (one.opener(), one.title()),
            ("Show hint".into(), "Hint".into())
        );
        assert_eq!(
            (second.opener(), second.title()),
            ("Show hint 2".into(), "Hint 2".into())
        );
    }

    #[test]
    fn githubs_five_alerts_draw_as_three_callouts() {
        let kind = |marker: &str| {
            Callout::MARKERS
                .iter()
                .find(|(name, _)| *name == marker)
                .map(|(_, kind)| *kind)
        };
        assert_eq!(kind("note"), Some(Callout::Note));
        assert_eq!(kind("important"), Some(Callout::Note));
        assert_eq!(kind("tip"), Some(Callout::Tip));
        assert_eq!(kind("warning"), Some(Callout::Warning));
        assert_eq!(kind("caution"), Some(Callout::Warning));
        assert_eq!(Callout::MARKERS.len(), 5);
        assert_eq!(
            [Callout::Note, Callout::Tip, Callout::Warning].map(Callout::title),
            ["Note", "Tip", "Warning"]
        );
    }

    #[test]
    fn the_learners_words_never_open_a_callout_or_a_quote() {
        let typed = plain_as_markdown("> [!warning]\n> mains\n   > [!tip]");
        for line in typed.split('\n') {
            let start = line.trim_start_matches([' ', '\u{a0}']);
            assert!(!start.starts_with('>'), "{line:?} opens a quote");
        }
        assert!(!typed.contains("[!"));
    }

    #[test]
    fn a_formula_is_a_block_of_its_own_between_code_figures() {
        let split = [
            code("rust", "let x = 1;"),
            code("math", "x = 1"),
            code("text", "ok"),
            code("math", "\\frac{a}{b}"),
            code("math", "c"),
            code("sh", "run"),
        ];
        assert_eq!(
            figures(&split),
            [
                Block::Code(vec![part("rust", "let x = 1;")]),
                Block::Math("x = 1".into()),
                Block::Code(vec![part("text", "ok")]),
                Block::Math("\\frac{a}{b}".into()),
                Block::Math("c".into()),
                Block::Code(vec![part("sh", "run")]),
            ]
        );
    }

    #[test]
    fn the_learners_words_hold_no_formula_whatever_they_typed() {
        for words in ["Ohm says $V = IR$.", "$x$", "costs $5 and $x$"] {
            let markdown = plain_as_markdown(words);
            assert!(
                !markdown.contains(" $") && !markdown.starts_with('$'),
                "{markdown:?}"
            );
            assert_eq!(
                escaped_for_view(&markdown),
                markdown,
                "every dollar is escaped"
            );
        }
    }

    #[test]
    fn a_block_of_a_kind_the_app_does_not_know_shows_its_source_as_prose() {
        let split = [
            code("", "a"),
            TextBlock::Other {
                source: "| a | b |\n".into(),
            },
            code("", "b"),
        ];
        assert_eq!(
            figures(&split),
            [
                Block::Code(vec![part("", "a")]),
                Block::Prose("| a | b |\n".into()),
                Block::Code(vec![part("", "b")]),
            ]
        );
    }

    #[test]
    fn from_an_opsi_that_splits_nothing_the_text_is_prose_and_the_files_follow() {
        let json = r#"{"id":"m3","ts":"2026-11-24T17:07:00Z","session":"t2","role":"tutor","kind":"say",
            "text":"```rust\nfn f() {}\n```",
            "attachments":[{"name":"a.png","size":1,"type":"image/png"},{"name":"b.pdf","size":1,"type":"application/pdf"}]}"#;
        let message: Message = serde_json::from_str(json).unwrap();
        assert_eq!(
            message_blocks(&message),
            [
                Block::Prose("```rust\nfn f() {}\n```".into()),
                Block::File {
                    index: 0,
                    caption: String::new()
                },
                Block::File {
                    index: 1,
                    caption: String::new()
                },
            ]
        );
    }

    #[test]
    fn copy_takes_a_parts_text_as_written_without_its_last_line_breaks() {
        assert_eq!(
            copied_text(&part("console", "$ cargo build\n   Compiling demo\n")),
            "$ cargo build\n   Compiling demo"
        );
        assert_eq!(
            copied_text(&part("make", "all:\n\tcc -o x x.c  \n")),
            "all:\n\tcc -o x x.c  "
        );
    }

    /// What the view's parser reads in `given`: the words it draws as one text, which it
    /// folds nothing of, or nothing.
    fn read_back(given: &str) -> Option<String> {
        let tree = crate::viewed::tree(given).expect("the view's parser reads it");
        match tree.children().map(Vec::as_slice) {
            Some([Node::Code(code)]) if code.lang.is_none() && code.meta.is_none() => {
                Some(code.value.clone())
            }
            Some([]) => None,
            other => panic!("{given:?} reads as more than words: {other:?}"),
        }
    }

    #[test]
    fn words_as_typed_reach_the_view_as_one_text_it_folds_nothing_of() {
        for typed in [
            "size      run 1    run 2\n10        0.4 ms   0.5 ms",
            "    indented\n\tafter a tab\ntrailing   \nend.",
            "a\n\n\nb",
            "\n\nafter blank lines\n\n",
            " \t mixed \t ",
            "tab\tin\tthe middle",
            "```\nnot a fence\n```",
            "a `b` c ``d`` ````",
            "~~~\nnot a fence either",
            "# no heading\n> no quote\n- no item\n1. no list\n    no code",
            "$x$ and ![a](b.png) and <b>x</b> and https://example.com and \\*",
            "a\r\nb\rc",
            "x\u{a0}y   \u{e9}",
            "-->  ->  =>",
            "\n",
        ] {
            let given = typed_as_markdown(typed);
            let expected = typed.replace("\r\n", "\n").replace('\r', "\n");
            assert_eq!(
                read_back(&given).as_deref(),
                Some(expected.as_str()),
                "{typed:?} as {given:?}"
            );
        }
        assert_eq!(read_back(&typed_as_markdown("")), None);
    }

    #[test]
    fn words_as_typed_come_in_pieces_the_view_parses_quickly() {
        let lines = "a  b\r\n".repeat(5000);
        let long = "word ".repeat(30_000) + "\u{e9}";
        for text in [lines.as_str(), long.as_str(), "short\n", ""] {
            let pieces: Vec<&str> = typed_pieces(text).collect();
            assert_eq!(pieces.concat(), text);
            for piece in &pieces {
                assert!(piece.len() <= 64 * 1024, "{} B", piece.len());
                assert!(super::lines(piece).count() <= 2048);
            }
        }
        assert_eq!(typed_pieces(&lines).count(), 3);
        assert!(typed_pieces(&lines).all(|piece| piece.ends_with("\r\n")));
    }

    #[test]
    fn copy_gives_what_was_selected_spaces_and_all() {
        let selected = "    indented\n\tand a tab  \n";
        let copied = Some("    indented\n\tand a tab  ".to_string());
        assert_eq!(copied_selection(selected, false), copied);
        assert_eq!(
            copied_selection("Write lin\n", false),
            Some("Write lin".into())
        );
        assert_eq!(copied_selection("", false), None);
        assert_eq!(copied_selection(selected, true), None);
    }

    #[test]
    fn the_learners_words_escape_every_markup_character() {
        assert_eq!(
            plain_as_markdown("*a* `b`\n# c"),
            "\\*a\\* \\`b\\`\\\n\\# c"
        );
    }

    #[test]
    fn the_learners_indentation_and_blank_lines_stay() {
        assert_eq!(
            plain_as_markdown("fn f() {\n    1\n}"),
            "fn f\\(\\) \\{\\\n\u{a0}\u{a0}\u{a0}\u{a0}1\\\n\\}"
        );
        assert_eq!(plain_as_markdown("a\n\nb"), "a\\\n\u{a0}\\\nb");
    }

    #[test]
    fn every_line_ending_the_parser_reads_ends_a_line_of_the_learners_words() {
        let typed = "a\n    one\r\n    two\r    three\r\r\n\n";
        assert_eq!(
            plain_as_markdown(typed),
            plain_as_markdown(&typed.replace("\r\n", "\n").replace('\r', "\n"))
        );
        let given = plain_as_markdown("a\r\r    code\r> quote\r- item");
        let tree = crate::viewed::tree(&given).expect("the view's parser reads it");
        let root = tree.children().expect("a root holds blocks");
        assert_eq!(root.len(), 1, "{given:?} reads as one paragraph: {root:?}");
    }

    #[test]
    fn words_as_typed_are_plain_and_markdown_is_not() {
        for typed in [
            "",
            "a",
            "error[E0308]: mismatched types\n --> src/main.rs:4:5\n  |\n4 |     let x: u8 = \"a\";\n  |            --   ^^^ expected `u8`",
            "> [!note]\n> $x$ and ![a](b.png)",
            "  indented\n\n\tand a tab",
            "a\r\nb\rc\\",
            "\\",
            "1. one\n- two\n***\n<b>x</b>\n    code",
        ] {
            let plain = plain_as_markdown(typed);
            assert!(is_plain(&plain), "{typed:?} as typed is {plain:?}");
        }
        for markdown in [
            "*a*",
            "  a",
            "a\nb",
            "a\\\n  b",
            "[x](https://example.com)",
            "\\a",
            "a\\",
            "$x$",
            "a\r\\b",
        ] {
            assert!(!is_plain(markdown), "{markdown:?}");
        }
    }
}
