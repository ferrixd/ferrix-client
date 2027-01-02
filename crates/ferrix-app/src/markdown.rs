//! Messages with Markdown, as the web client of ferrixd writes them.
//!
//! The result goes into a text element that understands a small set of HTML.
//! Everything from the network goes through [`format::to_rich`], which escapes
//! it; the only tags are those written here and there, and only `http(s)`
//! addresses become links. HTML in a message is text.

use std::fmt::Write as _;

use ferrix_irc::format;
use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, LinkType, Options, Parser, Tag, TagEnd};

use crate::code;

const FIRST: &str = "<p class=\"first\">";

/// Longer messages are shown as they are.
const MAX: usize = 16_000;

/// A message as HTML.
pub(crate) fn to_rich(text: &str) -> String {
    if text.len() > MAX || !uses(text) {
        return format::to_rich(text);
    }
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_HEADING_ATTRIBUTES
        | Options::ENABLE_SUPERSCRIPT
        | Options::ENABLE_SUBSCRIPT
        | Options::ENABLE_DEFINITION_LIST;
    let parser = Parser::new_ext(text, options);
    // `[a]: http://b` would vanish.
    if parser.reference_definitions().iter().next().is_some() {
        return format::to_rich(text);
    }
    let mut writer = Writer { source: text, ..Writer::default() };
    for (event, range) in parser.into_offset_iter() {
        writer.event(event, range);
    }
    writer.flush();
    // One paragraph alone can stand in a line with something else.
    let alone = writer.out.strip_prefix(FIRST).and_then(|rest| rest.strip_suffix("</p>"));
    match alone.filter(|inner| !inner.contains("</p>")) {
        Some(inner) => inner.to_owned(),
        None => writer.out,
    }
}

/// A message without its marks, for one line of preview.
pub(crate) fn to_plain(text: &str) -> String {
    if text.len() > MAX || !uses(text) {
        return format::to_plain(text);
    }
    let mut out = String::new();
    for event in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH) {
        match event {
            Event::Text(text) | Event::Code(text) | Event::Html(text) | Event::InlineHtml(text) => {
                out.push_str(&text)
            }
            Event::SoftBreak
            | Event::HardBreak
            | Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::Heading(_)) => {
                out.push(' ');
            }
            Event::End(TagEnd::TableCell) => out.push_str("  "),
            _ => {}
        }
    }
    let out = out.trim_end();
    format::to_plain(if out.is_empty() { text } else { out })
}

/// Whether there is any Markdown in it. The codes of other IRC clients and
/// Markdown do not go together: with codes, the text has no Markdown.
fn uses(text: &str) -> bool {
    let codes = ['\x02', '\x03', '\x04', '\x0f', '\x11', '\x1d', '\x1e', '\x1f'];
    if text.contains(codes) {
        return false;
    }
    let starts = |line: &str| {
        let line = line.trim_start();
        let digits = line.trim_start_matches(|c: char| c.is_ascii_digit());
        line.starts_with(['-', '+', '>', ':', '#'])
            || (digits.len() < line.len() && digits.starts_with(['.', ')']))
    };
    text.contains(['*', '_', '~', '`', '[', '\\', '|', '^', '<'])
        || text.contains("==")
        || text.lines().any(starts)
}

fn is_web(address: &str) -> bool {
    let (scheme, rest) = address.split_once("://").unwrap_or_default();
    (scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
        && rest.starts_with(|c: char| c.is_alphanumeric() || c == '[')
        && !address.contains(|c: char| c.is_whitespace() || c.is_control() || matches!(c, '<' | '>' | '"'))
}

fn host(address: &str) -> &str {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    authority.rsplit('@').next().unwrap_or_default()
}

#[derive(Default)]
struct Writer<'a> {
    source: &'a str,
    out: String,
    /// Text that belongs together, until a tag comes.
    text: String,
    /// Inside a block of code, where nothing is a link: its language.
    code: Option<String>,
    /// Inside a link: its address, and where its name starts in `source`.
    link: Option<(String, usize)>,
    /// Up to here everything was written as it stands in the message.
    skip: usize,
    /// What the lists count, or `None` for dots.
    lists: Vec<Option<u64>>,
    aligns: Vec<Alignment>,
    column: usize,
    head: bool,
    /// Paragraphs of a list with little space have no tag of their own.
    started: bool,
}

impl Writer<'_> {
    fn event(&mut self, event: Event<'_>, range: std::ops::Range<usize>) {
        if range.start < self.skip {
            return;
        }
        match event {
            Event::Text(text) => {
                let raw = self.source.get(range).unwrap_or_default();
                // `&amp;` is what was written, and not `&`.
                self.text.push_str(if raw.starts_with('&') { raw } else { &text });
            }
            Event::Html(text) | Event::InlineHtml(text) => self.text.push_str(&text),
            Event::SoftBreak | Event::HardBreak => self.text.push('\n'),
            Event::Code(code) => {
                self.flush();
                self.out.push_str("<code>");
                escape(&code, &mut self.out);
                self.out.push_str("</code>");
            }
            Event::FootnoteReference(name) => {
                self.flush();
                self.out.push_str("<sup>");
                escape(&name, &mut self.out);
                self.out.push_str("</sup>");
            }
            Event::Rule => {
                self.flush();
                self.out.push_str("<hr>");
            }
            Event::TaskListMarker(done) => self.text.push_str(if done { "☑ " } else { "☐ " }),
            Event::Start(tag) => self.start(tag, range),
            Event::End(tag) => self.end(tag),
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: std::ops::Range<usize>) {
        if let Tag::Link { link_type, dest_url, .. } | Tag::Image { link_type, dest_url, .. } = &tag {
            if !is_web(dest_url) || *link_type == LinkType::Email || self.link.is_some() {
                self.text.push_str(self.source.get(range.clone()).unwrap_or_default());
                self.skip = range.end;
                return;
            }
            self.flush();
            self.link = Some((dest_url.to_string(), self.out.len()));
            return;
        }
        self.flush();
        match tag {
            Tag::Paragraph => {
                self.out.push_str(if self.started { "<p>" } else { FIRST });
                self.started = true;
            }
            Tag::Heading { level, .. } => {
                self.started = true;
                let _ = write!(self.out, "<h{}>", size(level));
            }
            Tag::BlockQuote(_) => {
                self.out
                    .push_str("<table cellspacing=\"0\"><tr><td class=\"bar\">▎</td><td class=\"quote\">");
                self.started = false;
            }
            Tag::CodeBlock(kind) => {
                self.code = Some(match &kind {
                    CodeBlockKind::Fenced(name) => name.to_string(),
                    CodeBlockKind::Indented => String::new(),
                });
                self.out.push_str(if matches!(kind, CodeBlockKind::Fenced(_)) {
                    "<pre>"
                } else {
                    "<pre class=\"plain\">"
                });
            }
            Tag::List(first) => {
                match first {
                    Some(1) => self.out.push_str("<ol>"),
                    Some(first) => {
                        let _ = write!(self.out, "<ol start=\"{first}\">");
                    }
                    None => self.out.push_str("<ul>"),
                }
                self.lists.push(first);
            }
            Tag::Item => {
                self.out.push_str("<li>");
                self.started = false;
            }
            Tag::FootnoteDefinition(name) => {
                self.out.push_str("<p class=\"note\"><sup>");
                escape(&name, &mut self.out);
                self.out.push_str("</sup> ");
                self.started = false;
            }
            Tag::DefinitionListTitle => self.out.push_str("<p class=\"first\"><b>"),
            Tag::DefinitionListDefinition => {
                self.out.push_str("<blockquote>");
                self.started = false;
            }
            Tag::Table(aligns) => {
                self.aligns = aligns;
                self.out.push_str("<table class=\"grid\" border=\"1\" cellspacing=\"0\" cellpadding=\"4\">");
            }
            Tag::TableHead => {
                self.head = true;
                self.column = 0;
                self.out.push_str("<tr>");
            }
            Tag::TableRow => {
                self.column = 0;
                self.out.push_str("<tr>");
            }
            Tag::TableCell => {
                let align = match self.aligns.get(self.column) {
                    Some(Alignment::Center) => " align=\"center\"",
                    Some(Alignment::Right) => " align=\"right\"",
                    _ => "",
                };
                let _ = write!(self.out, "<{}{align}>", if self.head { "th" } else { "td" });
                self.column += 1;
            }
            Tag::Emphasis => self.out.push_str("<i>"),
            Tag::Strong => self.out.push_str("<b>"),
            Tag::Strikethrough => self.out.push_str("<s>"),
            Tag::Superscript => self.out.push_str("<sup>"),
            Tag::Subscript => self.out.push_str("<sub>"),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        self.flush();
        match tag {
            TagEnd::Paragraph => self.out.push_str("</p>"),
            TagEnd::Heading(level) => {
                let _ = write!(self.out, "</h{}>", size(level));
            }
            TagEnd::BlockQuote(_) => {
                self.out.push_str("</td></tr></table>");
                self.started = true;
            }
            TagEnd::CodeBlock => {
                self.code = None;
                // The line feed before the closing fence is not a line.
                if self.out.ends_with("<br>") {
                    self.out.truncate(self.out.len() - "<br>".len());
                }
                self.out.push_str("</pre>");
                self.started = true;
            }
            TagEnd::List(_) => {
                self.out.push_str(if self.lists.pop().flatten().is_some() { "</ol>" } else { "</ul>" });
                self.started = true;
            }
            TagEnd::Item => self.out.push_str("</li>"),
            TagEnd::FootnoteDefinition => self.out.push_str("</p>"),
            TagEnd::DefinitionListTitle => self.out.push_str("</b></p>"),
            TagEnd::DefinitionListDefinition => self.out.push_str("</blockquote>"),
            TagEnd::Table => {
                self.out.push_str("</table>");
                self.started = true;
            }
            TagEnd::TableHead => {
                self.head = false;
                self.out.push_str("</tr>");
            }
            TagEnd::TableRow => self.out.push_str("</tr>"),
            TagEnd::TableCell => self.out.push_str(if self.head { "</th>" } else { "</td>" }),
            TagEnd::Emphasis => self.out.push_str("</i>"),
            TagEnd::Strong => self.out.push_str("</b>"),
            TagEnd::Strikethrough => self.out.push_str("</s>"),
            TagEnd::Superscript => self.out.push_str("</sup>"),
            TagEnd::Subscript => self.out.push_str("</sub>"),
            TagEnd::Link | TagEnd::Image => self.close_link(),
            _ => {}
        }
    }

    fn close_link(&mut self) {
        let Some((address, from)) = self.link.take() else { return };
        let name = self.out.split_off(from);
        self.out.push_str("<a href=\"");
        escape(&address, &mut self.out);
        self.out.push_str("\">");
        if name.is_empty() {
            escape(&address, &mut self.out);
        } else {
            self.out.push_str(&name);
        }
        self.out.push_str("</a>");
        // A name that looks like an address must not hide another one.
        let host = host(&address);
        if (name.contains("://") || name.contains("www.") || name.contains('.')) && !name.contains(host) {
            self.out.push_str(" (");
            escape(host, &mut self.out);
            self.out.push(')');
        }
    }

    fn flush(&mut self) {
        if self.text.is_empty() {
            return;
        }
        let text = std::mem::take(&mut self.text);
        if let Some(language) = &self.code {
            for (part, text) in code::parts(language, &text) {
                let class = part.class();
                if let Some(class) = class {
                    let _ = write!(self.out, "<span class=\"{class}\">");
                }
                escape(text, &mut self.out);
                if class.is_some() {
                    self.out.push_str("</span>");
                }
            }
            return;
        }
        if self.link.is_some() {
            escape(&text, &mut self.out);
            return;
        }
        let mut rest = text.as_str();
        while let Some((before, (open, close), inner, after)) = special(rest) {
            self.out.push_str(&format::to_rich(before));
            self.out.push_str(open);
            self.out.push_str(&format::to_rich(inner));
            self.out.push_str(close);
            rest = after;
        }
        self.out.push_str(&format::to_rich(rest));
    }
}

type Tags = (&'static str, &'static str);

/// What the parser does not know: `==marked==`, and `H~2~O` and `x^2^` in the
/// middle of a word. Gives what is before, the tags, what is inside and after.
fn special(text: &str) -> Option<(&str, Tags, &str, &str)> {
    let marked = (|| {
        let (before, rest) = text.split_once("==")?;
        let (inner, after) = rest.split_once("==")?;
        let solid = |c: Option<char>| c.is_some_and(|c| !c.is_whitespace() && c != '=');
        (solid(inner.chars().next()) && solid(inner.chars().next_back()) && !after.starts_with('='))
            .then_some((before, ("<span class=\"mark\">", "</span>"), inner, after))
    })();
    let small = |mark: char, tags: Tags| {
        let (before, rest) = text.split_once(mark)?;
        let (inner, after) = rest.split_once(mark)?;
        let short = (1..=16).contains(&inner.len())
            && inner.chars().all(|c| c.is_alphanumeric() || matches!(c, '+' | '-' | '(' | ')'));
        (short && before.ends_with(|c: char| c.is_alphanumeric() || c == ')'))
            .then_some((before, tags, inner, after))
    };
    [marked, small('~', ("<sub>", "</sub>")), small('^', ("<sup>", "</sup>"))]
        .into_iter()
        .flatten()
        .min_by_key(|(before, ..)| before.len())
}

fn escape(text: &str, out: &mut String) {
    format::escape(&format::clean(text), out);
}

/// Headings are not much larger than the text in a chat.
const fn size(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 3,
        HeadingLevel::H2 => 4,
        _ => 5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_has_colors_and_stays_text() {
        assert_eq!(
            to_rich("```rust\nlet a = \"<b>\";\n```"),
            "<pre><span class=\"cw\">let</span> a = <span class=\"cs\">&quot;&lt;b&gt;&quot;</span>;</pre>"
        );
        assert_eq!(to_rich("```\nlet a\n```"), "<pre>let a</pre>");
    }

    #[test]
    fn plain_text_stays_as_it_is() {
        for text in ["Hallo!", "a  b", "1999 war gut", "x < y & z", "https://a.b/c?d=e"] {
            assert!(!to_rich(text).contains("<p"), "{text}: {}", to_rich(text));
        }
        // Codes of IRC and Markdown do not mix.
        assert_eq!(to_rich("\x02a\x02 *b*"), "<b>a</b> *b*");
        assert_eq!(to_rich("&amp; *b*"), "&amp;amp; <i>b</i>");
        assert_eq!(to_rich("a*b"), "a*b");
    }

    #[test]
    fn shows_markdown() {
        assert_eq!(
            to_rich("**a** _b_ ~~c~~ `d<e` ==f== H~2~O x^2^"),
            "<b>a</b> <i>b</i> <s>c</s> <code>d&lt;e</code> <span class=\"mark\">f</span> H<sub>2</sub>O x<sup>2</sup>"
        );
        assert_eq!(to_rich("- [x] a\n- b"), "<ul><li>☑ a</li><li>b</li></ul>");
        assert_eq!(
            to_rich("```rust\nfn x() {}\n  y\n```"),
            "<pre><span class=\"cw\">fn</span> x() {}<br> &nbsp;y</pre>"
        );
        assert!(to_rich("> a\n> b").contains("a<br>b"));
        assert!(to_rich("|a|b|\n|-|-:|\n|1|2|").contains("<td align=\"right\">2</td>"));
        assert_eq!(to_plain("**a** `b`\n- c"), "a b c");
    }

    #[test]
    fn no_markup_gets_through() {
        for text in [
            "<img src=x> *a*",
            "<div onclick=x>\n*a*",
            "[a](javascript:alert(1))",
            "![a](file:///etc/passwd)",
            "[x](https://a.b/\"onclick=x)",
            "```\n</pre><img src=x>\n```",
            "`</code><img src=x>`",
            "[<img src=x>](https://a.b)",
            "[^<img src=x>] *a*\n\n[^<img src=x>]: b",
            "<a@b.c> *x*",
        ] {
            let rich = to_rich(text);
            assert!(!rich.contains("<img") && !rich.contains("<div"), "{text}: {rich}");
            assert!(!rich.contains("href=\"javascript") && !rich.contains("href=\"file"), "{text}: {rich}");
            assert!(!rich.contains("\"onclick"), "{text}: {rich}");
        }
    }

    #[test]
    fn links_say_where_they_lead() {
        assert_eq!(to_rich("[hier](https://a.b/c)"), "<a href=\"https://a.b/c\">hier</a>");
        assert!(to_rich("[https://bank.de](https://evil.example/x)").contains("</a> (evil.example)"));
        assert!(to_rich("[bank.de](https://bank.de@evil.example/x)").contains("</a> (evil.example)"));
        assert!(to_rich("siehe https://a.b/c_d_e *x*").contains("<a href=\"https://a.b/c_d_e\">"));
        // Definitions of links would vanish.
        assert!(to_rich("[a]: https://b.c").contains("[a]"));
    }

    proptest::proptest! {
        /// What others write must not become markup of its own, or stop Ferrix.
        #[test]
        fn nobody_brings_their_own_markup(text in "[<>&\"'a-z*_`~#\\[\\]()!:/. \n|-]{0,120}") {
            let rich = to_rich(&text);
            proptest::prop_assert!(!rich.contains("<img") && !rich.contains("<script"), "{rich}");
            for link in rich.split("href=\"").skip(1) {
                proptest::prop_assert!(link.starts_with("http"), "{rich}");
            }
            let _ = to_plain(&text);
        }
    }
}
