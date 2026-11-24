//! Splitting a message into prose and code figures, and setting the learner's words as
//! Markdown that shows them exactly as typed. No GPUI here.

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
}

pub fn blocks(body: &str) -> Vec<Block> {
    let mut out: Vec<Block> = Vec::new();
    let mut prose = String::new();
    // The part being read, and its fence: the character and how many of it.
    let mut code: Option<(Part, char, usize)> = None;
    for line in body.lines() {
        let trimmed = line.trim_start();
        match &mut code {
            None => match opening(trimmed) {
                Some((mark, count, label)) => {
                    if !prose.trim().is_empty() {
                        out.push(Block::Prose(prose.trim_matches('\n').to_string()));
                    }
                    prose.clear();
                    let part = Part {
                        label: label.trim().to_string(),
                        code: String::new(),
                    };
                    code = Some((part, mark, count));
                }
                None => {
                    prose.push_str(line);
                    prose.push('\n');
                }
            },
            Some((_, mark, count)) if closes(trimmed, *mark, *count) => {
                if let Some((mut part, _, _)) = code.take() {
                    part.code.pop();
                    match out.last_mut() {
                        Some(Block::Code(parts)) => parts.push(part),
                        _ => out.push(Block::Code(vec![part])),
                    }
                }
            }
            Some((part, _, _)) => {
                part.code.push_str(line);
                part.code.push('\n');
            }
        }
    }
    if let Some((mut part, _, _)) = code {
        part.code.pop();
        out.push(Block::Code(vec![part]));
    }
    if !prose.trim().is_empty() {
        out.push(Block::Prose(prose.trim_matches('\n').to_string()));
    }
    out
}

/// A line that opens a code block: three or more backticks or tildes, then the label.
/// A backtick fence's label holds no backtick, as in CommonMark.
pub fn opening(line: &str) -> Option<(char, usize, &str)> {
    let mark = line.chars().next().filter(|c| *c == '`' || *c == '~')?;
    let count = line.chars().take_while(|c| *c == mark).count();
    let label = &line[count..];
    (count >= 3 && !(mark == '`' && label.contains('`'))).then_some((mark, count, label))
}

/// A line that closes a block opened with `count` of `mark`: at least as many, and
/// nothing after them; a line such as "```rust" inside the block is code.
pub fn closes(line: &str, mark: char, count: usize) -> bool {
    let run = line.chars().take_while(|c| *c == mark).count();
    run >= count && line[run..].trim().is_empty()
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
    use super::{Block, Part, blocks, copied_text, plain_as_markdown};

    #[test]
    fn copy_takes_a_parts_text_as_written_without_its_last_line_breaks() {
        let body = "Run:\n\n```console\n$ cargo build\n   Compiling demo\n\n```\n\n```text\nerror[E0308]: mismatched types\n```";
        let found = blocks(body);
        let [Block::Prose(_), Block::Code(parts)] = found.as_slice() else {
            panic!("one figure after the prose");
        };
        assert_eq!(copied_text(&parts[0]), "$ cargo build\n   Compiling demo");
        assert_eq!(copied_text(&parts[1]), "error[E0308]: mismatched types");
        let tabs = Part {
            label: "make".into(),
            code: "all:\n\tcc -o x x.c  \n".into(),
        };
        assert_eq!(copied_text(&tabs), "all:\n\tcc -o x x.c  ");
    }

    #[test]
    fn code_and_its_output_share_one_figure() {
        let body =
            "Look:\n\n```rust\nfn main() {}\n```\n\n```text\nerror[E0308]\n```\n\nThen this.";
        let found = blocks(body);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0], Block::Prose("Look:".into()));
        let Block::Code(parts) = &found[1] else {
            panic!("{found:?}")
        };
        assert_eq!(parts.len(), 2);
        assert_eq!(parts[0].label, "rust");
        assert_eq!(parts[0].code, "fn main() {}");
        assert_eq!(parts[1].code, "error[E0308]");
        assert_eq!(found[2], Block::Prose("Then this.".into()));
    }

    #[test]
    fn prose_between_code_blocks_splits_the_figures() {
        let body = "```\na\n```\nand\n```\nb\n```";
        let found = blocks(body);
        assert!(matches!(
            &found[..],
            [Block::Code(_), Block::Prose(_), Block::Code(_)]
        ));
    }

    #[test]
    fn an_unclosed_fence_still_shows_its_code() {
        assert_eq!(
            blocks("```rust\nlet x = 1;"),
            [Block::Code(vec![Part {
                label: "rust".into(),
                code: "let x = 1;".into()
            }])]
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

    #[test]
    fn a_longer_fence_holds_a_shorter_one_and_tildes_fence_too() {
        let body = "````markdown\n```rust\nfn main() {}\n```\n````\n\nAfter.";
        assert_eq!(
            blocks(body),
            [
                Block::Code(vec![Part {
                    label: "markdown".into(),
                    code: "```rust\nfn main() {}\n```".into()
                }]),
                Block::Prose("After.".into()),
            ]
        );
        let heredoc = "```sh\ncat <<EOF\n```rust is text here\nEOF\n```";
        assert_eq!(
            blocks(heredoc),
            [Block::Code(vec![Part {
                label: "sh".into(),
                code: "cat <<EOF\n```rust is text here\nEOF".into()
            }])],
            "a fence line with words after it does not close the block"
        );
        assert_eq!(
            blocks("~~~\n```\n~~~"),
            [Block::Code(vec![Part {
                label: String::new(),
                code: "```".into()
            }])]
        );
    }
}
