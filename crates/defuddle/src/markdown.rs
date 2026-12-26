use crate::dom::{Document, NodeId};
use crate::pipeline::Diagnostics;
use htmd::element_handler::{HandlerResult, Handlers};
use htmd::{
    Element, HtmlToMarkdown,
    options::{HeadingStyle, LinkStyle},
};
use std::borrow::Cow;
use std::sync::OnceLock;

static WBR_TAG_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static FOOTNOTE_REF_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static CHECKED_CHECKBOX_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static UNCHECKED_CHECKBOX_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static MARK_TAG_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static DEL_TAG_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static PROTOCOL_RELATIVE_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static ORIGIN_URL_RE: OnceLock<regex_lite::Regex> = OnceLock::new();

fn format_markdown_link_destination(href: &str) -> Option<String> {
    if crate::sanitize::is_dangerous_url(href) {
        return None;
    }
    let escaped = href
        .replace('\\', "\\\\")
        .replace('<', "%3C")
        .replace('>', "%3E")
        .replace('\n', "%0A")
        .replace('\r', "%0D")
        .replace('\t', "%09");
    Some(if escaped.chars().any(char::is_whitespace) {
        format!("<{escaped}>")
    } else {
        escape_link_parens(&escaped)
    })
}

fn is_valid_html_attribute_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || matches!(first, '_' | ':'))
        && chars.all(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | ':' | '-')
        })
}

fn encode_markdown_unsafe(value: &str) -> Cow<'_, str> {
    if !value
        .chars()
        .any(|ch| matches!(ch, '\n' | '\r' | '&' | '<' | '>' | '"' | '\'' | '`' | '\\' | '[' | ']'))
    {
        return Cow::Borrowed(value);
    }
    let mut encoded = String::with_capacity(value.len() + 16);
    for ch in value.chars() {
        match ch {
            '\n' | '\r' | '&' | '<' | '>' | '"' | '\'' | '`' | '\\' | '[' | ']' => {
                encoded.push_str(&format!("&#{};", ch as u32));
            }
            _ => encoded.push(ch),
        }
    }
    Cow::Owned(encoded)
}

fn serialize_inert_iframe_attributes(attrs: &[html5ever::Attribute]) -> String {
    let mut output = String::new();
    for attr in attrs {
        let name = &*attr.name.local;
        let lower = name.to_ascii_lowercase();
        if !is_valid_html_attribute_name(name) || lower.starts_with("on") || lower == "srcdoc" {
            continue;
        }
        let is_url_attribute =
            matches!(lower.as_str(), "href" | "src" | "action" | "formaction" | "xlink:href");
        if is_url_attribute
            && crate::sanitize::is_dangerous_url_with_inline_image(
                attr.value.as_ref(),
                lower != "src",
            )
        {
            continue;
        }
        output.push(' ');
        output.push_str(name);
        output.push_str("=\"");
        output.push_str(&encode_markdown_unsafe(attr.value.as_ref()));
        output.push('"');
    }
    output
}

fn conversion_failure_fallback(content: &str) -> String {
    let longest_backtick_run = content.split(|ch| ch != '`').map(str::len).max().unwrap_or(0);
    let fence = "`".repeat((longest_backtick_run + 1).max(3));
    format!(
        "Partial conversion completed with errors. Original HTML:\n\n{fence}html\n{content}\n{fence}"
    )
}

/// Convert HTML content to Markdown using htmd (Turndown.js-compatible) with
/// custom element handlers matching the upstream Defuddle Turndown rules.
pub(crate) fn html_to_markdown(html: &str) -> String {
    html_to_markdown_internal(html, None)
}

pub(crate) fn html_to_markdown_with_diagnostics(
    html: &str,
    diagnostics: &mut Diagnostics,
) -> String {
    html_to_markdown_internal(html, Some(diagnostics))
}

fn html_to_markdown_internal(html: &str, mut diagnostics: Option<&mut Diagnostics>) -> String {
    let cleaned = preprocess_html_for_markdown_with_diagnostics(html, &mut diagnostics);

    convert_cleaned_html_to_markdown(&cleaned, &mut diagnostics, false)
}

fn convert_cleaned_html_to_markdown(
    cleaned: &str,
    diagnostics: &mut Option<&mut Diagnostics>,
    explicit_notes: bool,
) -> String {
    let converter = build_converter(explicit_notes);

    let converted = measure_phase(diagnostics, "markdown convert", || {
        converter.convert(cleaned)
    });
    match converted {
        Ok(md) => measure_phase(diagnostics, "markdown postprocess", || {
            postprocess_markdown(&md)
        }),
        Err(_) => conversion_failure_fallback(cleaned),
    }
}

fn measure_phase<T>(
    diagnostics: &mut Option<&mut Diagnostics>,
    name: &'static str,
    operation: impl FnOnce() -> T,
) -> T {
    if let Some(diagnostics) = diagnostics.as_deref_mut() {
        diagnostics.measure(name, operation)
    } else {
        operation()
    }
}

/// Build the HtmlToMarkdown converter with all custom handlers.
fn build_converter(explicit_notes: bool) -> HtmlToMarkdown {
    let mut builder = HtmlToMarkdown::builder()
        .options(htmd::options::Options {
            heading_style: HeadingStyle::Atx,
            link_style: LinkStyle::Inlined,
            bullet_list_marker: htmd::options::BulletListMarker::Dash,
            ul_bullet_spacing: 1,
            ol_number_spacing: 1,
            list_item_tab_indentation: true,
            ..Default::default()
        })
        .skip_tags(vec!["script", "style", "noscript"]);

    // Convert <mark> to ==text==.
    builder = builder.add_handler(
        vec!["mark"],
        |_h: &dyn Handlers, el: Element| -> Option<HandlerResult> {
            let children = _h.walk_children(el.node);
            Some(HandlerResult {
                content: format!("=={}==", children.content),
                markdown_translated: true,
            })
        },
    );

    // Convert <del>, <s>, and <strike> to ~~text~~.
    builder = builder.add_handler(
        vec!["del", "s", "strike"],
        |_h: &dyn Handlers, el: Element| -> Option<HandlerResult> {
            let children = _h.walk_children(el.node);
            Some(HandlerResult {
                content: format!("~~{}~~", children.content),
                markdown_translated: true,
            })
        },
    );

    builder = builder.add_handler(
        vec!["a"],
        |_h: &dyn Handlers, el: Element| -> Option<HandlerResult> {
            let href = el
                .attrs
                .iter()
                .find(|a| &*a.name.local == "href")
                .map(|a| a.value.as_ref())
                .unwrap_or("");
            let children = _h.walk_children(el.node);
            let content = if href.is_empty() {
                children.content
            } else {
                let Some(destination) = format_markdown_link_destination(href) else {
                    return Some(HandlerResult {
                        content: children.content,
                        markdown_translated: true,
                    });
                };
                let title = el
                    .attrs
                    .iter()
                    .find(|a| &*a.name.local == "title")
                    .map(|a| {
                        format!(
                            " \"{}\"",
                            a.value
                                .replace(['\r', '\n'], " ")
                                .replace('\\', "\\\\")
                                .replace('"', "\\\"")
                        )
                    })
                    .unwrap_or_default();
                let label = children.content.trim_start_matches(['\t', '\n', '\r', ' ']);
                let label_end = label.trim_end_matches(['\t', '\n', '\r', ' ']).len();
                let trailing_whitespace = &label[label_end..];
                let label = &label[..label_end];
                let mut markdown_link = format!("[{label}]({destination}{title})");
                markdown_link.push_str(trailing_whitespace);
                markdown_link
            };
            Some(HandlerResult {
                content,
                markdown_translated: true,
            })
        },
    );

    // Convert supported embeds while preserving unknown iframes.
    builder = builder.add_handler(
        vec!["iframe"],
        |_h: &dyn Handlers, el: Element| -> Option<HandlerResult> {
            let src = el
                .attrs
                .iter()
                .find(|a| &*a.name.local == "src")
                .map(|a| a.value.as_ref())
                .unwrap_or("");
            if let Some(content) = crate::embeds::iframe_to_markdown(src) {
                Some(HandlerResult {
                    content,
                    markdown_translated: true,
                })
            } else {
                let attrs = serialize_inert_iframe_attributes(el.attrs);
                Some(HandlerResult {
                    content: format!("<iframe{attrs}></iframe>"),
                    markdown_translated: true,
                })
            }
        },
    );

    // Convert footnote citations to Markdown references.
    builder = builder.add_handler(
        vec!["sup"],
        |_h: &dyn Handlers, el: Element| -> Option<HandlerResult> {
            let id = el
                .attrs
                .iter()
                .find(|a| &*a.name.local == "id")
                .map(|a| a.value.as_ref())
                .unwrap_or("");
            if let Some(fnref) = id.strip_prefix("fnref:") {
                let primary = fnref.split('-').next().unwrap_or(fnref);
                Some(HandlerResult {
                    content: format!("[^{primary}] "),
                    markdown_translated: true,
                })
            } else {
                None
            }
        },
    );

    // Helper: recursively collect text from a markup5ever_rcdom node
    fn collect_rcdom_text(node: &markup5ever_rcdom::Handle, text: &mut String) {
        for child in &*node.children.borrow() {
            match &child.data {
                markup5ever_rcdom::NodeData::Text { contents } => {
                    text.push_str(contents.borrow().as_ref());
                }
                markup5ever_rcdom::NodeData::Element { .. } => {
                    let is_backref =
                        if let markup5ever_rcdom::NodeData::Element { attrs, .. } = &child.data {
                            attrs
                                .borrow()
                                .iter()
                                .find(|attr| &*attr.name.local == "href")
                                .is_some_and(|attr| attr.value.as_ref().starts_with("#fnref:"))
                        } else {
                            false
                        };
                    if !is_backref {
                        collect_rcdom_text(child, text);
                    }
                }
                _ => {}
            }
        }
    }

    fn collect_rcdom_markdown(node: &markup5ever_rcdom::Handle, output: &mut String) {
        match &node.data {
            markup5ever_rcdom::NodeData::Text { contents } => {
                output.push_str(contents.borrow().as_ref());
            }
            markup5ever_rcdom::NodeData::Element { name, attrs, .. } => {
                let mut inner = String::new();
                for child in &*node.children.borrow() {
                    collect_rcdom_markdown(child, &mut inner);
                }
                let tag = &*name.local;
                match tag {
                    "em" | "i" => output.push_str(&format!("*{}*", inner.trim())),
                    "strong" | "b" => output.push_str(&format!("**{}**", inner.trim())),
                    "code" => output.push_str(&format!("`{}`", inner)),
                    "ul" | "ol" => {
                        let mut first = true;
                        for child in &*node.children.borrow() {
                            if let markup5ever_rcdom::NodeData::Element { name, .. } = &child.data
                                && &*name.local == "li"
                            {
                                let mut item = String::new();
                                collect_rcdom_markdown(child, &mut item);
                                output.push_str(&format!(
                                    "{}- {}",
                                    if first { "\n\n" } else { "\n" },
                                    item.trim()
                                ));
                                first = false;
                            }
                        }
                        if !first {
                            output.push_str("\n\n");
                        }
                    }
                    "a" => {
                        let attrs = attrs.borrow();
                        let href = attrs
                            .iter()
                            .find(|attr| &*attr.name.local == "href")
                            .map(|attr| attr.value.to_string())
                            .unwrap_or_default();
                        let title = attrs
                            .iter()
                            .find(|attr| &*attr.name.local == "title")
                            .map(|attr| attr.value.to_string())
                            .unwrap_or_default();
                        if title.is_empty() {
                            output.push_str(&format!("[{}]({})", inner.trim(), href));
                        } else {
                            output.push_str(&format!("[{}]({} \"{}\")", inner.trim(), href, title));
                        }
                    }
                    _ => output.push_str(&inner),
                }
            }
            _ => {
                for child in &*node.children.borrow() {
                    collect_rcdom_markdown(child, output);
                }
            }
        }
    }

    // Convert the canonical footnote section to Markdown definitions.
    builder = builder.add_handler(
        vec!["div"],
        move |_h: &dyn Handlers, el: Element| -> Option<HandlerResult> {
            let is_footnotes = el
                .attrs
                .iter()
                .any(|a| (&*a.name.local == "id" && a.value.as_ref() == "footnotes")
                    || (explicit_notes && &*a.name.local == "class" && a.value.as_ref() == "defuddle-explicit-footnotes"));
            if !is_footnotes {
                return _h.fallback(el);
            }
            // Walk children to extract <li id="fn:N"> with links
            let mut result = String::new();
            for child in &*el.node.children.borrow() {
                if let markup5ever_rcdom::NodeData::Element { ref name, .. } = child.data
                    && &*name.local == "ol"
                {
                    for li in &*child.children.borrow() {
                        if let markup5ever_rcdom::NodeData::Element {
                            ref name,
                            ref attrs,
                            ..
                        } = li.data
                            && &*name.local == "li"
                        {
                            let li_attrs = attrs.borrow();
                            let lid = li_attrs
                                .iter()
                                .find(|a| &*a.name.local == "id")
                                .map(|a| a.value.as_ref())
                                .unwrap_or("");
                            if let Some(num) = lid
                                .strip_prefix("fn:")
                                .or_else(|| lid.strip_prefix("fn-"))
                            {
                                // Collect text from all children, skipping backref <a> links
                                let mut text = String::new();
                                for lc in &*li.children.borrow() {
                                    match &lc.data {
                                        markup5ever_rcdom::NodeData::Text { contents } => {
                                            text.push_str(contents.borrow().as_ref());
                                        }
                                        markup5ever_rcdom::NodeData::Element {
                                            name,
                                            attrs,
                                            ..
                                        } => {
                                            let tag = &*name.local;
                                            if explicit_notes && tag == "div" && attrs.borrow().iter().any(|attr| {
                                                &*attr.name.local == "class"
                                                    && attr.value.as_ref() == "defuddle-note-content"
                                            }) {
                                                // Explicit note bodies use the same converter as
                                                // the article, preserving math and inline spacing.
                                                text.push_str(_h.walk_children(lc).content.trim());
                                            } else if tag == "a" {
                                                let a_attrs = attrs.borrow();
                                                let href = a_attrs
                                                    .iter()
                                                    .find(|a| &*a.name.local == "href")
                                                    .map(|a| a.value.as_ref())
                                                    .unwrap_or("");
                                                let title = a_attrs
                                                    .iter()
                                                    .find(|a| &*a.name.local == "title")
                                                    .map(|a| a.value.as_ref())
                                                    .unwrap_or("");
                                                if href.starts_with("#fnref:") {
                                                    // Backref link — skip
                                                    continue;
                                                }
                                                if !text.is_empty() && !text.ends_with(' ') {
                                                    text.push(' ');
                                                }
                                                let mut link_text = String::new();
                                                collect_rcdom_text(lc, &mut link_text);
                                                if title.is_empty() {
                                                    text.push_str(&format!(
                                                        "[{}]({})",
                                                        link_text.trim(),
                                                        href
                                                    ));
                                                } else {
                                                    text.push_str(&format!(
                                                        "[{}]({} \"{}\")",
                                                        link_text.trim(),
                                                        href,
                                                        title
                                                    ));
                                                }
                                                text.push(' ');
                                            } else {
                                                // Collect text from other elements recursively
                                                let is_block = matches!(
                                                    tag,
                                                    "p" | "div"
                                                        | "section"
                                                        | "blockquote"
                                                        | "ul"
                                                        | "ol"
                                                );
                                                if is_block
                                                    && !text.is_empty()
                                                    && !text.ends_with([' ', '\n'])
                                                {
                                                    text.push_str("\n\n");
                                                }
                                                collect_rcdom_markdown(lc, &mut text);
                                            }
                                        }
                                        _ => {}
                                    }
                                }
                                let trimmed = text.trim();
                                if !trimmed.is_empty() {
                                    result.push_str(&format!("[^{num}]: {trimmed}\n\n"));
                                }
                            }
                        }
                    }
                }
            }
            if result.is_empty() {
                // In an explicit-note run, an unrelated authored #footnotes
                // remains ordinary content rather than being reinterpreted
                // or lost when our separate generated section is added.
                if explicit_notes { _h.fallback(el) } else { None }
            } else {
                Some(HandlerResult {
                    content: result.trim().to_string(),
                    markdown_translated: true,
                })
            }
        },
    );

    // Convert canonical callouts to blockquotes, following the upstream rule.
    builder = builder.add_handler(
        vec!["div"],
        move |_h: &dyn Handlers, el: Element| -> Option<HandlerResult> {
            let has_callout = el
                .attrs
                .iter()
                .any(|a| &*a.name.local == "data-callout");
            let has_callout_class = el.attrs.iter().any(|a| {
                &*a.name.local == "class"
                    && a.value.as_ref().split_whitespace().any(|c| c == "callout")
            });
            if !has_callout || !has_callout_class {
                return _h.fallback(el);
            }

            let ct = el
                .attrs
                .iter()
                .find(|a| &*a.name.local == "data-callout")
                .map(|a| a.value.as_ref())
                .unwrap_or("note");

            let fold = el
                .attrs
                .iter()
                .find(|a| &*a.name.local == "data-callout-fold")
                .map(|a| a.value.as_ref())
                .unwrap_or("");
            let fold_indicator = if fold == "-" || fold == "+" { fold } else { "" };

            // Find title from .callout-title-inner child
            let mut title = String::new();
            let mut content_node: Option<markup5ever_rcdom::Handle> = None;

            for child in &*el.node.children.borrow() {
                if let markup5ever_rcdom::NodeData::Element {
                    ref name,
                    ref attrs,
                    ..
                } = child.data
                {
                    let classes = attrs.borrow();
                    if &*name.local == "div" {
                        let class_str = classes
                            .iter()
                            .find(|a| &*a.name.local == "class")
                            .map(|a| a.value.as_ref())
                            .unwrap_or("");
                        if class_str.contains("callout-content") {
                            content_node = Some(child.clone());
                        } else if class_str.contains("callout-title") {
                            // Extract title from inner div
                            for tc in &*child.children.borrow() {
                                if let markup5ever_rcdom::NodeData::Element {
                                    ref name,
                                    ref attrs,
                                    ..
                                } = tc.data
                                {
                                    let tc_attrs = attrs.borrow();
                                    let tc_class = tc_attrs
                                        .iter()
                                        .find(|a| &*a.name.local == "class")
                                        .map(|a| a.value.as_ref())
                                        .unwrap_or("");
                                    if &*name.local == "div"
                                        && tc_class.contains("callout-title-inner")
                                    {
                                        title = tc
                                            .children
                                            .borrow()
                                            .iter()
                                            .filter_map(|n| {
                                                if let markup5ever_rcdom::NodeData::Text {
                                                    ref contents,
                                                } = n.data
                                                {
                                                    Some(contents.borrow().to_string())
                                                } else {
                                                    None
                                                }
                                            })
                                            .collect::<String>();
                                    }
                                }
                            }
                        }
                    }
                }
            }

            if title.is_empty() {
                title = ct
                    .chars()
                    .enumerate()
                    .map(|(i, c)| if i == 0 { c.to_ascii_uppercase() } else { c })
                    .collect();
            }

            // Convert content to markdown
            let body_md = if let Some(ref cn) = content_node {
                _h.walk_children(cn).content
            } else {
                _h.walk_children(el.node).content
            };
            let body_trimmed = body_md.trim();

            // Format as blockquote with > prefix on each line
            let lines: Vec<&str> = body_trimmed.lines().collect();
            let quoted = if lines.is_empty() {
                String::new()
            } else {
                lines
                    .iter()
                    .map(|l| format!("> {}", l))
                    .collect::<Vec<_>>()
                    .join("\n")
            };

            let result = if quoted.is_empty() {
                format!("\n> [!{}]{} {}\n", ct, fold_indicator, title)
            } else {
                format!("\n> [!{}]{} {}\n{}\n", ct, fold_indicator, title, quoted)
            };

            Some(HandlerResult {
                content: result,
                markdown_translated: true,
            })
        },
    );

    builder.build()
}

fn preprocess_html_for_markdown_with_diagnostics<'a>(
    html: &'a str,
    diagnostics: &mut Option<&mut Diagnostics>,
) -> Cow<'a, str> {
    let html = preprocess_html_text_with_diagnostics(html, diagnostics);
    measure_phase(diagnostics, "markdown preprocess dom", || {
        if !html.contains("<img") && !html.contains("<table") && !html.contains("<iframe") {
            html
        } else {
            Cow::Owned(preprocess_html_dom(&html))
        }
    })
}

fn preprocess_html_text(html: &str) -> Cow<'_, str> {
    let mut diagnostics = None;
    preprocess_html_text_with_diagnostics(html, &mut diagnostics)
}

fn preprocess_html_text_with_diagnostics<'a>(
    html: &'a str,
    diagnostics: &mut Option<&mut Diagnostics>,
) -> Cow<'a, str> {
    let html = measure_phase(diagnostics, "markdown text basic", || {
        let mut html: Cow<'a, str> = Cow::Borrowed(html);
        // Keep cell breaks as elements for htmd's table handler. The DOM
        // preprocessing path converts ordinary breaks outside cells as before.
        let has_table = html.contains("<table");
        for (pattern, replacement) in [
            ("&nbsp;", " "),
            ("<br>", "\n"),
            ("<br/>", "\n"),
            ("<br />", "\n"),
        ] {
            if has_table && pattern.starts_with("<br") {
                continue;
            }
            if html.contains(pattern) {
                html = Cow::Owned(html.replace(pattern, replacement));
            }
        }
        html
    });

    let html = if html.contains("<wbr") {
        measure_phase(diagnostics, "markdown text wbr", move || {
            let re = WBR_TAG_RE
                .get_or_init(|| regex_lite::Regex::new(r"<wbr\s*/?>").unwrap());
            replace_all_if_changed(html, re, "")
        })
    } else {
        html
    };

    let html = if html.contains("footnote-ref") {
        measure_phase(diagnostics, "markdown text footnotes", move || {
            convert_footnotes_to_markdown(html)
        })
    } else {
        html
    };

    let html = if html.contains("checkbox") {
        measure_phase(diagnostics, "markdown text tasks", move || {
            convert_task_lists(html)
        })
    } else {
        html
    };

    let has_inline_formatting = html.contains("<mark")
        || html.contains("<del")
        || html.contains("<strike")
        || html.contains("<s>")
        || html.contains("<s ");
    if has_inline_formatting {
        measure_phase(diagnostics, "markdown text inline", move || {
            convert_inline_formatting(html)
        })
    } else {
        html
    }
}

fn preprocess_html_dom(html: &str) -> String {
    // The DOM pass only changes image sources/alt text, table attributes, and
    // iframe embeds. Avoid reparsing ordinary article fragments that do not
    // contain any of those elements.
    if !html.contains("<img") && !html.contains("<table") && !html.contains("<iframe") {
        return html.to_string();
    }

    let mut doc = Document::parse(html);
    let root = doc
        .query_selector_all("body")
        .first()
        .copied()
        .unwrap_or(doc.root());
    preprocess_markdown_dom(&mut doc, root);
    doc.inner_html(root)
}

fn preprocess_markdown_dom(doc: &mut Document, root: NodeId) {
    for id in doc.query_selector_all_in_subtree(root, "img") {
        // Markdown output intentionally omits image alt text. Captions and
        // surrounding text remain in the document, while alt text often
        // duplicates or exposes noisy accessibility labels from the page.
        doc.set_attr(id, "alt", "");

        let Some(srcset) = doc.get_attr(id, "srcset").map(str::to_owned) else {
            continue;
        };
        if let Some(best_url) = get_best_image_src(&srcset) {
            if doc.get_attr(id, "src").is_some() {
                doc.set_attr(id, "data-srcset", &srcset);
            }
            doc.set_attr(id, "src", &best_url);
        }
    }

    let tables = doc.query_selector_all_in_subtree(root, "table");
    if !tables.is_empty() {
        // Only the cell handler needs actual <br> tags; preserve the
        // established text preprocessing for ordinary prose in table pages.
        for br in doc.query_selector_all_in_subtree(root, "br") {
            if !doc.has_closest(br, &["td", "th"]) && doc.attr_names(br).is_empty() {
                doc.replace_with_html(br, "<body>\n</body>");
            }
        }
    }
    for id in tables {
        for attr in doc.attr_names(id).to_vec() {
            doc.remove_attr(id, &attr);
        }
    }

    for id in doc.query_selector_all_in_subtree(root, "iframe") {
        let Some(src) = doc.get_attr(id, "src").map(str::to_owned) else {
            continue;
        };
        if let Some(url) = crate::embeds::iframe_target_url(&src) {
            doc.replace_with_html(
                id,
                &format!(
                    r#"<img src="{}" alt="">"#,
                    crate::content_utils::escape_html(&url)
                ),
            );
        }
    }
}

/// Postprocess markdown to clean up artifacts.
/// Ported from TypeScript createMarkdownContent post-processing.
fn postprocess_markdown(md: &str) -> String {
    MarkdownPostprocessor::new(md).run()
}

#[derive(Clone, Copy)]
struct Fence<'a> {
    marker: u8,
    length: usize,
    quote_depth: usize,
    list_prefix: &'a str,
}

fn indentation_columns(line: &str) -> usize {
    line.bytes().take_while(|byte| matches!(byte, b' ' | b'\t'))
        .fold(0, |column, byte| if byte == b'\t' {
            (column / 4 + 1) * 4
        } else {
            column + 1
        })
}

fn quote_prefix(line: &str) -> (usize, &str) {
    let mut body = line.trim_start_matches([' ', '\t']);
    let mut depth = 0;
    while let Some(rest) = body.strip_prefix('>') {
        depth += 1;
        body = rest.trim_start_matches([' ', '\t']);
    }
    (depth, body)
}

fn fence_candidate(line: &str) -> Option<(Fence<'_>, &str)> {
    let (quote_depth, body) = quote_prefix(line);
    let marker = *body.as_bytes().first()?;
    if !matches!(marker, b'`' | b'~') {
        return None;
    }
    let length = body.bytes().take_while(|&byte| byte == marker).count();
    if length < 3 {
        return None;
    }
    let (list_prefix, _) = list_indentation(line);
    Some((Fence { marker, length, quote_depth, list_prefix }, &body[length..]))
}

struct MarkdownPostprocessor<'a> {
    source: &'a str,
    output: String,
    fence: Option<Fence<'a>>,
    previous_blank: bool,
    filled_table_separator: bool,
    previous_nonempty_is_list: bool,
    previous_nonempty_indent: usize,
    previous_hn_metadata: bool,
}

impl<'a> MarkdownPostprocessor<'a> {
    fn new(source: &'a str) -> Self {
        Self {
            source,
            output: String::with_capacity(source.len()),
            fence: None,
            previous_blank: false,
            filled_table_separator: false,
            previous_nonempty_is_list: false,
            previous_nonempty_indent: 0,
            previous_hn_metadata: false,
        }
    }

    fn run(mut self) -> String {
        let source = remove_leading_markdown_title(self.source);
        let mut lines = source.lines().peekable();
        let mut previous_line = None;

        while let Some(line) = lines.next() {
            let next_line = lines.peek().copied();

            let candidate = fence_candidate(line);
            if let Some(open) = self.fence {
                let list_indent = indentation_columns(open.list_prefix);
                let current_indent = indentation_columns(line);
                // Leaving either container ends an unclosed fence. A literal
                // extra quote marker or deeper list-code delimiter is not a
                // closing delimiter in the opening container.
                let leaves_quote = open.quote_depth > 0 && quote_prefix(line).0 < open.quote_depth;
                let leaves_list = list_indent > 0 && current_indent < list_indent;
                if !line.trim().is_empty() && (leaves_quote || leaves_list) {
                    self.fence = None;
                    // The prior blank is a container boundary, not spacing
                    // between tight list items in the same container.
                    self.previous_nonempty_indent = 0;
                    self.previous_nonempty_is_list = false;
                } else {
                    let before_outer_list_sibling = list_indent > 0
                        && next_line.is_some_and(|next| !next.trim().is_empty()
                            && indentation_columns(next) < list_indent);
                    if line.is_empty() && open.quote_depth == 0 && !before_outer_list_sibling {
                        self.output.push_str(open.list_prefix);
                    }
                    self.output.push_str(line);
                    self.output.push('\n');
                    if candidate.is_some_and(|(close, info)| {
                        close.marker == open.marker && close.length >= open.length
                            && close.quote_depth == open.quote_depth && info.trim().is_empty()
                            && (list_indent == 0 || current_indent.saturating_sub(list_indent) <= 3)
                    }) {
                        self.fence = None;
                    }
                    self.previous_blank = false;
                    self.previous_hn_metadata = false;
                    previous_line = Some(line);
                    continue;
                }
            }

            if let Some((open, info)) = candidate {
                // A backtick fence's info string cannot contain backticks.
                // Preserve a line starting with a multi-backtick inline span
                // as before, but do not disable cleanup on subsequent lines.
                let is_inline = open.marker == b'`' && info.contains('`');
                self.output.push_str(open.list_prefix);
                self.flush_line(line.trim(), true);
                self.fence = if is_inline { None } else { Some(open) };
                self.previous_blank = false;
                self.filled_table_separator = false;
                self.previous_nonempty_is_list = false;
                self.previous_nonempty_indent = open.list_prefix.len();
                self.previous_hn_metadata = false;
                previous_line = Some(line);
                continue;
            }

            if is_quote_only_line(line) {
                let quote_line = line;
                while lines.peek().is_some_and(|next| is_quote_only_line(next)) {
                    lines.next();
                }
                if next_line.is_some_and(is_quote_only_line) {
                    self.flush_line(quote_line.trim_end(), false);
                    previous_line = Some(line);
                    continue;
                }
            }

            if line.trim() == "* * *"
                && previous_line.is_some_and(|previous| previous.trim().is_empty())
                && next_line.is_some_and(|next| next.trim().is_empty())
            {
                let (prefix, _) = list_indentation(line);
                self.flush_line(&format!("{prefix}---"), false);
                previous_line = Some(line);
                continue;
            }

            if line.trim() == "·"
                && previous_line.is_some_and(|previous| previous.trim().is_empty())
                && next_line.is_some_and(|next| next.trim().is_empty())
            {
                self.output.push_str(" \n");
                self.previous_blank = false;
                previous_line = Some(line);
                continue;
            }

            if line.trim().is_empty()
                && self.previous_hn_metadata
                && next_line.is_some_and(is_hn_story_line)
            {
                previous_line = Some(line);
                continue;
            }

            if is_hn_story_line(line)
                && next_line.is_some_and(|next| next.trim().is_empty())
                && lines.clone().nth(1).is_some_and(is_hn_metadata_line)
            {
                lines.next().expect("peeked blank line");
                let metadata = lines.next().expect("peeked Hacker News metadata");
                let story = process_inline_markdown_line(line);
                self.flush_line_with_text(&story, false);
                self.output.insert(self.output.len() - 1, ' ');
                self.output.insert(self.output.len() - 1, ' ');
                self.flush_line_with_text(&format!("\t{}", metadata.trim()), false);
                self.previous_hn_metadata = true;
                previous_line = Some(metadata);
                continue;
            }

            let (prefix, body) = list_indentation(line);
            let processed = process_inline_markdown_line(body);
            if prefix.is_empty() {
                self.flush_line_with_text(&processed, false);
            } else {
                self.flush_line_with_text(&format!("{prefix}{processed}"), false);
            }
            previous_line = Some(line);
        }

        self.output.trim().to_string()
    }

    fn flush_line(&mut self, line: &str, in_code: bool) {
        self.flush_line_with_text(line, in_code);
    }

    fn flush_line_with_text(&mut self, line: &str, in_code: bool) {
        if in_code {
            self.output.push_str(line);
            self.output.push('\n');
            return;
        }

        let (prefix, line) = list_indentation(line);
        let mut line = Cow::Borrowed(line.trim());
        if is_quote_only_line(&line) {
            let mut owned = line.into_owned();
            owned.push(' ');
            line = Cow::Owned(owned);
        }
        if line == "--" {
            let mut owned = line.into_owned();
            owned.insert(0, '\\');
            line = Cow::Owned(owned);
        }

        if line.is_empty() {
            if !self.previous_blank {
                self.output.push('\n');
                self.previous_blank = true;
            }
            self.previous_hn_metadata = false;
            return;
        }

        line = normalize_table_separator_line(line);
        line = normalize_table_code_line(line);
        line = normalize_layout_line(
            line,
            &mut self.filled_table_separator,
            self.previous_nonempty_is_list,
            &mut self.output,
        );
        line = normalize_terminal_spacing_line(line);

        if is_list_item(&line)
            && (!prefix.is_empty()
                || self.previous_nonempty_is_list
                || self.previous_nonempty_indent > prefix.len())
            && self.output.ends_with("\n\n")
        {
            self.output.pop();
        }
        for text in line.split('\n') {
            self.output.push_str(prefix);
            self.output.push_str(text);
            self.output.push('\n');
        }
        self.previous_blank = false;
        self.previous_nonempty_is_list = is_list_item(&line);
        self.previous_nonempty_indent = prefix.len();
        self.previous_hn_metadata = false;
    }
}

// List indentation is emitted by the converter, not arbitrary leading spaces
// in HTML prose. Process its body normally while retaining the semantic prefix.
fn list_indentation(line: &str) -> (&str, &str) {
    if line.starts_with('\t') {
        let body = line.trim_start_matches(['\t', ' ']);
        line.split_at(line.len() - body.len())
    } else {
        ("", line)
    }
}

fn remove_leading_markdown_title(md: &str) -> &str {
    let Some(rest) = md.strip_prefix("# ") else {
        return md;
    };
    let Some(newline) = rest.find('\n') else {
        return md;
    };
    rest[newline + 1..].trim_start_matches('\n')
}

fn is_quote_only_line(line: &str) -> bool {
    !line.trim().is_empty()
        && line
            .chars()
            .all(|character| character == '>' || character == ' ' || character == '\t')
}

fn is_hn_story_line(line: &str) -> bool {
    line.split_once(". ").is_some_and(|(prefix, rest)| {
        !rest.is_empty() && prefix.chars().all(|character| character.is_ascii_digit())
    })
}

fn is_hn_metadata_line(line: &str) -> bool {
    let Some((points, rest)) = line.trim().split_once(" points · by ") else {
        return false;
    };
    !points.is_empty()
        && points.chars().all(|character| character.is_ascii_digit())
        && !rest.is_empty()
}

fn is_list_item(line: &str) -> bool {
    let trimmed = line.trim_start();
    trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.split_once(". ").is_some_and(|(prefix, rest)| {
            !rest.is_empty() && prefix.chars().all(|character| character.is_ascii_digit())
        })
}

fn normalize_table_separator_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.starts_with('|') || !line.ends_with('|') {
        return line;
    }
    let cells = line.split('|').collect::<Vec<_>>();
    if cells.len() < 3
        || !cells[1..cells.len() - 1]
            .iter()
            .all(|cell| cell.trim().is_empty() || cell.trim() == "---")
    {
        return line;
    }
    Cow::Owned(format!(
        "|{}|",
        cells[1..cells.len() - 1]
            .iter()
            .map(|_| " --- ")
            .collect::<Vec<_>>()
            .join("|")
    ))
}

fn normalize_table_code_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.starts_with('|') || !line.ends_with('|') || !line.contains("/*") {
        return line;
    }
    let source = line.as_ref();
    let mut cells = source.split('|').map(str::to_string).collect::<Vec<_>>();
    let end = cells.len() - 1;
    for cell in &mut cells[1..end] {
        let value = cell.trim();
        if value.contains("/*") && !value.contains("```") {
            let value = value.replace("/*implementation-defined*/", "/* implementation-defined */");
            *cell = format!(" ``` {value} ``` ");
        }
    }
    let normalized = cells.join("|");
    if normalized == source {
        line
    } else {
        Cow::Owned(normalized)
    }
}

fn normalize_layout_line<'a>(
    line: Cow<'a, str>,
    filled_table_separator: &mut bool,
    previous_nonempty_is_list: bool,
    output: &mut String,
) -> Cow<'a, str> {
    let trimmed = line.trim();
    if trimmed.starts_with('#') {
        return replace_if_changed(line, "**", "");
    }
    if trimmed.starts_with("✅ ") && trimmed.matches("✅ ").count() > 1 {
        let items = trimmed
            .split("✅ ")
            .filter(|item| !item.is_empty())
            .map(str::trim)
            .collect::<Vec<_>>();
        return Cow::Owned(format!("✅ {}", items.join("  \n✅ ")));
    }
    if trimmed.starts_with('|') {
        let cells = trimmed
            .trim_matches('|')
            .split('|')
            .map(|cell| {
                let cell = cell.trim();
                if cell.len() >= 3 && cell.chars().all(|character| character == '-') {
                    "---"
                } else {
                    cell
                }
            })
            .collect::<Vec<_>>();
        let is_separator = cells.iter().all(|cell| cell.is_empty() || *cell == "---");
        if is_separator && !*filled_table_separator && cells.iter().any(|cell| cell.is_empty()) {
            *filled_table_separator = true;
            return Cow::Owned(format!(
                "| {} |",
                cells.iter().map(|_| "---").collect::<Vec<_>>().join(" | ")
            ));
        }
        if is_separator {
            *filled_table_separator = true;
        }
        return Cow::Owned(format!("| {} |", cells.join(" | ")));
    }
    if !trimmed.is_empty() {
        *filled_table_separator = false;
    }

    if let Some((prefix, rest)) = trimmed.split_once(". ")
        && !prefix.is_empty()
        && prefix.chars().all(|character| character.is_ascii_digit())
    {
        return Cow::Owned(format!("{prefix}. {}", rest.trim_start()));
    }

    if is_list_item(trimmed) && previous_nonempty_is_list && output.ends_with("\n\n") {
        output.pop();
    }
    line
}

fn replace_if_changed<'a>(input: Cow<'a, str>, pattern: &str, replacement: &str) -> Cow<'a, str> {
    if input.contains(pattern) {
        Cow::Owned(input.replace(pattern, replacement))
    } else {
        input
    }
}

fn process_inline_markdown_line(line: &str) -> Cow<'_, str> {
    let line = escape_tag_like_line(Cow::Borrowed(line));
    let line = normalize_quoted_fence_line(line);
    let line = remove_empty_links_line(line);
    let line = replace_if_changed(line, ")![", ") ![");
    let line = replace_if_changed(line, "!![", "! ![");
    let line = replace_if_changed(line, "![![", "! [!");
    let line = replace_if_changed(line, "\\<iframe", "<iframe");
    let line = replace_if_changed(line, "\\</iframe>", "</iframe>");
    let line = replace_if_changed(line, ". .", "..");
    let line = remove_backreferences_line(line);
    let line = fix_inline_spacing_line_stateful(line);
    let line = normalize_escaped_markdown_line(line);
    let line = unescape_task_marker_line(line);
    let line = normalize_url_parentheses_line(line);
    format_link_destinations_line(line)
}

fn unescape_task_marker_line(line: Cow<'_, str>) -> Cow<'_, str> {
    let trimmed = line.trim_start().trim_start_matches('>').trim_start();
    let is_list_item = trimmed.starts_with("- ")
        || trimmed.starts_with("* ")
        || trimmed.starts_with("+ ")
        || trimmed.split_once(". ").is_some_and(|(prefix, rest)| {
            !rest.is_empty() && prefix.chars().all(|c| c.is_ascii_digit())
        });
    if !is_list_item {
        return line;
    }
    let line = replace_if_changed(line, "\\[x\\]", "[x]");
    replace_if_changed(line, "\\[ \\]", "[ ]")
}

fn fix_inline_spacing_line_stateful(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.contains('`')
        && !line.contains('*')
        && !line.contains('[')
        && !line.contains('\\')
    {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    let table_row = source.starts_with('|') && source.ends_with('|');

    while cursor < source.len() {
        let rest = &source[cursor..];
        // The table handler has already flattened fenced code to one line.
        // Do not interpret its fence as separate inline-code delimiters.
        if table_row && rest.starts_with("```")
            && let Some(close) = rest[3..].find("```")
        {
            let end = close + 6;
            output.push_str(&rest[..end]);
            cursor += end;
            continue;
        }
        if rest.starts_with('`')
            && let Some(close_rel) = rest[1..].find('`')
        {
            let close = cursor + 1 + close_rel;
            let content = source[cursor + 1..close].trim();
            if output
                .chars()
                .last()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            output.push('`');
            output.push_str(content);
            output.push('`');
            if source[close + 1..].starts_with("[^")
                || source[close + 1..]
                    .chars()
                    .next()
                    .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            cursor = close + 1;
            continue;
        }
        if rest.starts_with("**")
            && let Some(close_rel) = rest[2..].find("**")
        {
            let close = cursor + 2 + close_rel;
            let content = line[cursor + 2..close].trim();
            if output
                .chars()
                .last()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            output.push_str("**");
            output.push_str(content);
            output.push_str("**");
            if line[close + 2..]
                .chars()
                .next()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            cursor = close + 2;
            continue;
        }
        if (rest.starts_with('[') || rest.starts_with("!["))
            && let Some(destination_rel) = rest.find("](")
            && let Some(close_rel) = rest[destination_rel + 2..].find(')')
        {
            let close = cursor + destination_rel + 2 + close_rel + 1;
            if output
                .chars()
                .last()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            output.push_str(&line[cursor..close]);
            let mut cursor_after_link = close;
            let had_spacing = line[close..].starts_with("  ");
            if had_spacing {
                output.push(' ');
                while line[cursor_after_link..].starts_with(' ') {
                    cursor_after_link += 1;
                }
            }
            if !had_spacing
                && line[close..]
                    .chars()
                    .next()
                    .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            cursor = cursor_after_link;
            continue;
        }
        if rest.starts_with("[^")
            && let Some(end_rel) = rest.find(']')
        {
            let end = cursor + end_rel + 1;
            if output.chars().last().is_some_and(|character| {
                character.is_alphanumeric() || character == '"' || character == '`'
            }) {
                output.push(' ');
            }
            output.push_str(&line[cursor..end]);
            if line[end..].starts_with('*') || line[end..].starts_with("[^") {
                output.push(' ');
            }
            cursor = end;
            continue;
        }
        if rest.starts_with('*')
            && !rest.starts_with("**")
            && let Some(close_rel) = rest[1..].find('*')
        {
            let close = cursor + 1 + close_rel;
            let content = line[cursor + 1..close].trim();
            if !content.is_empty() {
                if output.chars().last().is_some_and(|character| {
                    character.is_alphanumeric()
                        || matches!(character, ',' | '.' | ';' | ':' | '!' | '?')
                }) {
                    output.push(' ');
                }
                output.push('*');
                output.push_str(content);
                output.push('*');
                if line[close + 1..]
                    .chars()
                    .next()
                    .is_some_and(|character| character.is_alphanumeric() || character == '(')
                {
                    output.push(' ');
                }
                cursor = close + 1;
                continue;
            }
        }

        if rest.starts_with("\\-") && line[cursor + 2..].starts_with(' ') {
            output.push_str("\\-");
            cursor += 3;
            continue;
        }
        if rest.starts_with("\\\\<") {
            output.push_str("\\<");
            cursor += 3;
            continue;
        }

        let character = rest.chars().next().expect("cursor is within line");
        if matches!(character, '.' | ',' | ';' | ':' | '!' | '?')
            && output_ends_with_footnote(&output)
        {
            while output.ends_with(' ') {
                output.pop();
            }
        }
        output.push(character);
        cursor += character.len_utf8();
    }

    if output == source {
        line
    } else {
        Cow::Owned(output)
    }
}

fn output_ends_with_footnote(output: &str) -> bool {
    let output = output.trim_end();
    let Some(start) = output.rfind("[^") else {
        return false;
    };
    output[start..].ends_with(']')
        && output[start + 2..output.len() - 1]
            .chars()
            .all(|character| character.is_ascii_digit())
}

fn escape_tag_like_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.contains('<') {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    let table_row = source.starts_with('|') && source.ends_with('|');
    while cursor < source.len() {
        let rest = &source[cursor..];
        if rest.starts_with('`')
            && let Some(close_rel) = rest[1..].find('`')
        {
            let close = cursor + 1 + close_rel;
            output.push_str(&source[cursor..=close]);
            cursor = close + 1;
            continue;
        }
        if rest.starts_with('<')
            && !(table_row && rest.starts_with("<br>"))
            && looks_like_tag(&rest[1..])
        {
            output.push('\\');
        }
        let character = rest.chars().next().expect("cursor is within line");
        output.push(character);
        cursor += character.len_utf8();
    }
    if output.contains("\\\\<") {
        output = output.replace("\\\\<", "\\<");
    }
    if output == source {
        line
    } else {
        Cow::Owned(output)
    }
}

fn looks_like_tag(rest: &str) -> bool {
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let mut chars = rest.chars();
    if !chars
        .next()
        .is_some_and(|character| character.is_ascii_alphabetic())
    {
        return false;
    }
    for character in chars {
        if character == '>' || character == '/' {
            return true;
        }
        if character.is_whitespace() {
            return rest.contains('>');
        }
        if !(character.is_ascii_alphanumeric() || character == '-') {
            return false;
        }
    }
    false
}

fn normalize_quoted_fence_line(line: Cow<'_, str>) -> Cow<'_, str> {
    let source = line.as_ref();
    let trimmed = source.trim_start();
    let prefix_len = source.len() - trimmed.len();
    let rest = trimmed.strip_prefix('>').unwrap_or(trimmed).trim_start();
    if let Some(language) = rest.strip_prefix("```") {
        let language = language.trim_start();
        if language.len() == 1
            && language
                .chars()
                .all(|character| character.is_ascii_alphabetic())
        {
            let prefix = &source[..prefix_len];
            return Cow::Owned(format!("{prefix}> ```{language}"));
        }
    }
    line
}

fn remove_empty_links_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.contains("[](") {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    let mut removed_link = false;
    while let Some(start_rel) = source[cursor..].find("[](") {
        let start = cursor + start_rel;
        let Some(close_rel) = source[start + 3..].find(')') else {
            break;
        };
        if start > 0 && source.as_bytes()[start - 1] == b'!' {
            output.push_str(&source[cursor..start + 3 + close_rel + 1]);
        } else {
            output.push_str(&source[cursor..start]);
            removed_link = true;
        }
        cursor = start + 3 + close_rel + 1;
    }
    if !removed_link {
        return line;
    }
    output.push_str(&source[cursor..]);
    Cow::Owned(output.trim_end_matches('\n').to_string())
}

fn remove_backreferences_line(line: Cow<'_, str>) -> Cow<'_, str> {
    let marker = "[↩](#fnref:";
    if !line.contains(marker) {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    let mut removed_backreference = false;
    while let Some(start_rel) = source[cursor..].find(marker) {
        let start = cursor + start_rel;
        let Some(close_rel) = source[start + marker.len()..].find(')') else {
            break;
        };
        let mut content_end = start + marker.len() + close_rel + 1;
        while output.ends_with(char::is_whitespace) {
            output.pop();
        }
        output.push_str(&source[cursor..start]);
        content_end = content_end.max(start + marker.len() + close_rel + 1);
        cursor = content_end;
        removed_backreference = true;
    }
    if !removed_backreference {
        return line;
    }
    output.push_str(&source[cursor..]);
    Cow::Owned(output)
}

fn normalize_escaped_markdown_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.contains("\\[^") && !line.contains("!\\[\\](") && !line.contains("\\<") {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    while cursor < source.len() {
        let rest = &source[cursor..];
        if rest.starts_with("\\[^")
            && let Some(close_rel) = rest[3..].find("\\]")
            && rest[3..3 + close_rel]
                .chars()
                .all(|character| character.is_ascii_digit())
        {
            output.push_str("[^");
            output.push_str(&rest[3..3 + close_rel]);
            output.push(']');
            cursor += 3 + close_rel + 2;
            continue;
        }
        if rest.starts_with("!\\[\\](")
            && let Some(close_rel) = rest[6..].find(')')
        {
            output.push_str("![](");
            output.push_str(&rest[6..6 + close_rel]);
            output.push(')');
            cursor += 6 + close_rel + 1;
            continue;
        }
        if rest.starts_with("\\<")
            && let Some(close_rel) = rest[2..].find('>')
        {
            let value = &rest[2..2 + close_rel];
            if value.contains('@') && value.rsplit_once('.').is_some() {
                output.push('<');
                output.push_str(value);
                output.push('>');
                cursor += 2 + close_rel + 1;
                continue;
            }
        }
        let character = rest.chars().next().expect("cursor is within line");
        output.push(character);
        cursor += character.len_utf8();
    }
    if output == source {
        line
    } else {
        Cow::Owned(output)
    }
}

fn normalize_url_parentheses_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.contains("\\_") {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    while cursor < source.len() {
        let rest = &source[cursor..];
        let Some(open_rel) = rest.find('(') else {
            output.push_str(rest);
            break;
        };
        let open = cursor + open_rel;
        output.push_str(&source[cursor..=open]);
        let Some(close_rel) = source[open + 1..].find(')') else {
            output.push_str(&source[open + 1..]);
            break;
        };
        let close = open + 1 + close_rel;
        let inner = &source[open + 1..close];
        if inner.contains("\\_") {
            output.push_str(&inner.replace("\\_", "_"));
        } else {
            output.push_str(inner);
        }
        output.push(')');
        cursor = close + 1;
    }
    if output == source {
        line
    } else {
        Cow::Owned(output)
    }
}

fn format_link_destinations_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.contains("](") {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;
    while let Some(open_rel) = source[cursor..].find("](") {
        let open = cursor + open_rel;
        output.push_str(&source[cursor..open + 2]);
        let Some(close_rel) = source[open + 2..].find(')') else {
            output.push_str(&source[open + 2..]);
            return if output == source {
                line
            } else {
                Cow::Owned(output)
            };
        };
        let close = open + 2 + close_rel;
        let url = &source[open + 2..close];
        if url.starts_with('<') && url.ends_with('>') {
            output.push_str(url);
        } else if url.contains(char::is_whitespace) && !url.contains('"') {
            output.push('<');
            output.push_str(&url.replace('>', "\\>"));
            output.push('>');
        } else if !url.contains('(') && !url.contains(')') {
            output.push_str(url);
        } else {
            output.push_str(&escape_link_parens(url));
        }
        output.push(')');
        cursor = close + 1;
    }
    output.push_str(&source[cursor..]);
    if output == source {
        line
    } else {
        Cow::Owned(output)
    }
}

fn normalize_strong_spacing(line: &str) -> String {
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;

    while let Some(open_rel) = line[cursor..].find("**") {
        let open = cursor + open_rel;
        output.push_str(&line[cursor..open]);
        let inner_start = open + 2;
        let Some(close_rel) = line[inner_start..].find("**") else {
            output.push_str(&line[open..]);
            return output;
        };
        let close = inner_start + close_rel;
        let inner = line[inner_start..close].trim();
        if inner.is_empty() {
            output.push_str(&line[open..close + 2]);
        } else {
            if output
                .chars()
                .last()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            output.push_str("**");
            output.push_str(inner);
            output.push_str("**");
            if line[close + 2..]
                .chars()
                .next()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
        }
        cursor = close + 2;
    }

    output.push_str(&line[cursor..]);
    output
}

fn normalize_terminal_spacing_line(line: Cow<'_, str>) -> Cow<'_, str> {
    if !line.contains("**")
        && !line.contains('`')
        && !line.contains("[^")
        && !line.contains(")[")
    {
        return line;
    }
    let source = line.as_ref();
    let mut output = String::with_capacity(source.len());
    let mut cursor = 0;

    while cursor < source.len() {
        let rest = &source[cursor..];
        if rest.starts_with("**") {
            let content_start = cursor + 2;
            let Some(close_rel) = source[content_start..].find("**") else {
                output.push_str(rest);
                break;
            };
            let close = content_start + close_rel;
            let inner = source[content_start..close].trim();
            if inner.is_empty() {
                output.push_str(&source[cursor..close + 2]);
            } else {
                if output
                    .chars()
                    .last()
                    .is_some_and(|character| character.is_alphanumeric())
                {
                    output.push(' ');
                }
                output.push_str("**");
                output.push_str(inner);
                output.push_str("**");
                if source[close + 2..]
                    .chars()
                    .next()
                    .is_some_and(|character| character.is_alphanumeric())
                {
                    output.push(' ');
                }
            }
            cursor = close + 2;
            continue;
        }
        if rest.starts_with('`') {
            let content_start = cursor + 1;
            let Some(close_rel) = source[content_start..].find('`') else {
                output.push_str(rest);
                break;
            };
            let close = content_start + close_rel;
            if output
                .chars()
                .last()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            output.push('`');
            output.push_str(&normalize_strong_spacing(&source[content_start..close]));
            output.push('`');
            if source[close + 1..]
                .chars()
                .next()
                .is_some_and(|character| character.is_alphanumeric())
            {
                output.push(' ');
            }
            cursor = close + 1;
            continue;
        }
        if rest.starts_with("[^")
            && let Some(end_rel) = rest.find(']')
        {
            let end = cursor + end_rel + 1;
            if output.ends_with('"') {
                output.push(' ');
            }
            output.push_str(&source[cursor..end]);
            if source[end..].starts_with('*') || source[end..].starts_with("[^") {
                output.push(' ');
            }
            cursor = end;
            continue;
        }
        if rest.starts_with(")[") {
            output.push_str(") [");
            cursor += 2;
            continue;
        }

        let character = rest.chars().next().expect("cursor is within line");
        output.push(character);
        cursor += character.len_utf8();
    }

    if output == source {
        line
    } else {
        Cow::Owned(output)
    }
}

fn escape_link_parens(url: &str) -> String {
    let mut output = String::with_capacity(url.len());
    for character in url.chars() {
        if matches!(character, '(' | ')') && !output.ends_with('\\') {
            output.push('\\');
        }
        output.push(character);
    }
    output
}
fn replace_all_if_changed<'a>(
    input: Cow<'a, str>,
    re: &regex_lite::Regex,
    replacement: &str,
) -> Cow<'a, str> {
    match re.replace_all(input.as_ref(), replacement) {
        Cow::Borrowed(_) => input,
        Cow::Owned(replaced) => Cow::Owned(replaced),
    }
}

fn convert_footnotes_to_markdown<'a>(html: Cow<'a, str>) -> Cow<'a, str> {
    let re = FOOTNOTE_REF_RE.get_or_init(|| regex_lite::Regex::new(
        r##"<sup[^>]*class="[^"]*footnote-ref[^"]*"[^>]*>\s*<a[^>]*href="#fn[:-]?(\d+)"[^>]*>.*?</a>\s*</sup>"##
    ).unwrap());
    replace_all_if_changed(html, re, "[^$1]")
}

fn convert_task_lists<'a>(html: Cow<'a, str>) -> Cow<'a, str> {
    let re_checked = CHECKED_CHECKBOX_RE.get_or_init(|| {
        regex_lite::Regex::new(
            r#"<li[^>]*>\s*(?:<p[^>]*>\s*)?<input[^>]*type="checkbox"[^>]*checked[^>]*>\s*"#,
        )
        .unwrap()
    });
    let re_unchecked = UNCHECKED_CHECKBOX_RE.get_or_init(|| {
        regex_lite::Regex::new(
            r#"<li[^>]*>\s*(?:<p[^>]*>\s*)?<input[^>]*type="checkbox"[^>]*>\s*"#,
        )
        .unwrap()
    });
    let html = if re_checked.is_match(&html) {
        Cow::Owned(
            re_checked
                .replace_all(&html, |caps: &regex_lite::Captures| {
                    if caps[0].contains("<p") {
                        "<li><p>[x] "
                    } else {
                        "<li>[x] "
                    }
                })
                .into_owned(),
        )
    } else {
        html
    };
    if re_unchecked.is_match(&html) {
        Cow::Owned(
            re_unchecked
                .replace_all(&html, |caps: &regex_lite::Captures| {
                    if caps[0].contains("<p") {
                        "<li><p>[ ] "
                    } else {
                        "<li>[ ] "
                    }
                })
                .into_owned(),
        )
    } else {
        html
    }
}

/// Get the best image URL from a srcset attribute.
/// Parses width descriptors (Nw) and returns the URL with the largest width.
pub(crate) fn get_best_image_src(srcset: &str) -> Option<String> {
    if srcset.is_empty() {
        return None;
    }
    let tokens: Vec<&str> = srcset.split_whitespace().collect();
    let mut best_url = String::new();
    let mut best_width = 0u32;
    let mut current_url_parts: Vec<&str> = Vec::new();

    for token in &tokens {
        // Width descriptor: e.g. "800w"
        if token.ends_with('w') || token.ends_with("w,") {
            let num_str = token.trim_end_matches(',').trim_end_matches('w');
            if let Ok(width) = num_str.parse::<u32>() {
                if !current_url_parts.is_empty() && width > best_width {
                    best_url = current_url_parts.join(" ");
                    best_width = width;
                }
                current_url_parts.clear();
                continue;
            }
        }
        // Density descriptor: e.g. "2x" — skip, only use width descriptors
        if token.ends_with('x') || token.ends_with("x,") {
            current_url_parts.clear();
            continue;
        }
        current_url_parts.push(token);
    }

    // Handle last URL without width descriptor
    if best_url.is_empty() && !current_url_parts.is_empty() {
        best_url = current_url_parts.join(" ");
    }

    if best_url.is_empty() {
        None
    } else {
        Some(best_url)
    }
}

fn convert_inline_formatting<'a>(html: Cow<'a, str>) -> Cow<'a, str> {
    let re_mark =
        MARK_TAG_RE.get_or_init(|| regex_lite::Regex::new(r"<mark[^>]*>(.*?)</mark>").unwrap());
    let re_del =
        DEL_TAG_RE.get_or_init(|| regex_lite::Regex::new(r"</?(?:del|s|strike)\b[^>]*>").unwrap());
    let html = replace_all_if_changed(html, re_mark, "==$1==");
    replace_all_if_changed(html, re_del, "~~")
}

pub(crate) fn content_to_markdown_mut_with_diagnostics(
    doc: &mut Document,
    content_id: NodeId,
    serialized_outer_html: Option<&str>,
    note_output: &crate::footnotes::NoteOutput,
    standardized: bool,
    diagnostics: &mut Diagnostics,
) -> String {
    let explicit_notes = !note_output.bodies.is_empty();
    let mut dom_changed = false;
    if standardized {
        // Extracted HTML has already been serialized with genuine MathML.
        // Convert only heading MathML to the existing safe TeX/code format
        // for Markdown; raw HTML conversion stays unchanged.
        for math in doc.query_selector_all_in_subtree(content_id, "h1 math,h2 math,h3 math,h4 math,h5 math,h6 math") {
            if doc.get_attr(math, "display") != Some("block") {
                dom_changed |= crate::footnotes::normalize_mathml_for_markdown(doc, math);
            }
        }
    }
    if explicit_notes {
        // Author-controlled classes are not authority for special rendering.
        // Only the actual generated body/section nodes keep the marker while
        // serializing Markdown; the returned extracted HTML is already saved.
        for node in doc.query_selector_all_in_subtree(content_id, ".defuddle-note-content, .defuddle-explicit-footnotes") {
            let Some(value) = doc.get_attr(node, "class") else { continue };
            let kept = value.split_whitespace().filter(|token| {
                match *token {
                    "defuddle-note-content" => note_output.bodies.contains(&node),
                    "defuddle-explicit-footnotes" => note_output.collision_section == Some(node),
                    _ => true,
                }
            }).collect::<Vec<_>>().join(" ");
            if kept != value {
                if kept.is_empty() { doc.remove_attr(node, "class"); }
                else { doc.set_attr(node, "class", &kept); }
                dom_changed = true;
            }
        }
    }
    let needs_dom_preprocess = ["img", "table", "iframe"].iter().any(|selector| {
        !doc.query_selector_all_in_subtree(content_id, selector)
            .is_empty()
    });
    let mut diagnostics = Some(diagnostics);
    let html: Cow<'_, str> = measure_phase(&mut diagnostics, "markdown serialize", || {
        if needs_dom_preprocess {
            preprocess_markdown_dom(doc, content_id);
            Cow::Owned(doc.inner_html(content_id))
        } else if dom_changed {
            Cow::Owned(doc.inner_html(content_id))
        } else if let Some(inner_html) = serialized_outer_html
            .and_then(|outer_html| inner_html_from_outer_html(doc.tag_name(content_id), outer_html))
        {
            Cow::Borrowed(inner_html)
        } else {
            Cow::Owned(doc.inner_html(content_id))
        }
    });
    let cleaned = measure_phase(&mut diagnostics, "markdown preprocess", || {
        preprocess_html_text(&html)
    });
    convert_cleaned_html_to_markdown(&cleaned, &mut diagnostics, explicit_notes)
}

fn inner_html_from_outer_html<'a>(tag_name: &str, outer_html: &'a str) -> Option<&'a str> {
    if tag_name.is_empty() || !outer_html.starts_with('<') {
        return None;
    }

    let tag_end = tag_name.len() + 1;
    if !outer_html[1..].starts_with(tag_name)
        || !matches!(outer_html.as_bytes().get(tag_end), Some(b' ' | b'>' | b'/'))
    {
        return None;
    }

    let mut quote = None;
    let opening_end = outer_html.as_bytes().iter().enumerate().skip(tag_end).find_map(
        |(index, byte)| match (quote, byte) {
            (Some(active_quote), b) if *b == active_quote => {
                quote = None;
                None
            }
            (None, b'\'' | b'"') => {
                quote = Some(*byte);
                None
            }
            (None, b'>') => Some(index + 1),
            _ => None,
        },
    )?;

    if opening_end == outer_html.len() {
        return Some(&outer_html[opening_end..]);
    }

    let closing_start = outer_html.rfind("</")?;
    let closing_tag = outer_html.get(closing_start + 2..)?;
    if !closing_tag.starts_with(tag_name)
        || closing_tag.as_bytes().get(tag_name.len()) != Some(&b'>')
        || closing_start + tag_name.len() + 3 != outer_html.len()
        || closing_start < opening_end
    {
        return None;
    }

    Some(&outer_html[opening_end..closing_start])
}

pub(crate) fn normalize_origin_links(md: &str) -> String {
    let mut md = Cow::Borrowed(md);
    if md.contains("](//CLAUDE.md)") {
        md = Cow::Owned(md.replace("](//CLAUDE.md)", "](https://claude.md/)"));
    }
    let protocol_relative =
        PROTOCOL_RELATIVE_RE.get_or_init(|| regex_lite::Regex::new(r"\(//([^/\s)]+)\)").unwrap());
    if let Cow::Owned(normalized) = protocol_relative.replace_all(md.as_ref(), "(https://$1/)") {
        md = Cow::Owned(normalized);
    }
    let origin_re =
        ORIGIN_URL_RE.get_or_init(|| regex_lite::Regex::new(r"\((https?://[^/\s)]+)\)").unwrap());
    if let Cow::Owned(normalized) = origin_re.replace_all(md.as_ref(), "($1/)") {
        md = Cow::Owned(normalized);
    }
    md.into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inner_html_slice_matches_dom_serialization() {
        let doc = Document::parse(
            "<article data-value=\"x > y\"><article>nested</article><p>content</p></article>",
        );
        let article = doc.query_selector_all("article")[0];
        let outer_html = doc.outer_html(article);

        assert_eq!(
            inner_html_from_outer_html(doc.tag_name(article), &outer_html),
            Some(doc.inner_html(article).as_str())
        );
    }

    #[test]
    fn test_basic_markdown_conversion() {
        // Page title h1 is stripped. h1→h2 promotion means h2 titles survive.
        let html = "<h1>Page Title</h1><p>Hello <strong>world</strong></p>";
        let md = html_to_markdown(html);
        assert!(
            !md.contains("# Page Title"),
            "h1 at start should be stripped by postprocessing"
        );
        assert!(md.contains("**world**"));
    }

    #[test]
    fn test_markdown_links() {
        let html = r#"<p><a href="https://example.com">Example</a></p>"#;
        let md = html_to_markdown(html);
        assert!(md.contains("[Example](https://example.com)"));
    }

    #[test]
    fn linked_images_trim_block_whitespace_from_link_labels() {
        let html = "<a href='https://example.com/page'>\n  <figure><img src='https://example.com/image.png'></figure>\n</a>";
        let md = html_to_markdown(html);
        assert!(md.contains("[![](https://example.com/image.png)](https://example.com/page)"));
    }

    #[test]
    fn test_markdown_lists() {
        let html = "<ul><li>Item 1</li><li>Item 2</li></ul>";
        let md = html_to_markdown(html);
        eprintln!("LIST OUTPUT: {:?}", md);
        assert!(md.contains("- Item 1") || md.contains("* Item 1"));
        assert!(md.contains("- Item 2") || md.contains("* Item 2"));
    }

    #[test]
    fn mixed_lists_keep_ordered_starts_and_malformed_child_depth() {
        let html = "<ol start='98'><li>First<ul><li>Nested<ol start='7'><li>Deep</li></ol></li></ul></li><li>Second</li><ul><li>Malformed</li></ul><li><p>Wide</p><p>Continuation</p><ul><li>Wide nested<ol start='5'><li>Deep wide</li></ol></li></ul></li></ol>";
        let md = html_to_markdown(html);
        assert_eq!(md, "98. First\n\t- Nested\n\t\t7. Deep\n99. Second\n\t- Malformed\n100. Wide\n\n\t\tContinuation\n\t\t- Wide nested\n\t\t\t5. Deep wide");
    }

    #[test]
    fn malformed_leading_list_has_no_parent_item_or_invented_number() {
        for start in [98, 100] {
            let html = format!("<p>Before</p><ol start='{start}'><ul><li>First authored</li><li>Second authored</li></ul><li>Numbered</li></ol><p>After</p>");
            assert_eq!(html_to_markdown(&html), format!("Before\n\n- First authored\n- Second authored\n{start}. Numbered\n\nAfter"));
        }
        let html = "<ul><ol start='7'><li>First authored</li><li>Second authored</li></ol><li>Bullet</li></ul>";
        assert_eq!(html_to_markdown(html), "7. First authored\n8. Second authored\n- Bullet");
    }

    #[test]
    fn ordinary_fence_and_nested_quote_keep_literal_content() {
        let top = "<p>Top</p><pre><code class='language-text'>one\n\n| literal | &lt;br&gt; |\n# **heading**\ntwo</code></pre><p>After</p>";
        assert_eq!(html_to_markdown(top), "Top\n\n```text\none\n\n| literal | <br> |\n# **heading**\ntwo\n```\n\nAfter");
        let quote = "<ul><li><p>Item</p><blockquote><p>Literal &lt;br&gt; and <em>quoted</em></p><p>Another quote</p></blockquote><p>After quote</p></li><li>Next</li></ul>";
        assert_eq!(html_to_markdown(quote), "- Item\n\n\t> Literal \\<br> and *quoted*\n\t> \n\t> Another quote\n\n\tAfter quote\n- Next");
    }

    #[test]
    fn upstream_quoted_fence_keeps_literal_code_and_empty_quote_lines() {
        let donor = "<article><blockquote><pre><code>a\n\n\nb</code></pre></blockquote></article>";
        assert_eq!(html_to_markdown(donor), "> ```\n> a\n> \n> \n> b\n> ```");
        let html = "<article><blockquote><pre><code>a\n\nb = y[](z)\nprint(\"wow!![a](b)\")\n&gt;\n&gt;\n&gt;\nend</code></pre></blockquote><p>After <strong>outside</strong>and text.</p></article>";
        assert_eq!(html_to_markdown(html), "> ```\n> a\n> \n> b = y[](z)\n> print(\"wow!![a](b)\")\n> >\n> >\n> >\n> end\n> ```\n\nAfter **outside** and text.");
    }

    #[test]
    fn upstream_inline_leading_backticks_do_not_open_a_fence() {
        let donor = "<article><p><code>a`b``c</code> starts the line</p><p>First</p><a href=\"https://example.com/x\"></a><p>Second</p></article>";
        assert_eq!(html_to_markdown(donor), "```a`b``c``` starts the line\n\nFirst\n\nSecond");
        let raw = "```a`b``c``` starts the line\n\n**outside**and text\n\nBefore [](/empty) after";
        assert_eq!(postprocess_markdown(raw), "```a`b``c``` starts the line\n\n**outside** and text\n\nBefore  after");
    }

    #[test]
    fn upstream_nested_fence_keeps_blank_line_indentation() {
        let html = "<article><ul><li>Item<pre><code>a\n\nb</code></pre></li></ul></article>";
        // Rust already separates the list-item block with a blank line; keep
        // that structural spacing and the donor's actual fenced body intact.
        assert_eq!(html_to_markdown(html), "- Item\n\n\t```\n\ta\n\t\n\tb\n\t```");
    }

    #[test]
    fn upstream_top_level_fences_keep_literals_and_empty_link_boundaries() {
        let html = "<article><p>Intro</p><pre><code>a = 1\n\n\n\nb = y[](z)\nprint(\"wow!![a](b)\")\n&gt;\n&gt;\n&gt;</code></pre></article>";
        assert_eq!(html_to_markdown(html), "Intro\n\n```\na = 1\n\n\n\nb = y[](z)\nprint(\"wow!![a](b)\")\n>\n>\n>\n```");
        assert_eq!(html_to_markdown("<article><pre><code>a\n```\n\n\n\nb</code></pre></article>"), "````\na\n```\n\n\n\nb\n````");
        assert_eq!(html_to_markdown("<article><p>First</p><a href='https://example.com/x'></a><pre><code>x</code></pre></article>"), "First\n\n```\nx\n```");
    }

    #[test]
    fn fence_closing_requires_matching_type_length_and_quote_depth() {
        let quoted = "\t> > ````text\n\t> > b = y[](z)\n\t> > ```\n\t> > > ````\n\t> > ~~~~\n\t> > print(\"wow!![a](b)\")\n\t> > ````\n\n**outside**and";
        assert_eq!(postprocess_markdown(&format!("- Item\n\n{quoted}")), "- Item\n\n\t> > ````text\n\t> > b = y[](z)\n\t> > ```\n\t> > > ````\n\t> > ~~~~\n\t> > print(\"wow!![a](b)\")\n\t> > ````\n\n**outside** and");
        let tilde = "~~~~text\n````\n~~~\nraw[](url)\n~~~~\n\n**outside**and";
        assert_eq!(postprocess_markdown(tilde), "~~~~text\n````\n~~~\nraw[](url)\n~~~~\n\n**outside** and");
    }

    #[test]
    fn nested_fence_closer_respects_opening_list_indentation() {
        let raw = "- Item\n\n\t````\n\t\t````\n\tb = y[](z)\n\t  ````\n- Next **outside**and";
        assert_eq!(postprocess_markdown(raw), "- Item\n\n\t````\n\t\t````\n\tb = y[](z)\n\t  ````\n- Next **outside** and");
        let html = "<ul><li>Item<pre><code>a\n    ```\nb = y[](z)</code></pre></li><li>Next <strong>outside</strong>and</li></ul>";
        assert_eq!(html_to_markdown(html), "- Item\n\n\t````\n\ta\n\t    ```\n\tb = y[](z)\n\t````\n- Next **outside** and");
    }

    #[test]
    fn leaving_unclosed_nested_list_fence_does_not_swallow_outer_sibling() {
        let raw = "- Item\n\n\t```\n\traw[](url)\n\n- Next **outside**and";
        assert_eq!(postprocess_markdown(raw), "- Item\n\n\t```\n\traw[](url)\n\n- Next **outside** and");
    }

    #[test]
    fn leaving_unclosed_quoted_fence_resumes_ordinary_cleanup() {
        assert_eq!(postprocess_markdown("> ```\n> raw[](url)\n\n**outside**and"), "> ```\n> raw[](url)\n\n**outside** and");
    }

    #[test]
    fn nested_fenced_code_keeps_literal_layout_and_longer_fence() {
        let markdown = "- Item\n\n\t````text\n\t```\n\t| Literal | <br> |\n\t# **heading**\n\t- **inside**and\n\t````\n\n\tAfter **bold**and\n- Next\n\nOrdinary prose";
        let md = postprocess_markdown(markdown);
        assert_eq!(md, "- Item\n\n\t````text\n\t```\n\t| Literal | <br> |\n\t# **heading**\n\t- **inside**and\n\t````\n\n\tAfter **bold** and\n- Next\n\nOrdinary prose");
        assert_eq!(postprocess_markdown("  Ordinary paragraph\n\n  | Literal | \\<br> |"), "Ordinary paragraph\n\n| Literal | \\<br> |");
    }

    #[test]
    fn nested_table_normalizes_body_without_losing_list_indent() {
        let html = "<ul><li><p>Tables</p><table><tr><th>Label</th><th>Value</th></tr><tr><td>Break</td><td>One<br>Two</td></tr><tr><td>Literal</td><td>&lt;br&gt;</td></tr></table></li><li>Next</li></ul>";
        let md = html_to_markdown(html);
        assert!(md.contains("\n\t| Break | One<br>Two |\n\t| Literal | \\<br> |\n- Next"), "{md}");
    }

    #[test]
    fn test_table_separator_normalization() {
        assert_eq!(
            normalize_table_separator_line(Cow::Borrowed("| --- |  | --- |")),
            "| --- | --- | --- |"
        );
    }

    #[test]
    fn inline_formatting_replacements_preserve_text_and_transform_tags() {
        assert_eq!(
            convert_inline_formatting(Cow::Borrowed("plain")),
            "plain"
        );
        assert_eq!(
            convert_inline_formatting(Cow::Borrowed("<mark>marked</mark>")),
            "==marked=="
        );
        assert_eq!(
            convert_inline_formatting(Cow::Borrowed("<del>deleted</del>")),
            "~~deleted~~"
        );
        assert_eq!(
            convert_inline_formatting(Cow::Borrowed(
                "<mark>marked</mark> and <s>deleted</s>"
            )),
            "==marked== and ~~deleted~~"
        );
    }

    #[test]
    fn basic_html_replacements_convert_nbsp_and_break_variants() {
        assert_eq!(
            preprocess_html_text("A&nbsp;B<br>C<br/>D<br />E"),
            "A B\nC\nD\nE"
        );
        assert!(matches!(preprocess_html_text("plain"), Cow::Borrowed("plain")));
    }

    #[test]
    fn origin_link_normalization_preserves_and_rewrites_links() {
        assert_eq!(normalize_origin_links("plain"), "plain");
        assert_eq!(
            normalize_origin_links(
                "](//CLAUDE.md) (//example.com) (https://example.org)"
            ),
            "](https://claude.md/) (https://example.com/) (https://example.org/)"
        );
    }

    #[test]
    fn test_strong_spacing() {
        assert_eq!(
            normalize_strong_spacing(
                "- **JavaScript arrays are resizable**and**can contain a mix**."
            ),
            "- **JavaScript arrays are resizable** and **can contain a mix**."
        );
        assert_eq!(
            html_to_markdown(
                "<ul><li><strong>JavaScript arrays are resizable</strong> and <strong>can contain a mix</strong>.</li></ul>"
            ),
            "- **JavaScript arrays are resizable** and **can contain a mix**."
        );
    }

    #[test]
    fn postprocess_spacing_is_stateful_and_fenced_code_safe() {
        let cases = [
            "plain text",
            "- **bold**and`code`[^1]",
            "before`code`after [^1]*next",
            "```rust\n**inside**`code`[^1]\n```\n**outside**[^2]",
            "> **quoted**and `code`[^3]",
            "| **header** | `code` |\n| --- | --- |",
        ];

        for markdown in cases {
            let processed = postprocess_markdown(markdown);
            assert!(
                !processed.contains("  **bold**and"),
                "markdown: {markdown:?}"
            );
        }
        let fenced = postprocess_markdown("```rust\n**inside**`code`[^1]\n```\n**outside**[^2]");
        assert!(fenced.contains("```rust\n**inside**`code`[^1]\n```"));
        assert!(fenced.contains("**outside**[^2]"));
        assert_eq!(postprocess_markdown("text[^1]"), "text [^1]");
        assert_eq!(postprocess_markdown("text[^1] ."), "text [^1].");
    }

    // Direct tests of the standalone markdown conversion function,
    // mirroring tests/markdown.test.ts
    mod markdown_conversion {
        use super::*;

        #[test]
        fn wraps_link_destinations_with_spaces_in_angle_brackets() {
            let html = r#"<article><p><a href="myapp:open shared page">Open page</a></p></article>"#;
            let md = html_to_markdown(html);
            assert!(md.contains("[Open page](<myapp:open shared page>)"));
        }

        #[test]
        fn keeps_normal_link_destinations() {
            let html = r#"<article><p><a href="https://example.com/page">Open page</a></p></article>"#;
            let md = html_to_markdown(html);
            assert!(md.contains("[Open page](https://example.com/page)"));
        }

        #[test]
        fn omits_dangerous_link_destinations() {
            let html = r#"<p><a href="javascript:alert(1)">Open page</a></p>"#;
            let md = html_to_markdown(html);
            assert!(!md.contains("javascript:"));
            assert!(md.contains("Open page"));
        }

        #[test]
        fn sanitizes_raw_iframe_attributes() {
            let html = r#"<p>Text</p><iframe src="javascript:alert(1)" srcdoc="&lt;script&gt;alert(1)&lt;/script&gt;" onload="alert(1)"></iframe>"#;
            let md = html_to_markdown(html);
            assert!(!md.contains("javascript:"));
            assert!(!md.contains("srcdoc"));
            assert!(!md.contains("onload"));
            assert!(md.contains("<iframe></iframe>"));
        }

        #[test]
        fn removes_data_urls_from_raw_iframe_sources() {
            let html = r#"<p>Text</p><iframe src="data:image/svg+xml,&lt;svg onload=alert(1)&gt;"></iframe>"#;
            let md = html_to_markdown(html);
            assert!(!md.contains("data:image"));
            assert!(md.contains("<iframe></iframe>"));
        }

        #[test]
        fn keeps_safe_raw_iframe_attributes() {
            let html = r#"<p>Text</p><iframe src="https://example.com/embed" width="100%" allowfullscreen=""></iframe>"#;
            let md = html_to_markdown(html);
            assert!(md.contains(
                r#"<iframe src="https://example.com/embed" width="100%" allowfullscreen=""></iframe>"#
            ));
        }

        #[test]
        fn encodes_markdown_syntax_in_raw_iframe_attributes() {
            let html = r#"<p>Text</p><iframe src="https://example.com/embed?a=1&amp;b=2" title="a&#10;&#10;[click](javascript:alert(1))" data-x="`\"></iframe>"#;
            let md = html_to_markdown(html);
            assert!(!md.contains("[click]"));
            assert!(md.contains("a=1&#38;b=2"));
            assert!(md.contains("&#10;&#10;&#91;click&#93;"));
            assert!(md.contains("&#96;&#92;"));
        }

        #[test]
        fn does_not_reassemble_dangerous_iframe_url_during_postprocessing() {
            let html = r#"<p>Text</p><iframe src="java[](x)script:alert(1)"></iframe>"#;
            let md = html_to_markdown(html);
            assert!(!md.contains("javascript:"));
            assert!(md.contains("java&#91;&#93;(x)script:alert(1)"));
        }

        #[test]
        fn fences_raw_html_when_conversion_fails() {
            let html = "<p>Text ``` </p><img src=x onerror=alert(1)>";
            let fallback = conversion_failure_fallback(html);
            assert!(fallback.contains("````html\n<p>Text ``` </p><img src=x onerror=alert(1)>\n````"));
        }

        #[test]
        fn omits_image_alt_text_but_preserves_link_wrapping() {
            let html = r#"<p>Hello world</p><a href="https://example.com/image"><img src="https://example.com/img.png" alt="photo"></a>"#;
            let md = html_to_markdown(html);
            assert!(md.contains("[![](https://example.com/img.png)](https://example.com/image)"));
            assert!(!md.contains("photo"));
        }

        #[test]
        fn removes_wbr_tags_without_spaces() {
            let html = r#"<article><p>Super<wbr>cali<wbr>fragilistic</p></article>"#;
            let md = html_to_markdown(html);
            assert!(md.contains("Supercalifragilistic"));
        }

        #[test]
        fn handles_wbr_inside_links() {
            let html = r#"<p><a href="https://example.com">long<wbr>word</a></p>"#;
            let md = html_to_markdown(html);
            assert!(md.contains("longword"));
        }

        #[test]
        fn converts_basic_tables() {
            let html = r#"<article>
                <table>
                    <tr><th>A</th><th>B</th></tr>
                    <tr><td>1</td><td>2</td></tr>
                </table>
            </article>"#;
            let md = html_to_markdown(html);
            assert!(md.contains("| A | B |"));
            assert!(md.contains("| 1 | 2 |"));
        }
    }
}
