//! Footnote standardization: collect inline references and definitions,
//! normalize to <ol id="footnotes"> format.
//!
//! Handles: WordPress block footnotes, pulldown-cmark, Hugo, Easy Footnotes,
//! HR-separated sup-numbered, named anchors, heading-separated, p.footnote.

use crate::dom::{Document, NodeId};
use rustc_hash::FxHashMap;
use std::sync::OnceLock;

mod inline;
pub(crate) use inline::{NoteOutput, NoteSources, collect as collect_explicit_notes, finish as finish_explicit_notes, retain_note_sources, normalize_mathml_for_markdown, has_inline_mathml_tex};

/// Footnote heading regex — matches headings that delimit footnote sections.
/// Also matches compound headings like "References and notes".
const FOOTNOTE_SECTION_RE: &str =
    r"(?i)^(?:foot\s*notes?|end\s*notes?|notes?|references?)(?:\s+and\s+notes?)?$";

static FOOTNOTE_MARKER_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static TERMINAL_PERIOD_RE: OnceLock<regex_lite::Regex> = OnceLock::new();
static FOOTNOTE_SECTION_REGEX: OnceLock<regex_lite::Regex> = OnceLock::new();

/// Inline reference selectors
const INLINE_REF_SELECTORS: &[&str] = &[
    "sup.footnoteref",
    "sup.footnote-reference",
    "span.footnote-reference",
    "span.footnote-link",
    "a[data-type=\"noteref\"]",
    "a[id^=\"fnref\"]",
    "sup[id^=\"fnref:\"]",
    "span[id^=\"fnref:\"]",
    "sup[id^=\"fnr\"]",
    "a.citation",
    // Additional patterns from upstream FOOTNOTE_INLINE_REFERENCES_SELECTOR
    "sup.reference",
    "a[id^=\"ref-link\"]",
    "a[href^=\"#fn\"]",
    "a[href^=\"#cite\"]",
    "a[href^=\"#reference\"]",
    "a[href^=\"#footnote\"]",
    "a[href^=\"#r\"]",
    "a[href^=\"#b\"]",
    "a[href*=\"cite_note\"]",
    "a[href*=\"cite_ref\"]",
    "a.footnote-anchor",
    "span.footnote-hovercard-target a",
    "a[role=\"doc-biblioref\"]",
    "sup[data-fn] > a[href^=\"#\"]",
    "sup[id^=\"ftnt_ref\"] a[href^=\"#ftnt\"]",
    "span.easy-footnote > a[href^=\"#easy-footnote-bottom-\"]",
    "a.footnote[href^=\"#\"]",
];

pub(crate) fn standardize_footnotes(
    doc: &mut Document, content_id: NodeId, named_refs: &rustc_hash::FxHashSet<NodeId>,
) -> Option<NodeId> {
    let mut definitions: FxHashMap<usize, String> = FxHashMap::default();
    let mut anchor_keys = collect_anchor_definitions(doc, content_id, &mut definitions);
    anchor_keys.extend(collect_labeled_section_keys(doc));
    anchor_keys.extend(collect_br_separated_defs(doc, content_id, &mut definitions));

    for anchor_id in doc.query_selector_all_in_subtree(content_id, "a") {
        if named_refs.contains(&anchor_id) { continue; }
        let Some(href) = doc.get_attr(anchor_id, "href") else {
            continue;
        };
        let fragment = href.rsplit('#').next().unwrap_or("");
        if let Some((_, number)) = anchor_keys.iter().find(|(key, _)| key == fragment) {
            doc.set_attr(anchor_id, "data-fn-ref", &number.to_string());
        }
    }

    // Phase 1: Mark inline references matching known selectors
    let mut ref_count = doc
        .query_selector_all_in_subtree(content_id, "a")
        .iter()
        .filter(|id| !named_refs.contains(*id) && doc.get_attr(**id, "data-fn-ref").is_some())
        .count();
    let special_refs = doc
        .query_selector_all_in_subtree(content_id, "*")
        .into_iter()
        .filter(|id| {
            let class = doc.get_attr(*id, "class").unwrap_or("");
            class
                .split_whitespace()
                .any(|name| name == "easy-footnote" || name == "inline-footnote")
        })
        .collect::<Vec<_>>();
    for id in special_refs {
        if named_refs.contains(&id) { continue; }
        ref_count += 1;
        doc.set_attr(id, "data-fn-ref", &ref_count.to_string());
    }
    let wp_refs = doc
        .query_selector_all_in_subtree(content_id, "*")
        .into_iter()
        .filter(|id| {
            doc.tag_name(*id).eq_ignore_ascii_case("sup") && doc.get_attr(*id, "data-fn").is_some()
        })
        .collect::<Vec<_>>();
    for sup_id in wp_refs {
        if named_refs.contains(&sup_id) { continue; }
        ref_count += 1;
        doc.set_attr(sup_id, "data-fn-ref", &ref_count.to_string());
        for anchor_id in doc.query_selector_all_in_subtree(sup_id, "a") {
            doc.set_attr(anchor_id, "data-fn-ref", &ref_count.to_string());
        }
    }
    let marked_anchors = doc
        .query_selector_all_in_subtree(content_id, "a")
        .into_iter()
        .filter(|id| {
            !named_refs.contains(id) && doc.get_attr(*id, "data-fn-ref").is_some()
                && !doc
                    .closest(*id, "sup")
                    .is_some_and(|sup| doc.get_attr(sup, "data-fn").is_some())
        })
        .collect::<Vec<_>>();
    for anchor_id in marked_anchors {
        let Some(num_str) = doc.get_attr(anchor_id, "data-fn-ref") else {
            continue;
        };
        let Ok(num) = num_str.parse::<usize>() else {
            continue;
        };
        if definitions.contains_key(&num) {
            let raw_display = doc.text_content(anchor_id).trim().to_string();
            let display = raw_display.trim_matches(['[', ']']);
            // Reuse an enclosing standalone superscript rather than nesting
            // a canonical reference inside an unrecognized outer <sup>.
            let enclosing_sup = doc.parent(anchor_id).filter(|&parent| {
                doc.tag_name_is(parent, "sup")
                    && doc.children(parent).iter().all(|&child| child == anchor_id
                        || doc.text_node_value(child).is_some_and(|text| text.trim().is_empty()))
            });
            let replacement = if raw_display != display && enclosing_sup.is_none() {
                format!(
                    " <sup id=\"fnref:{num}\"><a data-fn-done=\"true\" href=\"#fn:{num}\">{display}</a></sup> "
                )
            } else {
                format!(
                    "<sup id=\"fnref:{num}\"><a data-fn-done=\"true\" href=\"#fn:{num}\">{display}</a></sup>"
                )
            };
            doc.replace_with_html(enclosing_sup.unwrap_or(anchor_id), &replacement);
        }
    }
    for selector in INLINE_REF_SELECTORS {
        if *selector == "sup[data-fn] > a[href^=\"#\"]" {
            continue;
        }
        let els = doc.query_selector_all_in_subtree(content_id, selector);
        for el_id in els {
            if named_refs.contains(&el_id) || doc.has_closest(el_id, &["pre", "code"]) {
                continue;
            }
            if doc.get_attr(el_id, "data-fn-ref").is_some() {
                continue;
            }
            ref_count += 1;
            doc.set_attr(el_id, "data-fn-ref", &ref_count.to_string());
        }
    }

    // Phase 1b: Detect bare <sup> elements with numeric markers (e.g., <sup>1</sup>, <sup>[2]</sup>)
    let footnote_marker_re = FOOTNOTE_MARKER_RE
        .get_or_init(|| regex_lite::Regex::new(r"^\[?\(?(\d{1,4})\)?\]?$").unwrap());
    let bare_sups = doc.query_selector_all_in_subtree(content_id, "sup");
    for sup_id in bare_sups {
        if named_refs.contains(&sup_id) || doc.has_closest(sup_id, &["pre", "code"]) {
            continue;
        }
        if doc.has_closest(sup_id, &["p.footnote", "p.footnotes", "li.footnote"]) {
            continue;
        }
        if doc.get_attr(sup_id, "data-fn-ref").is_some() {
            continue;
        }
        let text = doc.text_content(sup_id).trim().to_string();
        if footnote_marker_re.is_match(&text) {
            ref_count += 1;
            doc.set_attr(sup_id, "data-fn-ref", &ref_count.to_string());
        }
    }

    if ref_count == 0 {
        return None;
    }

    // Phase 2: Collect definitions from various formats
    collect_wp_footnotes(doc, content_id, &mut definitions);
    collect_pulldown_cmark_defs(doc, content_id, &mut definitions);
    collect_hugo_defs(doc, content_id, &mut definitions);
    collect_easy_footnotes(doc, content_id, &mut definitions);
    collect_google_docs_defs(doc, content_id, &mut definitions);
    collect_hr_separated_defs(doc, content_id, &mut definitions);
    collect_heading_separated_defs(doc, content_id, &mut definitions, &anchor_keys);
    collect_p_class_defs(doc, content_id, &mut definitions);

    if definitions.is_empty() {
        return None;
    }

    // Phase 3: Build unified <div id="footnotes"><ol>...</ol></div>
    let mut ol_html = String::from("<div id=\"footnotes\">\n<ol>\n");
    let mut numbers = definitions.keys().copied().collect::<Vec<_>>();
    numbers.sort_unstable();
    for num in numbers {
        let def_html = definitions.get(&num).expect("footnote definition exists");
        ol_html.push_str(&format!(
            "<li id=\"fn:{num}\">{def_html}<a class=\"footnote-backref\" title=\"return to article\" href=\"#fnref:{num}\">\u{21A9}</a></li>\n"
        ));
    }
    ol_html.push_str("</ol>\n</div>");

    // Append footnote list after the content_id
    let before = doc.children(content_id).len();
    doc.append_html(content_id, &ol_html);
    let generated_list = doc.children(content_id).get(before).copied().and_then(|section| {
        doc.children(section).iter().copied().find(|&id| doc.tag_name_is(id, "ol"))
    });

    // Phase 4: Convert inline refs to sup with anchor
    let google_refs = doc
        .query_selector_all_in_subtree(content_id, "sup")
        .into_iter()
        .filter_map(|id| {
            let value = doc.get_attr(id, "id")?.to_string();
            let num = value.strip_prefix("ftnt_ref")?.parse::<usize>().ok()?;
            Some((id, num))
        })
        .collect::<Vec<_>>();
    for (id, num) in google_refs {
        if named_refs.contains(&id) { continue; }
        if definitions.contains_key(&num) {
            doc.replace_with_html(
                id,
                &format!("<sup id=\"fnref:{num}\"><a href=\"#fn:{num}\">{num}</a></sup>"),
            );
        }
    }
    let special_refs = doc
        .query_selector_all_in_subtree(content_id, "*")
        .into_iter()
        .filter(|id| {
            let class = doc.get_attr(*id, "class").unwrap_or("");
            class
                .split_whitespace()
                .any(|name| name == "easy-footnote" || name == "inline-footnote")
        })
        .collect::<Vec<_>>();
    for id in special_refs {
        if named_refs.contains(&id) { continue; }
        let Some(num_str) = doc.get_attr(id, "data-fn-ref") else {
            continue;
        };
        let Ok(num) = num_str.parse::<usize>() else {
            continue;
        };
        if definitions.contains_key(&num) {
            let display = doc.text_content(id).trim().to_string();
            doc.replace_with_html(
                id,
                &format!("<sup id=\"fnref:{num}\"><a href=\"#fn:{num}\">{display}</a></sup>"),
            );
        }
    }
    let wp_refs = doc
        .query_selector_all_in_subtree(content_id, "*")
        .into_iter()
        .filter(|id| {
            doc.tag_name(*id).eq_ignore_ascii_case("sup") && doc.get_attr(*id, "data-fn").is_some()
        })
        .collect::<Vec<_>>();
    for sup_id in wp_refs {
        if named_refs.contains(&sup_id) { continue; }
        let Some(num_str) = doc.get_attr(sup_id, "data-fn-ref") else {
            continue;
        };
        let Ok(num) = num_str.parse::<usize>() else {
            continue;
        };
        if !definitions.contains_key(&num) {
            continue;
        }
        let display = doc.text_content(sup_id).trim().to_string();
        doc.replace_with_html(
            sup_id,
            &format!("<sup id=\"fnref:{num}\"><a href=\"#fn:{num}\">{display}</a></sup>"),
        );
    }
    for selector in INLINE_REF_SELECTORS {
        if *selector == "sup[data-fn] > a[href^=\"#\"]" {
            continue;
        }
        let els = doc.query_selector_all_in_subtree(content_id, selector);
        for el_id in els {
            if named_refs.contains(&el_id) || doc.get_attr(el_id, "data-fn-done").is_some() {
                continue;
            }
            if let Some(num_str) = doc.get_attr(el_id, "data-fn-ref")
                && let Ok(num) = num_str.parse::<usize>()
                && definitions.contains_key(&num)
            {
                let sup_text = doc.text_content(el_id).trim().to_string();
                let display = if sup_text.is_empty() {
                    num.to_string()
                } else {
                    sup_text
                };
                let html =
                    format!("<sup id=\"fnref:{num}\"><a href=\"#fn:{num}\">{display}</a></sup>");
                doc.replace_with_html(el_id, &html);
            }
        }
    }

    // Phase 4b: Also convert bare <sup> elements that were marked in Phase 1b
    let bare_sups = doc.query_selector_all_in_subtree(content_id, "sup");
    for sup_id in bare_sups {
        if named_refs.contains(&sup_id) { continue; }
        if let Some(num_str) = doc.get_attr(sup_id, "data-fn-ref")
            && let Ok(num) = num_str.parse::<usize>()
            && definitions.contains_key(&num)
            // Only convert if not already handled (simpler than checking all selectors)
            && doc.get_attr(sup_id, "id").is_none()
        {
            let sup_text = doc.text_content(sup_id).trim().to_string();
            let display = if sup_text.is_empty() {
                num.to_string()
            } else {
                sup_text
            };
            let html = format!("<sup id=\"fnref:{num}\"><a href=\"#fn:{num}\">{display}</a></sup>");
            doc.replace_with_html(sup_id, &html);
        }
    }

    for sup_id in doc
        .query_selector_all_in_subtree(content_id, "sup")
        .into_iter()
        .filter(|id| {
            doc.get_attr(*id, "class")
                .unwrap_or("")
                .split_whitespace()
                .any(|class| class == "reference")
                && !doc.query_selector_all_in_subtree(*id, "sup").is_empty()
        })
        .collect::<Vec<_>>()
    {
        doc.unwrap(sup_id);
    }
    generated_list
}

fn collect_google_docs_defs(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) {
    let paragraphs = doc.query_selector_all_in_subtree(content_id, "p");
    for paragraph in paragraphs {
        let Some(id) = doc.get_attr(paragraph, "id") else {
            continue;
        };
        let Some(num) = id
            .strip_prefix("ftnt")
            .and_then(|v| v.parse::<usize>().ok())
        else {
            continue;
        };
        for anchor in doc.query_selector_all_in_subtree(paragraph, "a") {
            if doc
                .get_attr(anchor, "href")
                .is_some_and(|href| href.starts_with("#ftnt_ref"))
            {
                doc.remove(anchor);
            }
        }
        defs.entry(num).or_insert_with(|| doc.inner_html(paragraph));
        if let Some(parent) = doc.parent(paragraph)
            && doc.tag_name(parent).eq_ignore_ascii_case("div")
        {
            doc.remove(parent);
        } else {
            doc.remove(paragraph);
        }
    }
}

/// WordPress block footnotes: ol.wp-block-footnotes.
fn collect_wp_footnotes(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) {
    let lists = doc.query_selector_all_in_subtree(content_id, "ol.wp-block-footnotes");
    for list_id in lists {
        let items = doc.query_selector_all_in_subtree(list_id, "li");
        for &li_id in items.iter() {
            let num = defs.len() + 1;
            for anchor_id in doc.query_selector_all_in_subtree(li_id, "a") {
                if doc
                    .get_attr(anchor_id, "aria-label")
                    .is_some_and(|label| label.to_ascii_lowercase().contains("jump to footnote"))
                {
                    doc.remove(anchor_id);
                }
            }
            defs.entry(num).or_insert_with(|| doc.inner_html(li_id));
        }
        doc.remove(list_id);
    }
}

/// pulldown-cmark: div.footnote-definition with id="N".
fn collect_pulldown_cmark_defs(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) {
    let defs_els = doc.query_selector_all_in_subtree(content_id, "div.footnote-definition");
    for def_id in defs_els {
        let labels = doc.query_selector_all_in_subtree(def_id, "sup.footnote-definition-label");
        for label_id in labels {
            doc.remove(label_id);
        }
        if let Some(id_attr) = doc.get_attr(def_id, "id")
            && let Ok(num) = id_attr.trim().parse::<usize>()
        {
            defs.entry(num).or_insert_with(|| {
                let html = doc.inner_html(def_id);
                let terminal_period = TERMINAL_PERIOD_RE
                    .get_or_init(|| regex_lite::Regex::new(r"\.</p>\s*$").unwrap());
                terminal_period.replace(&html, "</p>").to_string()
            });
        }
        doc.remove(def_id);
    }
}

/// Hugo-style: sup.footnote-ref → definition in div.footnotes.
fn collect_hugo_defs(
    _doc: &mut Document,
    _content_id: NodeId,
    _defs: &mut FxHashMap<usize, String>,
) {
}

/// Easy Footnotes WP plugin: span.easy-footnote → definition in ol.easy-footnotes-wrapper.
fn collect_easy_footnotes(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) {
    let lists = doc
        .query_selector_all_in_subtree(content_id, "*")
        .into_iter()
        .filter(|id| {
            doc.tag_name(*id).eq_ignore_ascii_case("ol")
                && doc
                    .get_attr(*id, "class")
                    .unwrap_or("")
                    .split_whitespace()
                    .any(|name| name == "easy-footnotes-wrapper")
        })
        .collect::<Vec<_>>();
    for list_id in lists {
        let items = doc
            .query_selector_all_in_subtree(list_id, "li")
            .into_iter()
            .filter(|id| {
                doc.get_attr(*id, "class")
                    .unwrap_or("")
                    .contains("easy-footnote-single")
            })
            .collect::<Vec<_>>();
        for (index, item) in items.into_iter().enumerate() {
            for marker in doc
                .query_selector_all_in_subtree(item, "span")
                .into_iter()
                .filter(|id| {
                    doc.get_attr(*id, "class")
                        .unwrap_or("")
                        .contains("margin-adjust")
                })
                .collect::<Vec<_>>()
            {
                doc.remove(marker);
            }
            for backlink in doc
                .query_selector_all_in_subtree(item, "a")
                .into_iter()
                .filter(|id| doc.get_attr(*id, "class").unwrap_or("").contains("to-top"))
                .collect::<Vec<_>>()
            {
                doc.remove(backlink);
            }
            defs.insert(index + 1, doc.inner_html(item));
        }
        doc.remove(list_id);
    }

    let inline_refs = doc
        .query_selector_all_in_subtree(content_id, "*")
        .into_iter()
        .filter(|id| {
            doc.get_attr(*id, "class")
                .unwrap_or("")
                .split_whitespace()
                .any(|name| name == "inline-footnote")
        })
        .collect::<Vec<_>>();
    for (index, id) in inline_refs.into_iter().enumerate() {
        let body = doc
            .query_selector_all_in_subtree(id, "*")
            .into_iter()
            .find(|child| {
                doc.get_attr(*child, "class")
                    .unwrap_or("")
                    .split_whitespace()
                    .any(|name| name == "footnoteContent")
            });
        if let Some(body) = body {
            let mut html = doc.inner_html(body);
            if html.contains("<a ") && html.trim_end().ends_with('.') {
                html = html.trim_end().trim_end_matches('.').to_string();
            }
            defs.insert(index + 1, html);
            doc.remove(body);
        } else if let Some(title) = doc.get_attr(id, "title") {
            defs.insert(index + 1, title.to_string());
        }
    }
}

fn collect_anchor_definitions(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) -> Vec<(String, usize)> {
    let mut keys = Vec::new();

    let wikipedia_items = doc
        .query_selector_all_in_subtree(content_id, "li")
        .into_iter()
        .filter(|id| {
            doc.get_attr(*id, "id")
                .is_some_and(|value| value.starts_with("cite_note-"))
        })
        .collect::<Vec<_>>();
    let has_wikipedia_items = !wikipedia_items.is_empty();
    for item in wikipedia_items {
        let Some(id) = doc.get_attr(item, "id").map(str::to_string) else {
            continue;
        };
        let Some(number) = id
            .rsplit('-')
            .next()
            .and_then(|value| value.parse::<usize>().ok())
        else {
            continue;
        };
        for backlink in doc.query_selector_all_in_subtree(item, ".mw-cite-backlink") {
            doc.remove(backlink);
        }
        defs.insert(number, doc.inner_html(item));
        keys.push((id, number));
        doc.remove(item);
    }

    let reference_blocks = doc
        .query_selector_all_in_subtree(content_id, "*")
        .into_iter()
        .filter(|id| {
            doc.get_attr(*id, "class")
                .unwrap_or("")
                .split_whitespace()
                .any(|class| class == "reference")
        })
        .collect::<Vec<_>>();
    for block in reference_blocks {
        let Some(anchor) = doc
            .query_selector_all_in_subtree(block, "a")
            .into_iter()
            .find(|id| {
                doc.get_attr(*id, "id")
                    .is_some_and(|value| value.starts_with("ref"))
            })
        else {
            continue;
        };
        let key = doc.get_attr(anchor, "id").unwrap_or("").to_string();
        let Some(number) = key.trim_start_matches("ref").parse::<usize>().ok() else {
            continue;
        };
        let body = doc
            .query_selector_all_in_subtree(block, "*")
            .into_iter()
            .find(|id| {
                doc.get_attr(*id, "class")
                    .unwrap_or("")
                    .split_whitespace()
                    .any(|class| class == "reference-content")
            })
            .map(|id| doc.inner_html(id))
            .unwrap_or_else(|| doc.inner_html(block));
        defs.insert(number, format!("<p>{body}</p>"));
        keys.push((key, number));
        doc.remove(block);
    }
    if !keys.is_empty() && !has_wikipedia_items {
        for heading in doc.query_selector_all_in_subtree(content_id, "h2,h3,h4") {
            if doc
                .text_content(heading)
                .trim()
                .eq_ignore_ascii_case("references")
            {
                doc.remove(heading);
            }
        }
    }
    for references in doc
        .query_selector_all_in_subtree(content_id, "div")
        .into_iter()
        .filter(|id| {
            doc.get_attr(*id, "class")
                .unwrap_or("")
                .split_whitespace()
                .any(|class| class == "references")
        })
        .collect::<Vec<_>>()
    {
        if doc.text_content(references).trim().is_empty() {
            doc.remove(references);
        }
    }

    let named_paragraphs = doc
        .query_selector_all_in_subtree(content_id, "p")
        .into_iter()
        .filter(|id| {
            doc.query_selector_all_in_subtree(*id, "a")
                .iter()
                .any(|anchor| {
                    doc.get_attr(*anchor, "name")
                        .is_some_and(|name| name.to_ascii_lowercase().starts_with("footnote_"))
                })
        })
        .collect::<Vec<_>>();
    for paragraph in named_paragraphs {
        let Some(anchor) = doc
            .query_selector_all_in_subtree(paragraph, "a")
            .into_iter()
            .find(|id| doc.get_attr(*id, "name").is_some())
        else {
            continue;
        };
        let name = doc.get_attr(anchor, "name").unwrap_or("").to_string();
        let Some(number) = name
            .rsplit('_')
            .next()
            .and_then(|value| value.parse::<usize>().ok())
        else {
            continue;
        };
        doc.remove(anchor);
        defs.insert(number, doc.inner_html(paragraph));
        keys.push((name, number));
        doc.remove(paragraph);
    }

    let list_items = doc
        .query_selector_all_in_subtree(content_id, "li")
        .into_iter()
        .filter(|id| {
            doc.query_selector_all_in_subtree(*id, "a")
                .iter()
                .any(|anchor| {
                    doc.get_attr(*anchor, "id")
                        .is_some_and(|value| value.to_ascii_lowercase().starts_with('r'))
                })
        })
        .collect::<Vec<_>>();
    for item in list_items {
        let Some(anchor) = doc
            .query_selector_all_in_subtree(item, "a")
            .into_iter()
            .find(|id| {
                doc.get_attr(*id, "id").is_some_and(|value| {
                    let suffix = value.trim_start_matches(['r', 'R']);
                    suffix.parse::<usize>().is_ok()
                })
            })
        else {
            continue;
        };
        let key = doc.get_attr(anchor, "id").unwrap_or("").to_string();
        let Some(number) = key.trim_start_matches(['r', 'R']).parse::<usize>().ok() else {
            continue;
        };
        doc.remove(anchor);
        defs.insert(number, doc.inner_html(item));
        keys.push((key, number));
        doc.remove(item);
    }

    keys
}

fn collect_labeled_section_keys(doc: &Document) -> Vec<(String, usize)> {
    let re =
        FOOTNOTE_SECTION_REGEX.get_or_init(|| regex_lite::Regex::new(FOOTNOTE_SECTION_RE).unwrap());
    let mut keys = Vec::new();
    for container in doc.query_selector_all("div,section,aside") {
        let class = doc.get_attr(container, "class").unwrap_or("");
        let id = doc.get_attr(container, "id").unwrap_or("");
        if !class.to_ascii_lowercase().contains("footnote")
            && !id.to_ascii_lowercase().contains("footnote")
        {
            continue;
        }
        let Some(heading) = doc
            .query_selector_all_in_subtree(container, "h1,h2,h3,h4,h5,h6")
            .first()
            .copied()
        else {
            continue;
        };
        if !re.is_match(doc.text_content(heading).trim()) {
            continue;
        }
        let Some(list) = doc
            .query_selector_all_in_subtree(container, "ol")
            .first()
            .copied()
        else {
            continue;
        };
        let items = doc
            .children(list)
            .iter()
            .copied()
            .filter(|&id| doc.tag_name_is(id, "li"))
            .collect::<Vec<_>>();
        for (index, item) in items.into_iter().enumerate() {
            if let Some(item_id) = doc.get_attr(item, "id") {
                keys.push((item_id.to_ascii_lowercase(), index + 1));
            }
        }
    }
    keys
}

fn collect_br_separated_defs(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) -> Vec<(String, usize)> {
    let marker_re = FOOTNOTE_MARKER_RE
        .get_or_init(|| regex_lite::Regex::new(r"^\[?\(?\d{1,4}\)?\]?$").unwrap());
    let mut linked_fragments = rustc_hash::FxHashSet::default();
    for anchor in doc.query_selector_all_in_subtree(content_id, "a") {
        let Some(href) = doc.get_attr(anchor, "href") else {
            continue;
        };
        let fragment = href.rsplit('#').next().unwrap_or("").to_ascii_lowercase();
        if !fragment.is_empty() && marker_re.is_match(doc.text_content(anchor).trim()) {
            linked_fragments.insert(fragment);
        }
    }
    if linked_fragments.len() < 2 {
        return Vec::new();
    }

    for block in doc.query_selector_all_in_subtree(content_id, "p,div") {
        if doc.is_removed(block) || !doc.has_selector_in_subtree(block, "br") {
            continue;
        }
        let mut segments: Vec<Vec<NodeId>> = Vec::new();
        let mut current = Vec::new();
        for child in doc.children(block).iter().copied() {
            if doc.tag_name_is(child, "br") {
                if !current.is_empty() {
                    segments.push(std::mem::take(&mut current));
                }
            } else {
                current.push(child);
            }
        }
        if !current.is_empty() {
            segments.push(current);
        }

        let mut definitions = Vec::new();
        for segment in segments {
            let Some(anchor) = leading_named_anchor(doc, &segment) else {
                continue;
            };
            let key = doc
                .get_attr(anchor, "name")
                .or_else(|| doc.get_attr(anchor, "id"))
                .unwrap_or("")
                .to_ascii_lowercase();
            if key.is_empty() || !linked_fragments.contains(&key) {
                continue;
            }

            let backrefs = doc
                .query_selector_all_in_subtree(block, "a")
                .into_iter()
                .filter(|&id| segment.contains(&id) && is_backref_anchor(doc, id))
                .collect::<Vec<_>>();
            for descendant in backrefs {
                doc.remove(descendant);
            }
            let html = segment
                .iter()
                .filter(|&&id| id != anchor && !doc.is_removed(id))
                .map(|&id| doc.outer_html(id))
                .collect::<String>()
                .trim()
                .to_string();
            definitions.push((key, html));
        }

        if definitions.len() < 2 {
            continue;
        }

        let previous = doc.prev_element_sibling(block);
        let mut keys = Vec::new();
        for (key, html) in definitions {
            let mut number = 1;
            while defs.contains_key(&number) {
                number += 1;
            }
            defs.insert(number, html);
            keys.push((key, number));
        }
        if previous.is_some_and(|id| doc.tag_name_is(id, "hr")) {
            doc.remove(previous.expect("previous sibling exists"));
        }
        doc.remove(block);
        return keys;
    }
    Vec::new()
}

fn leading_named_anchor(doc: &Document, segment: &[NodeId]) -> Option<NodeId> {
    for &node in segment {
        if doc.is_text(node) {
            if !doc.text_content(node).trim().is_empty() {
                return None;
            }
            continue;
        }
        if !doc.tag_name_is(node, "a") {
            return None;
        }
        return (doc.get_attr(node, "name").is_some() || doc.get_attr(node, "id").is_some())
            .then_some(node);
    }
    None
}

fn is_backref_anchor(doc: &Document, id: NodeId) -> bool {
    let href = doc.get_attr(id, "href").unwrap_or("");
    let text = doc
        .text_content(id)
        .trim()
        .replace(['\u{FE0E}', '\u{FE0F}'], "");
    href == "#" && (text.is_empty() || text.contains(['↩', '↑', '^']))
}

/// HR-separated sup definitions: <p><sup>N</sup> text</p> after <hr>.
fn collect_hr_separated_defs(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) {
    let children = doc.children(content_id).to_vec();
    let Some(hr_pos) = children
        .iter()
        .position(|&child| doc.tag_name(child).eq_ignore_ascii_case("hr"))
    else {
        return;
    };
    let mut to_remove = Vec::new();
    let mut current_num = None;
    let mut current_html = String::new();
    for &child in &children[hr_pos + 1..] {
        let tag = doc.tag_name(child).to_lowercase();
        if tag.is_empty() {
            continue;
        }
        let marker = doc
            .query_selector_all_in_subtree(child, "strong,sup")
            .into_iter()
            .find_map(|id| doc.text_content(id).trim().parse::<usize>().ok());
        if let Some(num) = marker {
            if let Some(previous) = current_num.take() {
                defs.entry(previous).or_insert_with(|| current_html.clone());
            }
            current_html.clear();
            current_num = Some(num);
            let markers = doc
                .query_selector_all_in_subtree(child, "strong,sup")
                .into_iter()
                .filter(|id| doc.text_content(*id).trim().parse::<usize>().is_ok())
                .collect::<Vec<_>>();
            for id in markers {
                doc.remove(id);
            }
        }
        if current_num.is_some() {
            if tag == "p" || tag == "ul" || tag == "ol" {
                current_html.push_str(&doc.outer_html(child));
            } else {
                current_html.push_str(&doc.inner_html(child));
            }
            current_html.push('\n');
            to_remove.push(child);
        }
    }
    if let Some(previous) = current_num {
        defs.entry(previous).or_insert(current_html);
    }
    for id in children[hr_pos..].iter().chain(to_remove.iter()) {
        let id = *id;
        doc.remove(id);
    }
}

/// Footnotes under "Notes"/"Footnotes"/"References" heading.
fn collect_heading_separated_defs(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
    anchor_keys: &[(String, usize)],
) {
    let re =
        FOOTNOTE_SECTION_REGEX.get_or_init(|| regex_lite::Regex::new(FOOTNOTE_SECTION_RE).unwrap());

    let labeled_containers = doc
        .query_selector_all("div,section,aside")
        .into_iter()
        .filter(|&container| {
            let class = doc.get_attr(container, "class").unwrap_or("");
            let id = doc.get_attr(container, "id").unwrap_or("");
            (class.to_ascii_lowercase().contains("footnote")
                || id.to_ascii_lowercase().contains("footnote"))
                && doc
                    .query_selector_all_in_subtree(container, "h1,h2,h3,h4,h5,h6")
                    .first()
                    .is_some_and(|&heading| re.is_match(doc.text_content(heading).trim()))
        })
        .collect::<Vec<_>>();
    for container in labeled_containers {
        let Some(list) = doc
            .query_selector_all_in_subtree(container, "ol")
            .first()
            .copied()
        else {
            continue;
        };
        let items = doc
            .children(list)
            .iter()
            .copied()
            .filter(|&id| doc.tag_name_is(id, "li"))
            .collect::<Vec<_>>();
        if items.is_empty() {
            continue;
        }
        for (index, item) in items.into_iter().enumerate() {
            let key = doc.get_attr(item, "id").map(str::to_ascii_lowercase);
            let number = key
                .as_deref()
                .and_then(|key| {
                    anchor_keys
                        .iter()
                        .find(|(anchor, _)| anchor == key)
                        .map(|(_, number)| *number)
                })
                .unwrap_or(index + 1);
            defs.entry(number).or_insert_with(|| doc.inner_html(item));
        }
        doc.remove(container);
    }

    let headings = doc.query_selector_all_in_subtree(content_id, "h2,h3,h4,h5,h6");
    let children = doc.children(content_id).to_vec();

    for &h_id in &headings {
        let text = doc.text_content(h_id).trim().to_string();
        if !re.is_match(&text) {
            continue;
        }
        if let Some(pos) = children.iter().position(|&c| c == h_id) {
            if !text.eq_ignore_ascii_case("references and notes") {
                doc.remove(h_id);
            }
            for &child in &children[pos + 1..] {
                let tag = doc.tag_name(child).to_lowercase();
                // Skip whitespace/text nodes between elements
                if tag.is_empty() {
                    continue;
                }
                if doc.tag_name_is_any(child, &["ol", "ul"]) {
                    let items = doc.query_selector_all_in_subtree(child, "li");
                    for &li_id in &items {
                        let num = defs.len() + 1;
                        defs.entry(num).or_insert_with(|| doc.inner_html(li_id));
                    }
                    doc.remove(child);
                    break;
                }
                if tag == "p" {
                    let sups = doc.query_selector_all_in_subtree(child, "sup");
                    if let Some(&sup_id) = sups.first() {
                        let st = doc.text_content(sup_id).trim().to_string();
                        if st.parse::<usize>().is_ok() {
                            doc.remove(sup_id);
                            let num = defs.len() + 1;
                            defs.entry(num).or_insert(doc.inner_html(child));
                            doc.remove(child);
                            continue;
                        }
                    }
                }
                if tag == "div" {
                    let paragraph = doc
                        .query_selector_all_in_subtree(child, "p")
                        .into_iter()
                        .find(|id| {
                            doc.get_attr(*id, "id")
                                .is_some_and(|v| v.starts_with("ftnt"))
                        });
                    if let Some(paragraph) = paragraph {
                        let Some(id) = doc.get_attr(paragraph, "id") else {
                            continue;
                        };
                        let Some(num) = id
                            .strip_prefix("ftnt")
                            .and_then(|v| v.parse::<usize>().ok())
                        else {
                            continue;
                        };
                        for anchor in doc.query_selector_all_in_subtree(paragraph, "a") {
                            if doc
                                .get_attr(anchor, "href")
                                .is_some_and(|href| href.starts_with("#ftnt_ref"))
                            {
                                doc.remove(anchor);
                            }
                        }
                        defs.entry(num).or_insert_with(|| doc.inner_html(paragraph));
                        doc.remove(child);
                        continue;
                    }
                }
                break;
            }
        }
        break;
    }
}

/// p.footnote / li.footnote class definitions.
fn collect_p_class_defs(
    doc: &mut Document,
    content_id: NodeId,
    defs: &mut FxHashMap<usize, String>,
) {
    let ps = doc.query_selector_all_in_subtree(content_id, "p.footnote, p.footnotes, li.footnote");
    for p_id in ps {
        let sup = doc
            .query_selector_all_in_subtree(p_id, "sup")
            .first()
            .copied();
        let num = sup
            .and_then(|id| doc.text_content(id).trim().parse::<usize>().ok())
            .unwrap_or(defs.len() + 1);
        if let Some(sup) = sup {
            doc.remove(sup);
        }
        defs.insert(num, doc.inner_html(p_id));
        doc.remove(p_id);
    }
}

#[cfg(test)]
mod tests {
    use super::standardize_footnotes;
    use crate::dom::Document;

    #[test]
    fn standardizes_br_separated_named_anchor_definitions() {
        let mut doc = Document::parse(
            r##"<article>
                <p>First claim<a href="#one"><sup>1</sup></a>.</p>
                <p>Second claim<a href="#two"><sup>2</sup></a>.</p>
                <p>Third claim<a href="#three"><sup>3</sup></a>.</p>
                <hr>
                <p id="footnote">
                    <a name="one"><sup>1</sup></a> First definition. <a href="#">↩</a>
                    <br><br>
                    <a name="two"><sup>2</sup></a> Second definition with a <a href="https://example.com">link</a>. <a href="#">↩</a>
                    <br><br>
                    <a name="three"><sup>3</sup></a> Third definition. <a href="#">↩</a>
                </p>
            </article>"##,
        );
        let root = doc
            .query_selector_all("article")
            .first()
            .copied()
            .expect("article root");

        let _ = standardize_footnotes(&mut doc, root, &Default::default());

        let html = doc.outer_html(root);
        assert!(html.contains("href=\"#fn:1\""));
        assert!(html.contains("First definition."));
        assert!(html.contains("Second definition with a"));
        assert!(html.contains("https://example.com"));
        assert_eq!(html.matches("↩").count(), 3);
        assert!(!html.contains("href=\"#\""));
        assert!(!html.contains("name=\"one\""));
        assert!(!html.contains("<hr"));
    }

    #[test]
    fn labeled_ordered_list_ids_map_to_inline_references() {
        let mut doc = Document::parse(
            r##"<article>
                <p>Earlier essay<a href="#footnote-2">2</a> and another claim<a href="#footnote-1">1</a>.</p>
            </article>
            <div class="PostDetail__footnotes">
                <h4>Footnotes</h4>
                <ol>
                    <li id="footnote-1">First definition.</li>
                    <li id="footnote-2">Second definition.</li>
                </ol>
            </div>"##,
        );
        let root = doc.root();

        let _ = standardize_footnotes(&mut doc, root, &Default::default());

        let html = doc.outer_html(root);
        assert!(html.contains("href=\"#fn:2\">2</a>"));
        assert!(html.contains("href=\"#fn:1\">1</a>"));
        assert!(html.contains("<li id=\"fn:1\">First definition."));
        assert!(html.contains("<li id=\"fn:2\">Second definition."));
        assert!(!html.contains("PostDetail__footnotes"));
    }
}
