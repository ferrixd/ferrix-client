//! Emoji in the HTML of messages, so that they get the font with colors.

/// So many of them alone are shown larger.
const LARGE: usize = 6;

/// Puts emoji into `<span class="emoji">`, and a message that is nothing else
/// into `<span class="emoji large">`. Tags stay as they are.
pub(crate) fn mark(html: &str) -> String {
    if html.is_ascii() {
        return html.to_owned();
    }
    let mut out = String::with_capacity(html.len() + 32);
    let (mut count, mut others) = (0, false);
    let mut rest = html;
    while let Some(first) = rest.chars().next() {
        if first == '<' {
            let end = rest.find('>').map_or(rest.len(), |at| at + 1);
            out.push_str(&rest[..end]);
            others = true;
            rest = &rest[end..];
            continue;
        }
        let mut run = 0;
        while let Some(length) = one(&rest[run..]) {
            run += length;
            count += 1;
        }
        if run > 0 {
            out.push_str("<span class=\"emoji\">");
            out.push_str(&rest[..run]);
            out.push_str("</span>");
            rest = &rest[run..];
        } else {
            others |= !first.is_whitespace();
            out.push(first);
            rest = &rest[first.len_utf8()..];
        }
    }
    if count > 0 && count <= LARGE && !others {
        return format!("<span class=\"emoji large\">{html}</span>");
    }
    out
}

/// How long the emoji at the beginning is, with everything that belongs to it.
fn one(text: &str) -> Option<usize> {
    let mut chars = text.char_indices().peekable();
    let (_, first) = chars.next()?;
    let next = chars.peek().map(|(_, c)| *c);
    let flag = is_flag(first);
    // Of ASCII only what is on a key of a phone: a `;` can be the end of `&amp;`.
    let can =
        if first.is_ascii() { matches!(first, '0'..='9' | '#' | '*') } else { !first.is_alphanumeric() };
    if !(is_emoji(first) || next == Some('\u{fe0f}') && can) {
        return None;
    }
    if flag && next.is_some_and(is_flag) {
        chars.next();
    }
    while let Some((_, c)) = chars.peek().copied() {
        match c {
            '\u{200d}' => {
                chars.next();
                // What it joins.
                if chars.peek().is_some_and(|(_, c)| !c.is_ascii()) {
                    chars.next();
                }
            }
            '\u{fe0f}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}' | '\u{e0020}'..='\u{e007f}' => {
                chars.next();
            }
            _ => break,
        }
    }
    Some(chars.peek().map_or(text.len(), |(at, _)| *at))
}

const fn is_flag(c: char) -> bool {
    matches!(c, '\u{1f1e6}'..='\u{1f1ff}')
}

/// What is an emoji by itself, without a sign after it that says so.
const fn is_emoji(c: char) -> bool {
    matches!(c,
        '\u{1f300}'..='\u{1f64f}' | '\u{1f680}'..='\u{1f6ff}' | '\u{1f7e0}'..='\u{1f7eb}'
        | '\u{1f90c}'..='\u{1f9ff}' | '\u{1fa70}'..='\u{1faff}' | '\u{1f1e6}'..='\u{1f1ff}'
        | '\u{1f004}' | '\u{1f0cf}' | '\u{1f18e}' | '\u{1f191}'..='\u{1f19a}'
        | '\u{231a}' | '\u{231b}' | '\u{23e9}'..='\u{23ec}' | '\u{23f0}' | '\u{23f3}'
        | '\u{25fd}' | '\u{25fe}' | '\u{2614}' | '\u{2615}' | '\u{2648}'..='\u{2653}'
        | '\u{267f}' | '\u{2693}' | '\u{26a1}' | '\u{26aa}' | '\u{26ab}' | '\u{26bd}' | '\u{26be}'
        | '\u{26c4}' | '\u{26c5}' | '\u{26ce}' | '\u{26d4}' | '\u{26ea}' | '\u{26f2}' | '\u{26f3}'
        | '\u{26f5}' | '\u{26fa}' | '\u{26fd}' | '\u{2705}' | '\u{270a}' | '\u{270b}' | '\u{2728}'
        | '\u{274c}' | '\u{274e}' | '\u{2753}'..='\u{2755}' | '\u{2757}' | '\u{2795}'..='\u{2797}'
        | '\u{27b0}' | '\u{27bf}' | '\u{2b1b}' | '\u{2b1c}' | '\u{2b50}' | '\u{2b55}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_emoji_between_words() {
        assert_eq!(mark("hi 🎬!"), "hi <span class=\"emoji\">🎬</span>!");
        assert_eq!(mark("schön 1 2"), "schön 1 2");
        assert_eq!(mark("a 1\u{fe0f}\u{20e3} b"), "a <span class=\"emoji\">1\u{fe0f}\u{20e3}</span> b");
    }

    #[test]
    fn a_few_alone_are_large() {
        assert_eq!(mark("👍 🎉"), "<span class=\"emoji large\">👍 🎉</span>");
        // A family and a flag are one each.
        assert_eq!(one("👩\u{200d}👩\u{200d}👧x"), Some("👩\u{200d}👩\u{200d}👧".len()));
        assert_eq!(one("🇩🇪🇫🇷"), Some("🇩🇪".len()));
        assert!(!mark("👍👍👍👍👍👍👍").contains("large"));
    }

    #[test]
    fn tags_stay() {
        let link = "<a href=\"https://a.example/🎬\">🎬</a>";
        assert_eq!(mark(link), "<a href=\"https://a.example/🎬\"><span class=\"emoji\">🎬</span></a>");
    }

    #[test]
    fn signs_of_html_stay_whole() {
        for text in ["&amp;\u{fe0f}", "&lt;\u{fe0f} a", "&#39;\u{fe0f}"] {
            assert_eq!(mark(text), text);
        }
        assert_eq!(mark("a ❤\u{fe0f}"), "a <span class=\"emoji\">❤\u{fe0f}</span>");
    }

    proptest::proptest! {
        #[test]
        fn nothing_gets_lost(text in "[a1 <>é\u{200d}\u{fe0f}\u{20e3}👍🇩🎬❤]{0,40}") {
            let marked = mark(&text);
            let bare = marked.replace("<span class=\"emoji\">", "").replace("<span class=\"emoji large\">", "").replace("</span>", "");
            proptest::prop_assert_eq!(bare, text);
        }
    }
}
