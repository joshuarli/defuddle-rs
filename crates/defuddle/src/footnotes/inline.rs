//! Explicit inline and linked note formats. Collect by authored identity and
//! retain generated references by NodeId, separate from legacy numeric heuristics.
use crate::dom::{Document, NodeId};
use rustc_hash::{FxHashMap, FxHashSet};

const LATEXML: &str = "span.ltx_note.ltx_role_footnote";
const SIDENOTE: &str = "span.sidenote-container";
const ASIDE_REF: &str = "span[data-definition]";
const NAMED_LIST_REF: &str = "sup.footnote-reference > a[role=\"doc-noteref\"][href^=\"#\"]";

fn class(doc: &Document, id: NodeId, value: &str) -> bool {
    doc.get_attr(id, "class")
        .is_some_and(|classes| classes.split_whitespace().any(|token| token == value))
}

// Require the specific note structure, not merely a hidden span somewhere
// within the document. Hidden descendants other than the wrappers stay pruned.
fn latexml_body(doc: &Document, note: NodeId) -> Option<(NodeId, NodeId)> {
    let outer = doc.children(note).iter().copied().find(|&id| {
        class(doc, id, "ltx_note_outer")
    })?;
    let body = doc.children(outer).iter().copied().find(|&id| {
        class(doc, id, "ltx_note_content")
    })?;
    Some((outer, body))
}

fn unique_ids(doc: &Document) -> FxHashMap<String, Option<NodeId>> {
    let mut ids = FxHashMap::default();
    for id in doc.query_selector_all("[id]") {
        let Some(value) = doc.get_attr(id, "id").filter(|value| !value.is_empty()) else {
            continue;
        };
        ids.entry(value.to_owned())
            .and_modify(|entry| *entry = None)
            .or_insert(Some(id));
    }
    ids
}

fn linked_aside(
    doc: &Document,
    content: NodeId,
    reference: NodeId,
    ids: &FxHashMap<String, Option<NodeId>>,
) -> Option<NodeId> {
    let id = doc.get_attr(reference, "data-definition")?;
    let body = ids.get(id).copied().flatten()?;
    if doc.tag_name_is(body, "aside")
        && doc.contains(content, body)
        && !doc.contains(body, reference)
        && !doc.query_selector_all_in_subtree(reference, "a").is_empty()
    {
        Some(body)
    } else {
        None
    }
}

// The caller removes retained nodes that are not actually consumed by the
// footnote collector. A lost/ambiguous reference cannot expose hidden prose.
#[derive(Default)]
pub(crate) struct NoteSources {
    pub(crate) retained: FxHashSet<NodeId>,
    // Resolve authored IDs before pruning; deleting a duplicate must not
    // accidentally make the other occurrence authoritative.
    ids: FxHashMap<String, Option<NodeId>>,
    latex: Vec<NodeId>,
    sides: Vec<NodeId>,
    aside_refs: Vec<NodeId>,
    list_items: Vec<NodeId>,
    // The explicit role and original unique target, not a matching numeric
    // marker or an arbitrary link to a similarly named list entry.
    named_list_refs: FxHashMap<NodeId, NodeId>,
    pub(crate) named_ref_nodes: FxHashSet<NodeId>,
}

impl NoteSources {
    pub(crate) fn has_named_ref_in(&self, doc: &Document, heading: NodeId) -> bool {
        self.named_ref_nodes.iter().any(|&node| {
            !doc.is_removed(node) && doc.contains(heading, node)
        })
    }

    pub(crate) fn contains_original_id(&self, id: &str) -> bool {
        self.ids.contains_key(id)
    }
}

pub(crate) fn retain_note_sources(doc: &Document, content: NodeId) -> NoteSources {
    let latex = doc.query_selector_all_in_subtree(content, LATEXML);
    let sides = doc.query_selector_all_in_subtree(content, SIDENOTE);
    let aside_refs = doc.query_selector_all_in_subtree(content, ASIDE_REF);
    let list_items = doc.query_selector_all_in_subtree(content, ".footnotes li[id^=\"fn:\"]");
    let named_refs = doc.query_selector_all_in_subtree(content, NAMED_LIST_REF);
    let mut retained = FxHashSet::default();
    for &note in &latex {
        if doc.has_closest(note, &["pre", "code"]) {
            continue;
        }
        if let Some((outer, body)) = latexml_body(doc, note) {
            retained.insert(outer);
            retained.insert(body);
        }
    }
    let ids = if aside_refs.is_empty() && list_items.is_empty() && named_refs.is_empty() {
        FxHashMap::default()
    } else {
        unique_ids(doc)
    };
    let mut named_list_refs = FxHashMap::default();
    let mut named_ref_nodes = FxHashSet::default();
    for reference in named_refs {
        if doc.has_closest(reference, &["pre", "code"]) { continue; }
        let Some(id) = doc.get_attr(reference, "href").and_then(|href| href.strip_prefix('#')) else { continue };
        // Only wholly named targets here: retain preexisting numeric and
        // canonical namespace handling rather than reinterpreting them.
        if id.is_empty() || id.bytes().any(|byte| byte.is_ascii_digit())
            || id.starts_with("fn:") || id.starts_with("fnref:") || id == "footnotes"
        {
            continue;
        }
        named_ref_nodes.insert(reference);
        if let Some(parent) = doc.parent(reference) {
            named_ref_nodes.insert(parent);
        }
        let Some(body) = ids.get(id).copied().flatten() else { continue; };
        let Some(list) = doc.parent(body).filter(|&node| doc.tag_name_is(node, "ol")) else { continue; };
        if doc.tag_name_is(body, "li") && doc.contains(content, body)
            && doc.closest(list, ".footnotes").is_some() && !doc.contains(body, reference)
        {
            named_list_refs.insert(reference, body);
        }
    }
    if !aside_refs.is_empty() {
        for &reference in &aside_refs {
            if doc.has_closest(reference, &["pre", "code"]) {
                continue;
            }
            if let Some(body) = linked_aside(doc, content, reference, &ids) {
                retained.insert(body);
            }
        }
    }
    // Some sources wrap an ordinary explicitly linked footnote list in an
    // aside. Preserve only the pure list wrapper, not other aside content.
    if !list_items.is_empty() {
        let referenced: FxHashSet<_> = doc.query_selector_all_in_subtree(content, "a[href^=\"#fn:\"]")
            .into_iter()
            .filter(|&id| !doc.has_closest(id, &["pre", "code"]))
            .filter_map(|id| doc.get_attr(id, "href").and_then(|href| href.strip_prefix('#')).map(str::to_owned))
            .collect();
        for &item in &list_items {
            let Some(id) = doc.get_attr(item, "id") else { continue };
            if ids.get(id) != Some(&Some(item)) || !referenced.contains(id) { continue; }
            let Some(list) = doc.parent(item).filter(|&id| doc.tag_name_is(id, "ol")) else { continue };
            let Some(aside) = doc.parent(list).filter(|&id| doc.tag_name_is(id, "aside")) else { continue };
            if doc.children(aside).iter().all(|&child| child == list
                || doc.text_node_value(child).is_some_and(|text| text.trim().is_empty())) {
                retained.insert(aside);
            }
        }
    }
    NoteSources { retained, ids, latex, sides, aside_refs, list_items, named_list_refs, named_ref_nodes }
}

#[derive(Eq, Hash, PartialEq)]
enum Identity {
    Inline(NodeId),
    Aside(NodeId),
    List(NodeId),
    Latex(String, String),
}

pub(crate) struct Note {
    html: String,
    references: Vec<NodeId>,
    source_anchor: Option<String>,
}

fn mathml_tex(doc: &Document, math: NodeId) -> Option<String> {
    doc.get_attr(math, "alttext").map(str::to_owned).filter(|text| !text.trim().is_empty())
        .or_else(|| doc.query_selector_all_in_subtree(math, "annotation").into_iter()
            .find(|&id| doc.get_attr(id, "encoding") == Some("application/x-tex"))
            .map(|id| doc.text_content(id)))
        .filter(|text| !text.trim().is_empty())
}

pub(crate) fn has_inline_mathml_tex(doc: &Document, math: NodeId) -> bool {
    doc.get_attr(math, "display") != Some("block") && mathml_tex(doc, math).is_some()
}

pub(crate) fn normalize_mathml_for_markdown(doc: &mut Document, body: NodeId) -> bool {
    let mut changed = false;
    for math in doc.query_selector_all_in_subtree(body, "math") {
        if doc.is_removed(math) { continue; }
        let Some(tex) = mathml_tex(doc, math) else { continue };
        let Some(parent) = doc.parent(math) else { continue };
        let class = if doc.get_attr(math, "display") == Some("block") {
            "math math-display"
        } else {
            "math math-inline"
        };
        // Math may be copied to a Markdown viewer without math support.
        // Do not turn authored alttext into active Markdown links/HTML or
        // allow it to break out of a math delimiter. Keep such TeX as code.
        let lower = tex.to_ascii_lowercase();
        let inert = tex.contains("](") || tex.contains(['`', '$'])
            || (tex.contains('<') && tex.contains('>'))
            || lower.contains("javascript:") || lower.contains("data:")
            || lower.contains("://")
            || (class == "math math-inline" && tex.trim().contains(['\r', '\n']));
        let replacement = if inert {
            doc.create_element(parent, "code", &[])
        } else {
            doc.create_element(parent, "span", &[("class", class)])
        };
        if inert {
            // Inline code spans cannot expose a new block-level line even
            // when the authored MathML contained literal line breaks.
            doc.append_text(replacement, &tex.trim().replace(['\r', '\n'], " "));
        } else {
            doc.append_text(replacement, tex.trim());
        }
        doc.replace_with_node(math, replacement);
        changed = true;
    }
    changed
}

fn strip_backrefs(doc: &mut Document, body: NodeId) {
    for anchor in doc.query_selector_all_in_subtree(body, "a") {
        if doc.get_attr(anchor, "href").is_some_and(|href| href.starts_with("#fnref:"))
            || class(doc, anchor, "footnote-backref")
        {
            doc.remove(anchor);
        }
    }
}

// Use the standalone enclosing superscript when it holds only this reference;
// otherwise preserve independently authored siblings. No untrusted attribute
// is used as an internal marker.
fn reference_node(doc: &Document, anchor: NodeId) -> NodeId {
    doc.parent(anchor).filter(|&parent| {
        doc.tag_name_is(parent, "sup") && doc.children(parent).iter().all(|&child| {
            child == anchor || doc.text_node_value(child).is_some_and(|text| text.trim().is_empty())
        })
    }).unwrap_or(anchor)
}

fn add_ref(
    doc: &mut Document,
    target: NodeId,
    identity: Identity,
    html: String,
    groups: &mut FxHashMap<Identity, usize>,
    notes: &mut Vec<Note>,
) {
    let Some(parent) = doc.parent(target) else { return };
    let index = if let Some(&index) = groups.get(&identity) {
        index
    } else {
        if html.trim().is_empty() {
            return;
        }
        let index = notes.len();
        notes.push(Note { html, references: Vec::new(), source_anchor: None });
        groups.insert(identity, index);
        index
    };
    let marker = doc.create_element(parent, "span", &[]);
    doc.replace_with_node(target, marker);
    notes[index].references.push(marker);
}

pub(crate) fn collect(doc: &mut Document, content: NodeId, sources: &NoteSources) -> Vec<Note> {
    if sources.latex.is_empty() && sources.sides.is_empty() && sources.aside_refs.is_empty()
        && sources.list_items.is_empty() && sources.named_list_refs.is_empty()
    {
        return Vec::new();
    }
    let ids = &sources.ids;
    let mut list_defs = FxHashMap::default();
    for &item in &sources.list_items {
        let Some(id) = doc.get_attr(item, "id") else { continue };
        if ids.get(id) == Some(&Some(item)) {
            list_defs.insert(id.to_owned(), item);
        }
    }
    let latex: FxHashSet<_> = sources.latex.iter().copied().collect();
    let sides: FxHashSet<_> = sources.sides.iter().copied().collect();
    let aside_refs: FxHashSet<_> = sources.aside_refs.iter().copied().collect();
    let mut notes = Vec::new();
    let mut groups = FxHashMap::default();

    // One document-order traversal, independent of selector grouping, gives
    // distinct new note identities stable numbering in their reference order.
    for node in doc.query_selector_all_in_subtree(content, "*") {
        if doc.is_removed(node) || !doc.contains(content, node)
            || doc.has_closest(node, &["pre", "code"])
        {
            continue;
        }
        if latex.contains(&node) {
            let Some((_, body)) = latexml_body(doc, node) else { continue };
            let mark = doc.children(node).iter().copied()
                .find(|&id| class(doc, id, "ltx_note_mark"))
                .map(|id| doc.text_content(id)).unwrap_or_default().trim().to_owned();
            for label in doc.query_selector_all_in_subtree(body, ".ltx_note_mark, .ltx_tag_note") {
                doc.remove(label);
            }
            normalize_mathml_for_markdown(doc, body);
            let html = doc.inner_html(body).trim().to_owned();
            let key = if mark.is_empty() {
                Identity::Inline(node)
            } else {
                // Same visible mark does not imply same body. Preserve markup
                // (including different links/math) when deciding repetition.
                Identity::Latex(mark, html.clone())
            };
            add_ref(doc, node, key, html, &mut groups, &mut notes);
        } else if sides.contains(&node) {
            let Some(body) = doc.children(node).iter().copied()
                .find(|&id| class(doc, id, "sidenote")) else { continue };
            normalize_mathml_for_markdown(doc, body);
            let html = doc.inner_html(body).trim().to_owned();
            add_ref(doc, node, Identity::Inline(node), html, &mut groups, &mut notes);
        } else if aside_refs.contains(&node) {
            if doc.query_selector_all_in_subtree(node, "a").is_empty() { continue; }
            let Some(body) = linked_aside(doc, content, node, ids)
                .or_else(|| doc.get_attr(node, "data-definition")
                    .and_then(|id| ids.get(id).copied().flatten())
                    .filter(|&body| groups.contains_key(&Identity::Aside(body))))
            else { continue };
            if !groups.contains_key(&Identity::Aside(body)) {
                normalize_mathml_for_markdown(doc, body);
            }
            let html = doc.inner_html(body).trim().to_owned();
            add_ref(doc, node, Identity::Aside(body), html, &mut groups, &mut notes);
            if groups.contains_key(&Identity::Aside(body)) && !doc.is_removed(body) {
                doc.remove(body);
            }
        } else if doc.tag_name_is(node, "a") {
            let Some(body) = sources.named_list_refs.get(&node).copied()
                .or_else(|| doc.get_attr(node, "href").and_then(|href| href.strip_prefix('#'))
                    .and_then(|key| list_defs.get(key)).copied()) else { continue };
            if doc.contains(body, node) { continue; }
            if doc.is_removed(body) && !groups.contains_key(&Identity::List(body)) { continue; }
            if !groups.contains_key(&Identity::List(body)) {
                strip_backrefs(doc, body);
                normalize_mathml_for_markdown(doc, body);
            }
            let html = doc.inner_html(body).trim().to_owned();
            let target = reference_node(doc, node);
            add_ref(doc, target, Identity::List(body), html, &mut groups, &mut notes);
            if sources.named_list_refs.contains_key(&node)
                && let Some(&index) = groups.get(&Identity::List(body))
            {
                notes[index].source_anchor = doc.get_attr(body, "id").map(str::to_owned);
            }
            if groups.contains_key(&Identity::List(body)) && !doc.is_removed(body) {
                doc.remove(body);
            }
        }
    }
    notes
}

#[derive(Default)]
pub(crate) struct NoteOutput {
    pub(crate) bodies: FxHashSet<NodeId>,
    pub(crate) collision_section: Option<NodeId>,
}

pub(crate) fn finish(doc: &mut Document, content: NodeId, notes: Vec<Note>, legacy_list: Option<NodeId>) -> NoteOutput {
    if notes.is_empty() {
        return NoteOutput::default();
    }
    let mut used = FxHashSet::default();
    for node in doc.query_selector_all_in_subtree(content, "[id]") {
        if let Some(number) = doc.get_attr(node, "id").and_then(|id| {
            id.strip_prefix("fn:").or_else(|| id.strip_prefix("fnref:"))
        }).and_then(|id| id.split('-').next()).and_then(|id| id.parse::<usize>().ok()) {
            used.insert(number);
        }
    }
    let mut number = used.iter().copied().max().unwrap_or(0).checked_add(1).unwrap_or(1);
    let mut definitions = String::new();
    for note in notes {
        let live: Vec<_> = note.references.into_iter().filter(|&reference| {
            !doc.is_removed(reference) && doc.contains(content, reference)
        }).collect();
        if live.is_empty() {
            continue;
        }
        while used.contains(&number) {
            number = number.checked_add(1).unwrap_or(1);
        }
        used.insert(number);
        // The original unique named anchor remains usable by ordinary links
        // in the extracted HTML, without promoting those links to citations.
        let alias = note.source_anchor.map(|id| format!(" id=\"{}\"", crate::content_utils::escape_html(&id))).unwrap_or_default();
        definitions.push_str(&format!(
            "<li id=\"fn:{number}\"><div class=\"defuddle-note-content\"{alias}>{}</div>", note.html
        ));
        for (index, reference) in live.into_iter().enumerate() {
            let id = if index == 0 { format!("fnref:{number}") }
                else { format!("fnref:{number}-{}", index + 1) };
            doc.replace_with_html(reference, &format!(
                "<sup id=\"{id}\"><a href=\"#fn:{number}\">{number}</a></sup>"
            ));
            definitions.push_str(&format!("<a class=\"footnote-backref\" title=\"return to article\" href=\"#{id}\">↩</a>"));
        }
        definitions.push_str("</li>");
        number = number.checked_add(1).unwrap_or(1);
    }
    if definitions.is_empty() {
        return NoteOutput::default();
    }
    // Reuse only the actual legacy-generated list, not an authored element
    // with a superficially matching ID and shape.
    let mut collision_section = None;
    let list = legacy_list.filter(|&list| {
        !doc.is_removed(list) && doc.contains(content, list)
    }).unwrap_or_else(|| {
        let collision = !doc.query_selector_all_in_subtree(content, "[id=\"footnotes\"]").is_empty();
        let attrs = if collision { [("class", "defuddle-explicit-footnotes")] }
            else { [("id", "footnotes")] };
        let section = doc.create_element(content, "div", &attrs);
        if collision { collision_section = Some(section); }
        doc.create_element(section, "ol", &[])
    });
    let before = doc.children(list).len();
    doc.append_html(list, &definitions);
    // Keep these explicit source bodies' whitespace for ordinary Markdown
    // conversion. Track actual new nodes rather than trusting authored classes.
    let bodies = doc.children(list)[before..].iter().filter_map(|&item| {
        doc.children(item).iter().copied().find(|&body| class(doc, body, "defuddle-note-content"))
    }).collect();
    NoteOutput { bodies, collision_section }
}
