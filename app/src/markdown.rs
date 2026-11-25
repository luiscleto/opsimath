//! What opsi split a message into, as the app draws it: prose, code figures and files; and
//! the learner's words as Markdown that shows them exactly as typed. No GPUI here.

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
    /// One of the message's files, by its place among them, with the caption the text
    /// gives it.
    File {
        index: usize,
        caption: String,
    },
}

/// What opsi split, as the app draws it: code blocks with nothing between them share one
/// figure, and a block of a kind this app does not know is its source, as prose.
pub fn figures(split: &[TextBlock]) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    for block in split {
        match block {
            TextBlock::Prose { text } => out.push(Block::Prose(text.clone())),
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

pub fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

/// The learner's words, shown exactly as typed: every character Markdown could read as
/// markup is escaped, and each line break is kept.
pub fn plain_as_markdown(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (index, line) in text.lines().enumerate() {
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

#[cfg(test)]
mod tests {
    use super::{Block, Part, copied_text, figures, message_blocks, plain_as_markdown};
    use crate::views::{Message, TextBlock};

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
}
