use crate::dom::{Document, NodeId};

// A plain symbol is only evidence of decoration when its caller can also
// corroborate the destination. Preserve independently meaningful labels.
pub(crate) fn plain_symbol_fragment(doc: &Document, anchor: NodeId) -> Option<&str> {
    if !doc.tag_name_is(anchor, "a") {
        return None;
    }
    let fragment = doc.get_attr(anchor, "href")?.strip_prefix('#')?;
    if fragment.is_empty()
        || !matches!(doc.text_content(anchor).trim(), "#" | "¶" | "§" | "🔗")
        || doc.children(anchor).iter().any(|&node| !doc.is_text(node) && !doc.is_comment(node))
        || doc.attr_names(anchor).iter().any(|name| {
            matches!(name.as_str(), "id" | "title" | "role" | "alt") || name.starts_with("aria-")
        })
    {
        return None;
    }
    Some(fragment)
}

// A direct actions wrapper is decorative only with the exact corroborated
// decorative shape: own-ID plain symbol plus a sole Copy link label.
pub(crate) fn copy_link_actions_widget(doc: &Document, heading: NodeId, widget: NodeId) -> bool {
    let Some(id) = doc.get_attr(heading, "id") else { return false };
    if doc.parent(widget) != Some(heading) || !doc.tag_name_is(widget, "div")
        || !doc.get_attr(widget, "class").is_some_and(|value| value.split_whitespace().any(|token| token == "actions"))
        || doc.attr_names(widget).iter().any(|name| !matches!(name.as_str(), "class" | "style"))
    {
        return false;
    }
    let mut anchor_seen = false;
    let mut label = String::new();
    for &node in doc.children(widget) {
        if doc.is_comment(node) { continue; }
        if doc.is_text(node) {
            label.push_str(&doc.text_content(node));
        } else if doc.tag_name_is(node, "span")
            && doc.attr_names(node).iter().all(|name| matches!(name.as_str(), "class" | "style"))
            && doc.children(node).iter().all(|&child| doc.is_text(child) || doc.is_comment(child))
        {
            label.push_str(&doc.text_content(node));
        } else if !anchor_seen && plain_symbol_fragment(doc, node) == Some(id) {
            anchor_seen = true;
        } else {
            return false;
        }
    }
    anchor_seen && label.trim().eq_ignore_ascii_case("copy link")
}

pub(crate) fn count_words(text: &str) -> usize {
    if text.is_empty() {
        return 0;
    }

    let mut cjk_count = 0;
    let mut word_count = 0;
    let mut in_word = false;

    for ch in text.chars() {
        match ch {
            '\u{3040}'..='\u{309F}' | // Hiragana
            '\u{30A0}'..='\u{30FF}' | // Katakana
            '\u{3400}'..='\u{4DBF}' | // CJK Extension A
            '\u{4E00}'..='\u{9FFF}' | // CJK Unified Ideographs
            '\u{F900}'..='\u{FAFF}' | // CJK Compatibility Ideographs
            '\u{AC00}'..='\u{D7AF}'   // Korean Hangul
            => {
                cjk_count += 1;
                in_word = false;
            }
            c if c == '\u{0000}' || (c <= ' ' && c != '\0') => {
                in_word = false;
            }
            _ => {
                if !in_word {
                    word_count += 1;
                    in_word = true;
                }
            }
        }
    }

    cjk_count + word_count
}

pub(crate) fn contains_ascii_case_insensitive(text: &str, needle: &str) -> bool {
    text.as_bytes()
        .windows(needle.len())
        .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
}

pub(crate) fn normalize_whitespace_into(text: &str, out: &mut String) {
    out.clear();
    let leading_space = text.chars().next().is_some_and(char::is_whitespace);
    let trailing_space = text.chars().last().is_some_and(char::is_whitespace);
    let mut pending_space = false;
    for ch in text.chars() {
        if ch.is_whitespace() {
            pending_space = true;
        } else {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            out.push(ch);
            pending_space = false;
        }
    }
    if leading_space {
        out.insert(0, ' ');
    }
    if trailing_space && !out.ends_with(' ') {
        out.push(' ');
    }
}

/// Canonicalize text for title/heading comparison: normalize smart quotes,
/// dashes, ellipses, and whitespace; lowercase.
pub(crate) fn normalize_text(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '\u{00A0}' => result.push(' '),
            '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => result.push('\''),
            '\u{2012}' | '\u{2013}' | '\u{2014}' | '\u{2015}' => result.push('-'),
            '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => result.push('"'),
            '\u{2026}' => result.push_str("..."),
            _ => result.push(ch),
        }
    }

    let mut out = String::with_capacity(result.len());
    let mut prev_space = false;
    for ch in result.chars() {
        if ch.is_whitespace() {
            if !prev_space {
                out.push(' ');
                prev_space = true;
            }
        } else {
            out.push(ch);
            prev_space = false;
        }
    }

    out.trim().to_lowercase()
}

/// Decode common HTML entities in a string.
pub(crate) fn decode_html_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }

    let mut result = String::with_capacity(text.len());
    let mut i = 0;
    let chars: Vec<char> = text.chars().collect();

    while i < chars.len() {
        if chars[i] == '&' {
            if let Some(semi) = chars[i..].iter().position(|&c| c == ';') {
                let entity = &chars[i..i + semi + 1];
                match entity.iter().collect::<String>().as_str() {
                    "&amp;" => {
                        result.push('&');
                        i += 5;
                        continue;
                    }
                    "&lt;" => {
                        result.push('<');
                        i += 4;
                        continue;
                    }
                    "&gt;" => {
                        result.push('>');
                        i += 4;
                        continue;
                    }
                    "&quot;" => {
                        result.push('"');
                        i += 6;
                        continue;
                    }
                    "&apos;" => {
                        result.push('\'');
                        i += 6;
                        continue;
                    }
                    "&nbsp;" => {
                        result.push(' ');
                        i += 6;
                        continue;
                    }
                    ent if ent.starts_with("&#x") => {
                        if let Ok(codepoint) =
                            u32::from_str_radix(&ent[3..ent.len() - 1].to_lowercase(), 16)
                            && let Some(c) = char::from_u32(codepoint)
                        {
                            result.push(c);
                        }
                        i += ent.len();
                        continue;
                    }
                    ent if ent.starts_with("&#") => {
                        if let Ok(codepoint) = ent[2..ent.len() - 1].parse::<u32>()
                            && let Some(c) = char::from_u32(codepoint)
                        {
                            result.push(c);
                        }
                        i += ent.len();
                        continue;
                    }
                    _ => {
                        result.push('&');
                        i += 1;
                        continue;
                    }
                }
            } else {
                result.push('&');
                i += 1;
            }
        } else {
            result.push(chars[i]);
            i += 1;
        }
    }

    result
}

/// Escape HTML special characters.
pub(crate) fn escape_html(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => result.push_str("&amp;"),
            '<' => result.push_str("&lt;"),
            '>' => result.push_str("&gt;"),
            '"' => result.push_str("&quot;"),
            _ => result.push(ch),
        }
    }
    result
}

/// Extract the domain from a URL, stripping protocol, www prefix, port, and path.
pub(crate) fn extract_domain(url: &str) -> String {
    let stripped = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);

    let hostname = stripped.split('/').next().unwrap_or(stripped);
    let hostname = hostname.split(':').next().unwrap_or(hostname);

    hostname
        .strip_prefix("www.")
        .unwrap_or(hostname)
        .to_lowercase()
}

pub fn is_absolute_url(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

pub(crate) fn extract_date(iso_date: &str) -> String {
    iso_date.split('T').next().unwrap_or("").to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_count_words_english() {
        assert_eq!(count_words("hello world"), 2);
        assert_eq!(count_words(""), 0);
        assert_eq!(count_words("one"), 1);
        assert_eq!(count_words("  hello   world  "), 2);
    }

    #[test]
    fn test_count_words_cjk() {
        assert_eq!(count_words("日本語のテスト"), 7);
        assert_eq!(count_words("你好世界"), 4);
        assert_eq!(count_words("Hello 你好 World"), 4);
    }

    #[test]
    fn test_normalize_text() {
        let result = normalize_text("Hello World\u{2014}A Test\u{00A0}Case");
        assert_eq!(result, "hello world-a test case");

        let result = normalize_text("\u{201C}quoted\u{201D}");
        assert_eq!(result, "\"quoted\"");

        let result = normalize_text("Title\u{2026}");
        assert_eq!(result, "title...");
    }

    #[test]
    fn test_decode_html_entities() {
        assert_eq!(decode_html_entities("&amp;"), "&");
        assert_eq!(decode_html_entities("&lt;div&gt;"), "<div>");
        assert_eq!(decode_html_entities("&quot;hello&quot;"), "\"hello\"");
        assert_eq!(decode_html_entities("&apos;test&apos;"), "'test'");
        assert_eq!(decode_html_entities("&nbsp;space"), " space");
        assert_eq!(decode_html_entities("&#60;"), "<");
        assert_eq!(decode_html_entities("&#x3E;"), ">");
        assert_eq!(decode_html_entities("no entities"), "no entities");
    }

    #[test]
    fn test_escape_html() {
        assert_eq!(escape_html("<div>"), "&lt;div&gt;");
        assert_eq!(escape_html("a & b"), "a &amp; b");
        assert_eq!(escape_html("\"quoted\""), "&quot;quoted&quot;");
    }
}
