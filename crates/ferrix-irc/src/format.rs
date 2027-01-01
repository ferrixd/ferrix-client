//! Showing text that strangers wrote.
//!
//! The result of [`to_rich`] goes into a text element that understands a small
//! set of HTML tags. Everything from the network is escaped, and the only tags
//! in the result are those written here.

/// The 16 colors every IRC client has, as in the convention of mIRC. The
/// colors 16 to 98 are not shown.
const COLORS: [&str; 16] = [
    "#ffffff", "#000000", "#00007f", "#009300", "#ff0000", "#7f0000", "#9c009c", "#fc7f00", "#ffff00",
    "#00fc00", "#009393", "#00ffff", "#0000fc", "#ff00ff", "#7f7f7f", "#d2d2d2",
];

/// Characters that change how the text around them is read: they can turn a
/// file name or an address around.
const fn is_deceptive(c: char) -> bool {
    matches!(c,
        '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}' | '\u{061c}'
        | '\u{feff}' | '\u{2028}' | '\u{2029}' | '\u{fff9}'..='\u{fffb}')
}

/// Removes control characters and those that turn the direction of text. Line
/// feeds and tabs stay.
#[must_use]
pub fn clean(text: &str) -> String {
    text.chars().filter(|&c| matches!(c, '\n' | '\t') || !(c.is_control() || is_deceptive(c))).collect()
}

#[derive(Clone, Default, PartialEq)]
struct Style {
    bold: bool,
    italic: bool,
    underline: bool,
    strike: bool,
    mono: bool,
    color: Option<u8>,
}

/// Splits a text with IRC formatting into runs of one style.
fn runs(text: &str) -> Vec<(Style, String)> {
    let mut out: Vec<(Style, String)> = Vec::new();
    let mut style = Style::default();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\x02' => style.bold = !style.bold,
            '\x1d' => style.italic = !style.italic,
            '\x1f' => style.underline = !style.underline,
            '\x1e' => style.strike = !style.strike,
            '\x11' => style.mono = !style.mono,
            '\x0f' => style = Style::default(),
            '\x03' => {
                let foreground = number(&mut chars);
                style.color = foreground;
                if foreground.is_some() {
                    let mut ahead = chars.clone();
                    if ahead.next() == Some(',') && ahead.peek().is_some_and(char::is_ascii_digit) {
                        chars.next();
                        number(&mut chars); // The background is not shown.
                    }
                }
            }
            '\x04' => {
                // A color as six hex digits; it is not shown.
                let hex = chars.clone().take(6).filter(char::is_ascii_hexdigit).count();
                if hex == 6 {
                    chars.nth(5);
                }
            }
            c if (c.is_control() && !matches!(c, '\n' | '\t')) || is_deceptive(c) => {}
            c => match out.last_mut() {
                Some((last, run)) if *last == style => run.push(c),
                _ => out.push((style.clone(), c.to_string())),
            },
        }
    }
    out
}

fn number(chars: &mut std::iter::Peekable<std::str::Chars<'_>>) -> Option<u8> {
    let first = chars.next_if(char::is_ascii_digit)?.to_digit(10)?;
    let value = match chars.next_if(char::is_ascii_digit).and_then(|c| c.to_digit(10)) {
        Some(second) => first * 10 + second,
        None => first,
    };
    u8::try_from(value).ok()
}

/// The text without any formatting, for previews and the search index.
#[must_use]
pub fn to_plain(text: &str) -> String {
    runs(text).into_iter().map(|(_, run)| run).collect()
}

/// Adds a text to HTML, as it is.
pub fn escape(text: &str, out: &mut String) {
    let mut after_space = false;
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\n' => out.push_str("<br>"),
            '\t' => out.push_str("&nbsp;&nbsp;&nbsp;&nbsp;"),
            // HTML would join several spaces into one.
            ' ' if after_space => out.push_str("&nbsp;"),
            c => out.push(c),
        }
        after_space = c == ' ';
    }
}

/// Where the next web address starts and ends.
fn find_link(text: &str) -> Option<(usize, usize)> {
    let mut from = 0;
    loop {
        let start =
            from + ["https://", "http://"].iter().filter_map(|scheme| text[from..].find(scheme)).min()?;
        let tail = &text[start..];
        let len = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"' | '`'))
            .unwrap_or(tail.len());
        let mut link = tail[..len].trim_end_matches(['.', ',', ';', ':', '!', '?', '\'', '*']);
        // A closing bracket belongs to the address only if it was opened there.
        while link.ends_with(')') && link.matches(')').count() > link.matches('(').count() {
            link = link[..link.len() - 1].trim_end_matches(['.', ',']);
        }
        let host = link.split_once("://").map_or("", |(_, rest)| rest);
        if host.starts_with(|c: char| c.is_alphanumeric() || c == '[') {
            return Some((start, start + link.len()));
        }
        from = start + "http".len();
    }
}

/// The web addresses in a text, in their order.
#[must_use]
pub fn links(text: &str) -> Vec<String> {
    let plain = to_plain(text);
    let mut rest = plain.as_str();
    let mut out = Vec::new();
    while let Some((start, end)) = find_link(rest) {
        out.push(rest[start..end].to_owned());
        rest = &rest[end..];
    }
    out
}

/// The text as HTML for a `Text` element, with web addresses as links.
#[must_use]
pub fn to_rich(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for (style, run) in runs(text) {
        let mut close = String::new();
        let mut open = |on: bool, tag: &str, name: &str| {
            if on {
                out.push_str(tag);
                close.insert_str(0, name);
            }
        };
        open(style.bold, "<b>", "</b>");
        open(style.italic, "<i>", "</i>");
        open(style.underline, "<u>", "</u>");
        open(style.strike, "<s>", "</s>");
        open(style.mono, "<font face=\"monospace\">", "</font>");
        if let Some(color) = style.color.and_then(|c| COLORS.get(usize::from(c))) {
            open(true, &format!("<font color=\"{color}\">"), "</font>");
        }
        let mut rest = run.as_str();
        while let Some((start, end)) = find_link(rest) {
            escape(&rest[..start], &mut out);
            out.push_str("<a href=\"");
            escape(&rest[start..end], &mut out);
            out.push_str("\">");
            escape(&rest[start..end], &mut out);
            out.push_str("</a>");
            rest = &rest[end..];
        }
        escape(rest, &mut out);
        out.push_str(&close);
    }
    out
}

/// Whether a text names a nickname as a word of its own.
#[must_use]
pub fn mentions(text: &str, nick: &str) -> bool {
    if nick.is_empty() {
        return false;
    }
    let text = to_plain(text).to_lowercase();
    let nick = nick.to_lowercase();
    let part_of_word =
        |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | '[' | ']' | '{' | '}' | '|' | '^');
    text.match_indices(&nick).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + nick.len()..].chars().next();
        !before.is_some_and(part_of_word) && !after.is_some_and(part_of_word)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_markup_gets_through() {
        let rich = to_rich("<img src=\"http://evil/x\"> & 'x'");
        assert!(!rich.contains("<img"), "{rich}");
        assert!(rich.starts_with("&lt;img src=&quot;"));
        // The quote ends the address, so it cannot leave the attribute.
        let rich = to_rich("http://a/\"onclick=x");
        assert!(rich.starts_with("<a href=\"http://a/\">http://a/</a>&quot;onclick"), "{rich}");
    }

    #[test]
    fn shows_formatting() {
        assert_eq!(to_rich("a \x02b\x1dc\x0f d"), "a <b>b</b><b><i>c</i></b> d");
        assert_eq!(to_rich("\x034,1red\x03 off"), "<font color=\"#ff0000\">red</font> off");
        assert_eq!(to_rich("\x0399x\x03,5"), "x,5");
        assert_eq!(to_plain("\x0304\x02hot\x04ff00ff!"), "hot!");
        assert_eq!(to_rich("a\n  b"), "a<br> &nbsp;b");
    }

    #[test]
    fn finds_links() {
        assert_eq!(
            to_rich("see https://a.b/c_(d)."),
            "see <a href=\"https://a.b/c_(d)\">https://a.b/c_(d)</a>."
        );
        assert!(to_rich("(http://a.b)").ends_with("</a>)"));
        for text in ["http://", "http:// x", "javascript:alert(1)", "file:///etc"] {
            assert!(!to_rich(text).contains("<a "), "{text}");
        }
    }

    #[test]
    fn text_cannot_turn_around() {
        assert_eq!(clean("photo\u{202e}gpj.exe\x07"), "photogpj.exe");
        assert!(!to_rich("x\u{2066}y").contains('\u{2066}'));
    }

    #[test]
    fn mentions_are_whole_words() {
        assert!(mentions("Hey Anna, da?", "anna"));
        assert!(mentions("\x02anna\x02: hi", "Anna"));
        assert!(!mentions("Annabell", "anna"));
        assert!(!mentions("x", ""));
        assert!(mentions("İ anna", "anna"));
    }
}
