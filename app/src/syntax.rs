//! Colours for code figures: keywords, strings, numbers, comments and types in code, and
//! the parts of a compiler's message that matter. A small lexer of its own, so the app
//! carries no grammars. No GPUI here; thread.rs turns tokens into colours.

use std::ops::Range;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Token {
    Keyword,
    Type,
    String,
    Number,
    Comment,
    /// "error[E0308]" and the carets under the code it points at.
    Error,
    Warning,
    /// "help" and "note".
    Help,
    /// The line numbers, bars and arrow down the left of a compiler's message, and a
    /// terminal's prompt.
    Gutter,
    /// The program a shell command runs.
    Command,
    /// A shell command's option, such as `--bare`.
    Flag,
    /// A shell variable, such as `$HOME`, and the name an assignment sets.
    Variable,
}

/// What a language looks like to the lexer.
struct Language {
    keywords: &'static [&'static str],
    types: &'static [&'static str],
    line_comment: &'static [&'static str],
    block_comment: Option<(&'static str, &'static str)>,
    /// Quotes that open a string.
    quotes: &'static [char],
    /// `'` opens a character: one character or one escape, so a lifetime is not one.
    chars: bool,
    /// A name that starts with a capital is a type.
    capital_types: bool,
}

const RUST: Language = Language {
    keywords: &[
        "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else", "enum",
        "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move",
        "mut", "pub", "ref", "return", "self", "Self", "static", "struct", "super", "trait",
        "true", "type", "unsafe", "use", "where", "while",
    ],
    types: &[
        "bool", "char", "f32", "f64", "i8", "i16", "i32", "i64", "i128", "isize", "str", "u8",
        "u16", "u32", "u64", "u128", "usize",
    ],
    line_comment: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"'],
    chars: true,
    capital_types: true,
};

const GO: Language = Language {
    keywords: &[
        "break",
        "case",
        "chan",
        "const",
        "continue",
        "default",
        "defer",
        "else",
        "fallthrough",
        "false",
        "for",
        "func",
        "go",
        "goto",
        "if",
        "import",
        "interface",
        "map",
        "nil",
        "package",
        "range",
        "return",
        "select",
        "struct",
        "switch",
        "true",
        "type",
        "var",
    ],
    types: &[
        "any",
        "bool",
        "byte",
        "complex64",
        "complex128",
        "error",
        "float32",
        "float64",
        "int",
        "int8",
        "int16",
        "int32",
        "int64",
        "rune",
        "string",
        "uint",
        "uint8",
        "uint16",
        "uint32",
        "uint64",
        "uintptr",
    ],
    line_comment: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '`'],
    chars: true,
    capital_types: false,
};

const PYTHON: Language = Language {
    keywords: &[
        "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
        "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
        "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise", "return",
        "try", "while", "with", "yield",
    ],
    types: &[
        "bool", "bytes", "dict", "float", "int", "list", "object", "set", "str", "tuple",
    ],
    line_comment: &["#"],
    block_comment: None,
    quotes: &['"', '\''],
    chars: false,
    capital_types: true,
};

const C_LIKE: Language = Language {
    keywords: &[
        "break",
        "case",
        "catch",
        "class",
        "const",
        "continue",
        "default",
        "delete",
        "do",
        "else",
        "enum",
        "export",
        "extends",
        "false",
        "finally",
        "for",
        "function",
        "if",
        "import",
        "interface",
        "let",
        "new",
        "null",
        "private",
        "protected",
        "public",
        "return",
        "static",
        "struct",
        "switch",
        "this",
        "throw",
        "true",
        "try",
        "typedef",
        "var",
        "void",
        "while",
    ],
    types: &[
        "boolean", "char", "double", "float", "int", "long", "number", "short", "string",
        "unsigned",
    ],
    line_comment: &["//"],
    block_comment: Some(("/*", "*/")),
    quotes: &['"', '\'', '`'],
    chars: false,
    capital_types: true,
};

/// Words a shell reads as its own, not as a program to run.
const SHELL_KEYWORDS: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in",
    "local", "return", "then", "until", "while",
];

const TOML: Language = Language {
    keywords: &["false", "true"],
    types: &[],
    line_comment: &["#"],
    block_comment: None,
    quotes: &['"', '\''],
    chars: false,
    capital_types: false,
};

/// The word of a figure's label that names its language: a name, or a file's extension.
fn label_word(label: &str) -> String {
    let word = label.split_whitespace().next().unwrap_or("");
    word.rsplit_once('.')
        .map_or(word, |(_, extension)| extension)
        .to_ascii_lowercase()
}

/// A label for a terminal, whose output may hold a compiler's.
fn terminal(label: &str) -> bool {
    matches!(
        label_word(label).as_str(),
        "sh" | "bash" | "zsh" | "shell" | "console"
    )
}

/// How a figure's label says to read its code.
enum Reading {
    Code(&'static Language),
    Shell,
}

/// The language a figure's label names, by name or by a file's extension.
fn language(label: &str) -> Option<Reading> {
    if terminal(label) {
        return Some(Reading::Shell);
    }
    code_language(label).map(Reading::Code)
}

fn code_language(label: &str) -> Option<&'static Language> {
    match label_word(label).as_str() {
        "rust" | "rs" => Some(&RUST),
        "go" | "golang" => Some(&GO),
        "python" | "py" => Some(&PYTHON),
        "c" | "h" | "cpp" | "cc" | "hpp" | "c++" | "java" | "js" | "javascript" | "ts"
        | "typescript" | "jsx" | "tsx" | "kotlin" | "kt" | "swift" | "cs" | "csharp" => {
            Some(&C_LIKE)
        }
        "toml" => Some(&TOML),
        _ => None,
    }
}

/// The coloured spans of one code block, as byte ranges. Code in a programming language
/// its label names is read in that language. A terminal's commands are read as shell
/// commands, and what it printed, like anything else, as a compiler's message when it
/// holds one; code in a language the lexer does not know stays plain.
pub fn tokens(label: &str, code: &str) -> Vec<(Range<usize>, Token)> {
    match language(label) {
        Some(Reading::Code(language)) => lex(language, code),
        Some(Reading::Shell) => terminal_lines(code),
        None if compiler_output(code) => compiler(code),
        None => Vec::new(),
    }
}

/// A terminal's lines. When some line starts with a `$ ` prompt, those lines are commands
/// and the rest is what they printed; otherwise every line is a command, unless the
/// block is a compiler's message.
fn terminal_lines(code: &str) -> Vec<(Range<usize>, Token)> {
    let prompted = code.lines().any(|line| line.starts_with("$ "));
    if !prompted && compiler_output(code) {
        return compiler(code);
    }
    let mut out = Vec::new();
    let mut offset = 0;
    let mut continued = false;
    for line in code.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        if !prompted {
            continued = shell_line(body, offset, continued, &mut out);
        } else if let Some(command) = body.strip_prefix("$ ") {
            out.push((offset..offset + 1, Token::Gutter));
            continued = shell_line(command, offset + 2, false, &mut out);
        } else if continued {
            continued = shell_line(body, offset, true, &mut out);
        } else {
            out.extend(
                compiler(body)
                    .into_iter()
                    .map(|(range, token)| (range.start + offset..range.end + offset, token)),
            );
        }
        offset += line.len();
    }
    out
}

/// One line of shell, whose text starts at `offset` in the block. `continued` says the
/// line before ended in a backslash, so this one carries on its command. Returns whether
/// this line ends in one.
fn shell_line(
    line: &str,
    offset: usize,
    continued: bool,
    out: &mut Vec<(Range<usize>, Token)>,
) -> bool {
    let mut command = !continued;
    let mut index = 0;
    while index < line.len() {
        let rest = &line[index..];
        let Some(c) = rest.chars().next() else { break };
        let at = offset + index;
        if c.is_whitespace() {
            index += c.len_utf8();
            continue;
        }
        if c == '#' {
            out.push((at..offset + line.len(), Token::Comment));
            break;
        }
        if matches!(c, ';' | '|' | '&' | '(' | ')' | '{' | '}' | '<' | '>') {
            command = matches!(c, ';' | '|' | '&' | '(' | '{');
            index += 1;
            continue;
        }
        let end = word_end(rest);
        let word = &rest[..end];
        if command {
            match word.split_once('=') {
                Some((name, _)) if is_name(name) => {
                    out.push((at..at + name.len(), Token::Variable));
                    word_parts(&word[name.len() + 1..], at + name.len() + 1, out);
                }
                _ if SHELL_KEYWORDS.contains(&word) => out.push((at..at + end, Token::Keyword)),
                _ if word.starts_with(['"', '\'', '$']) => {
                    word_parts(word, at, out);
                    command = false;
                }
                _ => {
                    out.push((at..at + end, Token::Command));
                    command = false;
                }
            }
        } else if word.starts_with('-') && word.len() > 1 {
            let flag = word.find('=').unwrap_or(word.len());
            out.push((at..at + flag, Token::Flag));
            word_parts(&word[flag..], at + flag, out);
        } else if SHELL_KEYWORDS.contains(&word) {
            out.push((at..at + end, Token::Keyword));
            command = matches!(
                word,
                "then" | "do" | "else" | "elif" | "if" | "while" | "until"
            );
        } else {
            word_parts(word, at, out);
        }
        index += end;
    }
    line.trim_end().ends_with('\\')
}

/// Where a shell word that opens `text` ends: at a space or an operator outside quotes.
fn word_end(text: &str) -> usize {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (index, c) in text.char_indices() {
        if escaped {
            escaped = false;
        } else if c == '\\' && quote != Some('\'') {
            escaped = true;
        } else if let Some(q) = quote {
            if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c.is_whitespace() || matches!(c, ';' | '|' | '&' | '(' | ')' | '<' | '>') {
            return index;
        }
    }
    text.len()
}

/// The strings and variables inside one shell word that starts at `offset`.
fn word_parts(word: &str, offset: usize, out: &mut Vec<(Range<usize>, Token)>) {
    let mut index = 0;
    while index < word.len() {
        let rest = &word[index..];
        let Some(c) = rest.chars().next() else { break };
        let at = offset + index;
        if c == '"' || c == '\'' {
            let end = string_end(rest, c).unwrap_or(rest.len());
            out.push((at..at + end, Token::String));
            index += end;
        } else if c == '$' {
            let end = variable_end(rest);
            if end > 1 {
                out.push((at..at + end, Token::Variable));
            }
            index += end;
        } else {
            index += c.len_utf8();
        }
    }
}

/// Where a variable that opens `text` with `$` ends: `$NAME`, `${…}`, `$1` or `$?`.
fn variable_end(text: &str) -> usize {
    let after = &text[1..];
    if after.starts_with('{') {
        return after.find('}').map_or(text.len(), |close| close + 2);
    }
    if after.starts_with(|c: char| c.is_ascii_digit() || "?@#*!$-".contains(c)) {
        return 2;
    }
    1 + after
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(after.len())
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn compiler_output(code: &str) -> bool {
    code.lines().any(|line| {
        let line = line.trim_start();
        line.starts_with("error[")
            || line.starts_with("error:")
            || line.starts_with("warning:")
            || line.starts_with("warning[")
            || line.starts_with("--> ")
    })
}

fn lex(language: &Language, code: &str) -> Vec<(Range<usize>, Token)> {
    let mut out = Vec::new();
    let mut chars = code.char_indices().peekable();
    let mut previous: Option<char> = None;
    while let Some((start, c)) = chars.next() {
        let rest = &code[start..];
        if language.line_comment.iter().any(|m| rest.starts_with(m)) {
            let end = rest.find('\n').map_or(code.len(), |n| start + n);
            out.push((start..end, Token::Comment));
            skip_to(&mut chars, end);
            previous = None;
            continue;
        }
        if let Some((open, close)) = language.block_comment
            && rest.starts_with(open)
        {
            let end = rest[open.len()..]
                .find(close)
                .map_or(code.len(), |n| start + open.len() + n + close.len());
            out.push((start..end, Token::Comment));
            skip_to(&mut chars, end);
            previous = None;
            continue;
        }
        let literal = if c == '\'' && language.chars {
            char_end(rest)
        } else if language.quotes.contains(&c) {
            string_end(rest, c)
        } else {
            None
        };
        if let Some(end) = literal {
            out.push((start..start + end, Token::String));
            skip_to(&mut chars, start + end);
            previous = None;
            continue;
        }
        let after_name = previous.is_some_and(|p| p.is_alphanumeric() || p == '_');
        if c.is_ascii_digit() && !after_name {
            let mut end = start + 1;
            let bytes = code.as_bytes();
            while end < code.len() {
                let b = bytes[end];
                let decimal = b == b'.' && bytes.get(end + 1).is_some_and(u8::is_ascii_digit);
                if b.is_ascii_alphanumeric() || b == b'_' || decimal {
                    end += 1;
                } else {
                    break;
                }
            }
            out.push((start..end, Token::Number));
            skip_to(&mut chars, end);
            previous = Some('0');
            continue;
        }
        if (c.is_alphabetic() || c == '_') && !after_name {
            let end = rest
                .find(|n: char| !(n.is_alphanumeric() || n == '_'))
                .map_or(code.len(), |n| start + n);
            let word = &code[start..end];
            let token = if language.keywords.contains(&word) {
                Some(Token::Keyword)
            } else if language.types.contains(&word)
                || (language.capital_types && word.starts_with(|f: char| f.is_uppercase()))
            {
                Some(Token::Type)
            } else {
                None
            };
            if let Some(token) = token {
                out.push((start..end, token));
            }
            skip_to(&mut chars, end);
            previous = Some('a');
            continue;
        }
        previous = Some(c);
    }
    out
}

fn skip_to(chars: &mut std::iter::Peekable<std::str::CharIndices>, end: usize) {
    while chars.next_if(|(index, _)| *index < end).is_some() {}
}

/// Where the character that opens `text` ends: `'x'`, or an escape such as `'\n'`.
fn char_end(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().skip(1);
    let (_, first) = chars.next()?;
    if first == '\\' {
        return string_end(text, '\'').filter(|end| *end <= 12);
    }
    let (index, close) = chars.next()?;
    (close == '\'').then_some(index + 1)
}

/// Where the string that opens `text` with `quote` ends, past its closing quote. A quote
/// whose line ends first opens nothing.
fn string_end(text: &str, quote: char) -> Option<usize> {
    let mut escaped = false;
    for (index, c) in text.char_indices().skip(1) {
        if c == '\n' && quote != '`' {
            return None;
        }
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == quote {
            return Some(index + c.len_utf8());
        }
    }
    None
}

fn compiler(text: &str) -> Vec<(Range<usize>, Token)> {
    let mut out = Vec::new();
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let indent = body.len() - body.trim_start().len();
        let trimmed = body.trim_start();
        let at = offset + indent;
        let heading = [
            ("error", Token::Error),
            ("warning", Token::Warning),
            ("help", Token::Help),
            ("note", Token::Help),
        ];
        let label = trimmed.strip_prefix("= ").unwrap_or(trimmed);
        let shift = trimmed.len() - label.len();
        if let Some((word, token)) = heading.iter().find(|(word, _)| {
            label.starts_with(word) && label[word.len()..].starts_with([':', '['])
        }) {
            let end = label.find(':').unwrap_or(word.len());
            if shift > 0 {
                out.push((at..at + 1, Token::Gutter));
            }
            out.push((at + shift..at + shift + end, *token));
        } else if trimmed.starts_with("-->") {
            out.push((at..at + 3, Token::Gutter));
        } else if let Some(bar) = gutter(trimmed) {
            out.push((at..at + bar, Token::Gutter));
            let after = &trimmed[bar..];
            if let Some(caret) = after.find('^') {
                let run = after[caret..].chars().take_while(|c| *c == '^').count();
                let start = at + bar + caret;
                out.push((start..start + run, Token::Error));
            }
        }
        offset += line.len();
    }
    out
}

/// The length of a gutter that opens `line`: an optional line number, then a bar.
fn gutter(line: &str) -> Option<usize> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    let rest = &line[digits..];
    let spaces = rest.len() - rest.trim_start().len();
    rest.trim_start()
        .starts_with('|')
        .then_some(digits + spaces + 1)
}

#[cfg(test)]
mod tests {
    use super::{Token, tokens};

    fn named<'a>(
        code: &'a str,
        found: &[(std::ops::Range<usize>, Token)],
    ) -> Vec<(&'a str, Token)> {
        found.iter().map(|(r, t)| (&code[r.clone()], *t)).collect()
    }

    #[test]
    fn rust_colours_keywords_types_strings_numbers_and_comments() {
        let code = "fn port(s: &str) -> Result<u16, E> {\n    let n = 8_080; // a port\n    s.parse::<u16>().unwrap_or(\"x\")\n}";
        let found = named(code, &tokens("rust", code));
        assert_eq!(
            found,
            [
                ("fn", Token::Keyword),
                ("str", Token::Type),
                ("Result", Token::Type),
                ("u16", Token::Type),
                ("E", Token::Type),
                ("let", Token::Keyword),
                ("8_080", Token::Number),
                ("// a port", Token::Comment),
                ("u16", Token::Type),
                ("\"x\"", Token::String),
            ]
        );
    }

    #[test]
    fn a_lifetime_is_not_a_string_and_names_hold_their_digits() {
        let code = "fn f<'a>(x: &'a str) -> u8 { let v2 = 'c'; 0..10 }";
        let found = named(code, &tokens("src/lib.rs", code));
        assert!(found.contains(&("'c'", Token::String)));
        assert!(!found.iter().any(|(text, _)| text.contains("'a")));
        assert!(!found.iter().any(|(text, _)| *text == "2"));
        assert!(found.contains(&("0", Token::Number)));
        assert!(found.contains(&("10", Token::Number)));
    }

    #[test]
    fn go_and_unknown_languages() {
        let code = "s := []int{1, 2}\nfmt.Println(`raw`)";
        let found = named(code, &tokens("go", code));
        assert_eq!(
            found,
            [
                ("int", Token::Type),
                ("1", Token::Number),
                ("2", Token::Number),
                ("`raw`", Token::String)
            ]
        );
        assert!(tokens("", code).is_empty());
        assert!(tokens("text", "let x = 1;").is_empty());
    }

    #[test]
    fn a_compiler_message_colours_its_heading_gutter_and_carets() {
        let code = "error[E0308]: mismatched types\n --> src/lib.rs:4:5\n  |\n4 |     n\n  |     ^ expected `Result`, found `u16`\n  = help: try `Ok(n)`";
        let found = named(code, &tokens("text", code));
        assert_eq!(
            found,
            [
                ("error[E0308]", Token::Error),
                ("-->", Token::Gutter),
                ("|", Token::Gutter),
                ("4 |", Token::Gutter),
                ("|", Token::Gutter),
                ("^", Token::Error),
                ("=", Token::Gutter),
                ("help", Token::Help),
            ]
        );
    }

    #[test]
    fn code_in_a_named_language_is_code_even_with_a_line_like_a_compilers() {
        let code = "struct Report {\n    error: String,\n}";
        let found = named(code, &tokens("rust", code));
        assert_eq!(
            found,
            [
                ("struct", Token::Keyword),
                ("Report", Token::Type),
                ("String", Token::Type)
            ]
        );
        let shell = "$ cargo build\nerror[E0308]: mismatched types";
        assert!(
            named(shell, &tokens("console", shell)).contains(&("error[E0308]", Token::Error)),
            "a terminal's output is still read as a compiler's"
        );
    }

    #[test]
    fn every_shell_label_colours_a_plain_command_block() {
        let code = "cd ~/studies/ml\nuv init --bare\nuv add numpy torch matplotlib pytest";
        for label in [
            "bash",
            "sh",
            "shell",
            "zsh",
            "console",
            "Bash",
            "install.sh",
        ] {
            assert_eq!(
                named(code, &tokens(label, code)),
                [
                    ("cd", Token::Command),
                    ("uv", Token::Command),
                    ("--bare", Token::Flag),
                    ("uv", Token::Command),
                ],
                "{label}"
            );
        }
    }

    #[test]
    fn shell_colours_flags_strings_variables_comments_and_each_command() {
        let code = "export PATH=\"$HOME/bin:$PATH\" # for uv\nNAME=x cargo test -q --jobs=2 'a b' | grep -v ${NAME} && echo $?\nif true; then ls; fi";
        assert_eq!(
            named(code, &tokens("bash", code)),
            [
                ("export", Token::Keyword),
                ("PATH", Token::Variable),
                ("\"$HOME/bin:$PATH\"", Token::String),
                ("# for uv", Token::Comment),
                ("NAME", Token::Variable),
                ("cargo", Token::Command),
                ("-q", Token::Flag),
                ("--jobs", Token::Flag),
                ("'a b'", Token::String),
                ("grep", Token::Command),
                ("-v", Token::Flag),
                ("${NAME}", Token::Variable),
                ("echo", Token::Command),
                ("$?", Token::Variable),
                ("if", Token::Keyword),
                ("true", Token::Command),
                ("then", Token::Keyword),
                ("ls", Token::Command),
                ("fi", Token::Keyword),
            ]
        );
    }

    #[test]
    fn a_console_colours_its_prompted_commands_and_reads_the_rest_as_output() {
        let code = "$ cargo build \\\n    --release\nerror[E0308]: mismatched types\n$ ls";
        assert_eq!(
            named(code, &tokens("console", code)),
            [
                ("$", Token::Gutter),
                ("cargo", Token::Command),
                ("--release", Token::Flag),
                ("error[E0308]", Token::Error),
                ("$", Token::Gutter),
                ("ls", Token::Command),
            ]
        );
        let printed = "error[E0308]: mismatched types\n --> src/lib.rs:4:5";
        assert_eq!(
            named(printed, &tokens("bash", printed))[0],
            ("error[E0308]", Token::Error),
            "a terminal block with only a compiler's message is read as one"
        );
    }

    #[test]
    fn text_outside_ascii_keeps_its_byte_ranges() {
        let code = "let é = \"ü\"; // ö";
        let found = named(code, &tokens("rust", code));
        assert_eq!(
            found,
            [
                ("let", Token::Keyword),
                ("\"ü\"", Token::String),
                ("// ö", Token::Comment)
            ]
        );
    }
}
