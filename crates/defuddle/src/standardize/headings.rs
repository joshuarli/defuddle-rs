use crate::dom::{Document, NodeId};
use rustc_hash::FxHashSet;

fn copy_link_actions_widget(doc: &Document, heading: NodeId, widget: NodeId) -> bool {
    let Some(id) = doc.get_attr(heading, "id") else { return false };
    if !doc.tag_name_is(widget, "div")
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
        } else if !anchor_seen && crate::content_utils::plain_symbol_fragment(doc, node) == Some(id) {
            anchor_seen = true;
        } else {
            return false;
        }
    }
    anchor_seen && label.trim().eq_ignore_ascii_case("copy link")
}

fn decorative_symbol_permalink(
    doc: &Document, heading: NodeId, anchor: NodeId, notes: &crate::footnotes::NoteSources,
) -> bool {
    if notes.named_ref_nodes.contains(&anchor) {
        return false;
    }
    let Some(fragment) = crate::content_utils::plain_symbol_fragment(doc, anchor) else {
        return false;
    };
    if doc.get_attr(heading, "id") == Some(fragment) {
        return true;
    }
    // The pinned named-reference heading has an orphaned leading '#results'
    // within a simple direct span, followed immediately by the text Results.
    // Do not infer generic slugs or remove links to actual original IDs.
    if doc.get_attr(heading, "id").is_some()
        || !notes.has_named_ref_in(doc, heading)
        || notes.contains_original_id(fragment)
        || doc.query_selector_all("[id]").iter().any(|&id| doc.get_attr(id, "id") == Some(fragment))
    {
        return false;
    }
    let Some(parent) = doc.parent(anchor).filter(|&node| {
        doc.tag_name_is(node, "span") && doc.parent(node) == Some(heading)
    }) else { return false };
    let siblings = doc.children(parent);
    let Some(index) = siblings.iter().position(|&node| node == anchor) else { return false };
    siblings[..index].iter().all(|&node| {
        doc.is_comment(node) || doc.text_node_value(node).is_some_and(|text| text.trim().is_empty())
    }) && siblings.get(index + 1).and_then(|&node| doc.text_node_value(node))
        .is_some_and(|text| text.trim().eq_ignore_ascii_case(fragment))
}

pub(crate) fn prepare_rich_headings(
    doc: &mut Document,
    content: NodeId,
    notes: &crate::footnotes::NoteSources,
) -> FxHashSet<NodeId> {
    let mut rich = FxHashSet::default();
    for heading in doc.query_selector_all_in_subtree(content, "h1,h2,h3,h4,h5,h6") {
        // Ordinary headings may also contain the pinned donor's exact copy
        // widget. Its own target, plain symbol and sole Copy link label are
        // stronger evidence than the ambiguous "actions" class alone.
        for child in doc.children(heading).to_vec() {
            if copy_link_actions_widget(doc, heading, child) {
                doc.remove(child);
            }
        }
        if !doc.query_selector_all_in_subtree(heading, "math").iter()
            .any(|&math| crate::footnotes::has_inline_mathml_tex(doc, math))
            && !notes.has_named_ref_in(doc, heading)
        {
            continue;
        }
        rich.insert(heading);
        // Keep genuine links, math, accessible text and original heading ID.
        // A wrapper around the title may also contain a decorative permalink;
        // remove only that decoration, never the containing title.
        for node in doc.query_selector_all_in_subtree(heading, "*") {
            if node == heading || doc.is_removed(node) || doc.closest(node, "math").is_some() {
                continue;
            }
            let tag = doc.tag_name(node);
            if decorative_symbol_permalink(doc, heading, node, notes) {
                doc.remove(node);
            } else if tag == "button" && doc.closest(node, ".permalink-widget").is_some()
                && doc.text_content(node).trim().eq_ignore_ascii_case("copy link")
            {
                doc.remove(node);
            } else if tag.contains('-') && !doc.is_svg_element(node) {
                // Custom phrasing content belongs in this heading, not a
                // nested div which Markdown would split into a second block.
                doc.set_tag_name(node, "span");
            }
        }
    }
    rich
}

pub(crate) fn standardize_headings(doc: &mut Document, content_id: NodeId, metadata_title: &str, rich: &FxHashSet<NodeId>) {
    // Promote h1 → h2 (same as upstream)
    for level in 1..=1 {
        for id in doc.query_selector_all_in_subtree(content_id, &format!("h{level}")) {
            doc.set_tag_name(id, "h2");
        }
    }

    // Remove first h2 if its text matches the metadata title (upstream behavior)
    if !metadata_title.is_empty() {
        let h2s = doc.query_selector_all_in_subtree(content_id, "h2");
        if let Some(&first_h2) = h2s.first() {
            // A duplicate visible title can still contain a substantive
            // citation placeholder or MathML that belongs to the article.
            if rich.contains(&first_h2) { return; }
            // Strip permalink anchors from heading before comparison
            let permalink_anchors = doc.query_selector_all_in_subtree(
                first_h2,
                "a.headerlink, a.permalink, .headerlink, .permalink",
            );
            for &anchor_id in &permalink_anchors {
                doc.remove(anchor_id);
            }
            let heading_text = crate::content_utils::normalize_text(&doc.text_content(first_h2));
            let normalized_title = crate::content_utils::normalize_text(metadata_title);
            if !normalized_title.is_empty() && heading_text == normalized_title {
                doc.remove(first_h2);
            }
        }
    }
}

pub(crate) fn remove_trailing_headings(doc: &mut Document, content_id: NodeId) {
    let children = doc.children(content_id).to_vec();
    for &child in children.iter().rev() {
        if !doc.is_element(child) {
            if doc.text_content(child).trim().is_empty() {
                continue;
            }
            break;
        }

        if doc.tag_name_is_any(child, &["h1", "h2", "h3", "h4", "h5", "h6"]) {
            if !doc
                .text_content(child)
                .trim()
                .eq_ignore_ascii_case("conclusion")
            {
                doc.remove(child);
            }
            continue;
        }

        if !doc.text_content(child).trim().is_empty() {
            break;
        }
    }
}

pub(crate) fn simplify_heading_children(doc: &mut Document, content_id: NodeId, rich: &FxHashSet<NodeId>) {
    for level in 1..=6 {
        let headings = doc.query_selector_all_in_subtree(content_id, &format!("h{level}"));
        for h_id in headings {
            // Rich headings were already handled without destroying links.
            if rich.contains(&h_id) { continue; }
            for anchor in doc.query_selector_all_in_subtree(h_id, "a") {
                if doc
                    .get_attr(anchor, "href")
                    .is_some_and(|href| href.contains("action=edit"))
                {
                    if let Some(edit_section) = doc.closest(anchor, ".mw-editsection") {
                        doc.remove(edit_section);
                    } else {
                        doc.remove(anchor);
                    }
                }
            }
            let children = doc.children(h_id).to_vec();
            for child in children {
                if !doc.is_element(child) {
                    continue;
                }
                let class = doc.get_attr(child, "class").unwrap_or("");
                // Remove buttons, empty anchors (# links), permalink elements
                if doc.tag_name_is(child, "button") {
                    doc.remove(child);
                } else if doc.tag_name_is(child, "a") {
                    let href = doc.get_attr(child, "href").unwrap_or("");
                    let is_edit_link = href.contains("action=edit");
                    let is_hash_link = href.starts_with('#');
                    if is_hash_link
                        || is_edit_link
                        || crate::content_utils::contains_ascii_case_insensitive(class, "permalink")
                        || crate::content_utils::contains_ascii_case_insensitive(
                            class,
                            "anchor-link",
                        )
                        || crate::content_utils::contains_ascii_case_insensitive(
                            class,
                            "heading-anchor",
                        )
                        || crate::content_utils::contains_ascii_case_insensitive(
                            class,
                            "headerlink",
                        )
                    {
                        let text = doc.text_content(child).trim().to_string();
                        if is_edit_link
                            || text.is_empty()
                            || matches!(text.as_str(), "#" | "¶" | "§")
                        {
                            doc.remove(child);
                        } else {
                            doc.unwrap(child);
                        }
                    }
                }
            }
        }
    }
}
