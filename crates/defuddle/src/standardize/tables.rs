use crate::dom::{Document, NodeId};
use crate::extraction_selectors::BLOCK_LEVEL_ELEMENTS;
use rustc_hash::FxHashSet;

fn has_class(doc: &Document, node: NodeId, class: &str) -> bool {
    doc.get_attr(node, "class")
        .is_some_and(|value| value.split_whitespace().any(|token| token == class))
}

fn only_generator_attributes(doc: &Document, node: NodeId) -> bool {
    // Discard only wrappers/gutters carrying presentation attributes. A
    // title, accessible label, authored ID or other metadata is not gutter.
    doc.attr_names(node)
        .iter()
        .all(|name| matches!(name.as_str(), "class" | "style" | "tabindex"))
}

// Only discard formatting whitespace/comments when checking the generator's
// structure. Any other authored content makes the table ineligible.
fn element_children(doc: &Document, parent: NodeId) -> Option<Vec<NodeId>> {
    let mut elements = Vec::new();
    for &node in doc.children(parent) {
        if doc.is_element(node) {
            elements.push(node);
        } else if !doc.is_comment(node)
            && !doc.text_node_value(node).is_some_and(|text| text.trim().is_empty())
        {
            return None;
        }
    }
    Some(elements)
}

fn sole_child(doc: &Document, parent: NodeId, tag: &str) -> Option<NodeId> {
    match element_children(doc, parent)?.as_slice() {
        [node] if doc.tag_name_is(*node, tag) => Some(*node),
        _ => None,
    }
}

fn highlighted_code_source(doc: &Document, table: NodeId) -> Option<(String, String)> {
    // Explicitly marked code viewer: precisely one text-only source cell per
    // row. Never infer code from a table's textual content or numeric cells.
    let language = doc.get_attr(table, "data-language")?;
    if !doc.get_attr(table, "class").is_some_and(|value| {
        value.split_whitespace().eq(std::iter::once("highlight"))
    })
        || language.is_empty()
        || !language.bytes().all(|byte| byte.is_ascii_alphanumeric()
            || matches!(byte, b'_' | b'-' | b'+' | b'#' | b'.'))
        || !doc.attr_names(table).iter().all(|name| {
            matches!(name.as_str(), "class" | "data-language")
        })
    {
        return None;
    }
    let body = sole_child(doc, table, "tbody")?;
    // Unlike the later Chroma pass, this runs before hidden-content cleanup.
    // Do not erase any row/wrapper attribute (style and class can hide text).
    if !doc.attr_names(body).is_empty() {
        return None;
    }
    let rows = element_children(doc, body)?;
    let mut source = String::new();
    for row in rows {
        if !doc.tag_name_is(row, "tr") || !doc.attr_names(row).is_empty() {
            return None;
        }
        let cell = sole_child(doc, row, "td")?;
        if !doc.attr_names(cell).is_empty() {
            return None;
        }
        // Preserve decoded text exactly, including indentation, trailing
        // spaces, tabs, non-breaking spaces, and empty source lines. The
        // per-row newline is the only introduced byte; a cell carrying
        // nested authored markup or multiple lines is ambiguous.
        for &child in doc.children(cell) {
            let text = doc.text_node_value(child)?;
            if text.contains(['\r', '\n']) {
                return None;
            }
            source.push_str(text);
        }
        source.push('\n');
    }
    (!source.trim().is_empty()).then(|| (language.to_owned(), source))
}

/// This must run before generic prose cleanup, because a code-viewer table
/// does not yet have pre/code ancestry to protect literal source bytes.
pub(crate) fn unwrap_highlight_code_tables(doc: &mut Document, content: NodeId) -> (NodeId, FxHashSet<NodeId>) {
    let mut content_root = content;
    let mut generated_code = FxHashSet::default();
    for table in doc.query_selector_all_in_subtree(content, "table.highlight[data-language]") {
        let Some((language, source)) = highlighted_code_source(doc, table) else { continue };
        let Some(parent) = doc.parent(table) else { continue };
        // The selected content can itself be a table. Retain a container so
        // the normal article-inner-HTML Markdown path includes the pre tag.
        let replacement = if table == content {
            let wrapper = doc.create_element(parent, "div", &[]);
            content_root = wrapper;
            wrapper
        } else { parent };
        let pre = doc.create_element(replacement, "pre", &[]);
        let class = format!("language-{language}");
        let code = doc.create_element(pre, "code", &[("class", &class)]);
        doc.append_text(code, &source);
        generated_code.insert(code);
        doc.replace_with_node(table, if table == content { replacement } else { pre });
    }
    (content_root, generated_code)
}

fn chroma_pre_code(doc: &Document, cell: NodeId) -> Option<(NodeId, NodeId)> {
    if !doc.tag_name_is(cell, "td")
        || !has_class(doc, cell, "lntd")
        || !only_generator_attributes(doc, cell)
    {
        return None;
    }
    let pre = sole_child(doc, cell, "pre")?;
    if !has_class(doc, pre, "chroma") {
        return None;
    }
    Some((pre, sole_child(doc, pre, "code")?))
}

fn chroma_gutter_count(doc: &Document, code: NodeId) -> Option<usize> {
    let spans = element_children(doc, code)?;
    let mut previous: Option<usize> = None;
    for &span in &spans {
        if !doc.tag_name_is(span, "span")
            || !has_class(doc, span, "lnt")
            || !only_generator_attributes(doc, span)
            || doc
                .children(span)
                .iter()
                .any(|&node| !doc.is_text(node) && !doc.is_comment(node))
        {
            return None;
        }
        let text = doc.text_content(span);
        let digits = text.strip_suffix('\n')?.trim_matches([' ', '\t']);
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let number = digits.parse::<usize>().ok()?;
        if previous.is_some_and(|last| last.checked_add(1) != Some(number)) {
            return None;
        }
        previous = Some(number);
    }
    (!spans.is_empty()).then_some(spans.len())
}

fn chroma_code_pre(doc: &Document, table: NodeId) -> Option<NodeId> {
    // Hugo/Chroma's line-number table is one row with precisely two pre/code
    // columns under .chroma. Do not guess based on a numeric data column.
    if !doc
        .parent(table)
        .is_some_and(|parent| doc.closest(parent, ".chroma").is_some())
        || !only_generator_attributes(doc, table)
    {
        return None;
    }
    let row = sole_child(doc, table, "tr").or_else(|| {
        sole_child(doc, table, "tbody")
            .filter(|&body| only_generator_attributes(doc, body))
            .and_then(|body| sole_child(doc, body, "tr"))
    })?;
    if !only_generator_attributes(doc, row) {
        return None;
    }
    let cells = element_children(doc, row)?;
    let [gutter, source] = cells.as_slice() else { return None };
    let (gutter_pre, numbers) = chroma_pre_code(doc, *gutter)?;
    if !only_generator_attributes(doc, gutter_pre)
        || !only_generator_attributes(doc, numbers)
    {
        return None;
    }
    let (pre, code) = chroma_pre_code(doc, *source)?;
    let lines = element_children(doc, code)?;
    if lines.is_empty()
        || lines.iter().any(|&line| {
            !doc.tag_name_is(line, "span")
                || !has_class(doc, line, "line")
                || !doc.text_content(line).strip_suffix('\n')
                    .is_some_and(|body| !body.contains('\n'))
        })
    {
        return None;
    }
    let source_text = doc.text_content(code);
    if source_text.trim().is_empty()
        || lines.len() != source_text.lines().count()
        || chroma_gutter_count(doc, numbers)? != source_text.lines().count()
        || doc
            .query_selector_all_in_subtree(code, "*")
            .iter()
            .any(|&node| node != code && !doc.tag_name_is(node, "span"))
    {
        return None;
    }
    Some(pre)
}

pub(crate) fn unwrap_chroma_line_number_tables(doc: &mut Document, content_id: NodeId) {
    for table in doc.query_selector_all_in_subtree(content_id, "table.lntable") {
        if let Some(pre) = chroma_code_pre(doc, table) {
            // Reuse the original pre/code node, including language, highlighted
            // spans, indentation and line breaks; only discard verified gutter.
            doc.replace_with_node(table, pre);
        }
    }
}

pub(crate) fn normalize_data_tables(doc: &mut Document, content_id: NodeId) {
    for table_id in doc.query_selector_all_in_subtree(content_id, "table") {
        if !doc.query_selector_all_in_subtree(table_id, "th").is_empty() {
            continue;
        }
        let rows = doc.query_selector_all_in_subtree(table_id, "tr");
        let Some(first_row) = rows.first().copied() else {
            continue;
        };
        for cell in doc.children(first_row).to_vec() {
            if doc.is_element(cell) && doc.tag_name(cell).eq_ignore_ascii_case("td") {
                doc.set_tag_name(cell, "th");
            }
        }
    }
}

pub(crate) fn unwrap_layout_tables(doc: &mut Document, content_id: NodeId) {
    let mut tables = doc.query_selector_all_in_subtree(content_id, "table");
    if doc.is_element(content_id) && doc.tag_name(content_id).eq_ignore_ascii_case("table") {
        tables.insert(0, content_id);
    }
    for table_id in tables {
        let has_structural = doc.query_selector_all_in_subtree(table_id, "thead,tfoot,th,caption");
        if !has_structural.is_empty() {
            continue;
        }
        let all_cells = doc.query_selector_all_in_subtree(table_id, "td");
        let non_empty: Vec<NodeId> = all_cells
            .into_iter()
            .filter(|&cid| !doc.text_content(cid).trim().is_empty())
            .collect();
        if non_empty.len() != 1 {
            continue;
        }
        let cell = non_empty[0];
        let inner = doc.inner_html(cell);
        if !inner.trim().is_empty() {
            doc.replace_with_html(table_id, &inner);
            continue;
        }
        let cell_children: Vec<NodeId> = doc
            .children(cell)
            .to_vec()
            .into_iter()
            .filter(|&cid| doc.is_element(cid) && !doc.text_content(cid).trim().is_empty())
            .collect();
        if cell_children.len() == 1 {
            let child = cell_children[0];
            let child_tag = doc.tag_name(child);
            if BLOCK_LEVEL_ELEMENTS
                .iter()
                .any(|tag| child_tag.eq_ignore_ascii_case(tag))
            {
                doc.replace_with_node(table_id, child);
            }
        } else if cell_children.len() > 1 {
            // Multiple block children in the cell: flatten the layout table,
            // replacing it with the cell's inner HTML.
            let inner = doc.inner_html(cell);
            doc.replace_with_html(table_id, &inner);
        }
    }
}
