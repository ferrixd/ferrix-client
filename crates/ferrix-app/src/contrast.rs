//! Checks that every theme can be read, by the rules of WCAG 2.

use std::collections::BTreeMap;

const THEME: &str = include_str!("../ui/Theme.qml");

/// The colors of one theme, as in the file.
fn palette(name: &str) -> BTreeMap<String, Vec<[u8; 3]>> {
    let start = THEME.find(&format!("\"{name}\": {{")).unwrap();
    let block = &THEME[start + name.len() + 5..];
    let block = &block[..block.find('}').unwrap()];
    let mut colors: BTreeMap<String, Vec<[u8; 3]>> = BTreeMap::new();
    let mut key = String::new();
    for token in block.split([' ', '\n', ',', '[', ']']).filter(|token| !token.is_empty()) {
        if let Some(name) = token.strip_suffix(':') {
            key = name.to_owned();
            continue;
        }
        let hex = token.trim_matches('"').strip_prefix('#').unwrap();
        let byte = |at: usize| u8::from_str_radix(&hex[at..at + 2], 16).unwrap();
        colors.entry(key.clone()).or_default().push([byte(0), byte(2), byte(4)]);
    }
    colors
}

fn luminance(color: [u8; 3]) -> f64 {
    let [r, g, b] = color.map(|value| {
        let value = f64::from(value) / 255.0;
        if value <= 0.04045 { value / 12.92 } else { ((value + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[test]
fn every_text_can_be_read() {
    let mut bad = Vec::new();
    for theme in ["dark", "oled", "light", "high-contrast"] {
        let colors = palette(theme);
        assert_eq!(colors["names"].len(), 8, "{theme}");
        let least = if theme == "high-contrast" { 7.0 } else { 4.5 };
        let mut check = |text: &str, ground: &str| {
            for color in &colors[text] {
                let found = contrast(*color, colors[ground][0]);
                if found < least {
                    bad.push(format!("{theme}: {text} {color:02X?} on {ground}: {found:.2}"));
                }
            }
        };
        for ground in ["background", "sidebar", "surface"] {
            for text in ["text", "muted", "primary", "secondary", "ok", "warning", "error", "names"] {
                check(text, ground);
            }
        }
        for text in ["text", "secondary", "ok", "warning"] {
            check(text, "raised");
        }
        check("muted", "raised");
        check("primaryText", "primary");
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}
