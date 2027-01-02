//! Colors for code in messages.
//!
//! One small reader for all languages: it knows comments, texts, numbers and
//! the usual words, and nothing of the grammar. What it gets wrong has only
//! the wrong color. Nothing in the code is ever run.

/// How a language writes what gets a color.
struct Language {
    /// Comments up to the end of the line.
    line: &'static [&'static str],
    /// Comments with an end of their own.
    block: Option<(&'static str, &'static str)>,
    words: &'static str,
    /// Whether the case of the words does not matter.
    any_case: bool,
}

const C_LIKE: &str = "abstract as async auto await bool boolean break byte case catch char class const constexpr \
    continue def default defer delete do double dyn else enum export extends extern false final finally float fn \
    for foreach from func function go goto if impl implements import in include inline instanceof int interface \
    internal is let long loop match mod module move mut namespace new nil null nullptr operator override package \
    private protected pub public readonly ref return self Self short signed sizeof static string struct super \
    switch template this throw throws trait true try type typedef typename typeof union unsafe unsigned use using \
    val var virtual void volatile when where while with yield";
const SCRIPT: &str = "and as assert async await begin break case class continue def del do done elif else elsif end \
    ensure esac except exit export False fi finally for from function global if import in is lambda local module \
    next nil None nonlocal not or pass raise redo rescue return self then True try unless until when while with \
    yield echo set unset source true false null yes no on off";
const SQL: &str = "add all alter and as asc begin between by case check column commit constraint create cross \
    default delete desc distinct drop else end exists foreign from full group having in index inner insert into is \
    join key left like limit not null offset on or order outer primary references returning right rollback select \
    set table then transaction union unique update using values view when where with";

/// The language of this name, if it is known.
fn language(name: &str) -> Option<Language> {
    let name = name.split(|c: char| c.is_whitespace() || c == ',').next()?.to_ascii_lowercase();
    Some(match name.as_str() {
        "rust" | "rs" | "c" | "h" | "cpp" | "c++" | "cc" | "hpp" | "cs" | "csharp" | "c#" | "java"
        | "kotlin" | "kt" | "swift" | "go" | "golang" | "js" | "javascript" | "jsx" | "ts" | "typescript"
        | "tsx" | "json" | "json5" | "jsonc" | "qml" | "dart" | "scala" | "zig" | "php" | "css" | "scss"
        | "proto" => Language {
            line: if matches!(name.as_str(), "css" | "json") { &[] } else { &["//"] },
            block: Some(("/*", "*/")),
            words: C_LIKE,
            any_case: false,
        },
        "python" | "py" | "ruby" | "rb" | "sh" | "bash" | "zsh" | "fish" | "shell" | "console" | "toml"
        | "yaml" | "yml" | "ini" | "conf" | "make" | "makefile" | "dockerfile" | "docker" | "perl" | "pl"
        | "elixir" | "cmake" | "r" | "nix" | "powershell" | "ps1" => {
            Language { line: &["#"], block: None, words: SCRIPT, any_case: false }
        }
        "sql" | "sqlite" | "postgres" | "postgresql" | "mysql" => {
            Language { line: &["--"], block: Some(("/*", "*/")), words: SQL, any_case: true }
        }
        "lua" | "haskell" | "hs" => Language { line: &["--"], block: None, words: SCRIPT, any_case: false },
        "html" | "xml" | "svg" => {
            Language { line: &[], block: Some(("<!--", "-->")), words: "", any_case: false }
        }
        _ => return None,
    })
}

/// What a piece of code is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Part {
    Plain,
    Comment,
    Text,
    Number,
    Word,
}

impl Part {
    /// Its class in the style of messages.
    pub(crate) const fn class(self) -> Option<&'static str> {
        match self {
            Self::Plain => None,
            Self::Comment => Some("cc"),
            Self::Text => Some("cs"),
            Self::Number => Some("cn"),
            Self::Word => Some("cw"),
        }
    }
}

/// Splits code into its parts. Together they are the code.
pub(crate) fn parts<'a>(name: &str, code: &'a str) -> Vec<(Part, &'a str)> {
    let Some(language) = language(name) else { return vec![(Part::Plain, code)] };
    let mut out: Vec<(Part, &str)> = Vec::new();
    let (mut at, mut plain) = (0, 0);
    while let Some(c) = code[at..].chars().next() {
        let rest = &code[at..];
        let (part, length) = piece(&language, rest, c, code[..at].chars().next_back());
        if part != Part::Plain {
            if plain < at {
                out.push((Part::Plain, &code[plain..at]));
            }
            out.push((part, &rest[..length]));
            plain = at + length;
        }
        at += length;
    }
    if plain < code.len() {
        out.push((Part::Plain, &code[plain..]));
    }
    out
}

/// What comes next, and how many bytes it has; at least one character.
fn piece(language: &Language, rest: &str, c: char, before: Option<char>) -> (Part, usize) {
    if language.line.iter().any(|mark| rest.starts_with(mark))
        // `$#` and `a#b` begin no comment.
        && (c != '#' || before.is_none_or(char::is_whitespace))
    {
        return (Part::Comment, rest.find('\n').unwrap_or(rest.len()));
    }
    if let Some((open, close)) = language.block
        && let Some(inner) = rest.strip_prefix(open)
    {
        let end = inner.find(close).map_or(rest.len(), |end| open.len() + end + close.len());
        return (Part::Comment, end);
    }
    if matches!(c, '"' | '\'' | '`') {
        return quoted(rest, c).map_or((Part::Plain, 1), |length| (Part::Text, length));
    }
    if c.is_alphanumeric() || c == '_' {
        let length = rest.find(|c: char| !(c.is_alphanumeric() || c == '_')).unwrap_or(rest.len());
        if c.is_ascii_digit() {
            let length = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '.')))
                .unwrap_or(rest.len());
            return (Part::Number, length);
        }
        let word = &rest[..length];
        let known = language
            .words
            .split_ascii_whitespace()
            .any(|known| if language.any_case { known.eq_ignore_ascii_case(word) } else { known == word });
        return (if known { Part::Word } else { Part::Plain }, length);
    }
    (Part::Plain, c.len_utf8())
}

/// How long the text is that begins here with a quotation mark. An apostrophe
/// alone, as in `&'a str`, begins none.
fn quoted(rest: &str, mark: char) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in rest.char_indices().skip(1) {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '\n' if mark != '`' => return None,
            c if c == mark => return Some(at + 1),
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(name: &str, code: &'a str) -> Vec<(Part, &'a str)> {
        let all = parts(name, code);
        assert_eq!(all.iter().map(|(_, text)| *text).collect::<String>(), code);
        all.into_iter().filter(|(part, _)| *part != Part::Plain).collect()
    }

    #[test]
    fn knows_the_parts_of_code() {
        use Part::{Comment, Number, Text, Word};
        assert_eq!(
            found("rust", "let a: &'a str = \"b\\\"c\"; // 1 let\n/* x"),
            [(Word, "let"), (Text, "\"b\\\"c\""), (Comment, "// 1 let"), (Comment, "/* x")]
        );
        assert_eq!(
            found("sh", "echo $# 'a b' 0x1F # ende"),
            [(Word, "echo"), (Text, "'a b'"), (Number, "0x1F"), (Comment, "# ende")]
        );
        assert_eq!(found("SQL", "Select ü -- 'x"), [(Word, "Select"), (Comment, "-- 'x")]);
        assert_eq!(found("", "let 1"), []);
        assert_eq!(found("py", "é\"ü"), []);
    }
}
