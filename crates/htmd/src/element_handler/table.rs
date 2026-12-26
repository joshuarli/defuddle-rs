use crate::element_handler::element_util::serialize_element;
use crate::element_handler::{Element, HandlerResult, Handlers};
use crate::node_util::{get_node_children, get_node_tag_name, get_parent_node};
use crate::options::TranslationMode;
use crate::serialize_if_faithful;
use crate::text_util::{TrimDocumentWhitespace, concat_strings};
use markup5ever_rcdom::NodeData;
use std::rc::Rc;

/// Handler for table elements.
///
/// Converts HTML tables to Markdown tables using the pipe syntax:
/// ```text
/// | Header1 | Header2 |
/// | ------- | ------- |
/// | Cell1   | Cell2   |
/// ```
pub(crate) fn table_handler(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
    serialize_if_faithful!(handlers, element, 0);
    if handlers.options().translation_mode == TranslationMode::Pure
        && (!has_explicit_headers(element.node) || is_inside_table_cell(element.node))
    {
        return handlers.fallback(element);
    }

    // All child table elements must be markdown translated to markdown
    // translate the table in faithful mode.
    // We track markdown translation status manually because we iterate children
    let mut all_children_translated = true;

    // We only need content if we fail to parse the table structure
    // But for now, let's just grab it lazily if needed?
    // Actually, the original code used content.trim().is_empty() check.
    // Let's try to parse first.

    // Extract table rows
    let mut captions: Vec<String> = Vec::new();
    let mut headers: Vec<String> = Vec::new();
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut has_thead = false;

    // Extract rows and headers from the table structure
    if let NodeData::Element { .. } = &element.node.data {
        for child in get_node_children(element.node) {
            if let NodeData::Element { name, .. } = &child.data {
                let tag_name = &*name.local;

                match tag_name {
                    "caption" => {
                        if let Some(res) = handlers.handle(&child) {
                            captions.push(res.content.trim_document_whitespace().to_string());
                        }
                    }
                    "thead" => {
                        let tr = child
                            .children
                            .borrow()
                            .iter()
                            .find(|it| get_node_tag_name(it).is_some_and(|tag| tag == "tr"))
                            .cloned();

                        let row_node = match tr {
                            Some(tr) => tr,
                            None => child,
                        };

                        has_thead = true;
                        let (cells, translated) = extract_row_cells(handlers, &row_node, "th");
                        headers = cells;
                        all_children_translated &= translated;
                        if headers.is_empty() {
                            let (cells, translated) = extract_row_cells(handlers, &row_node, "td");
                            headers = cells;
                            all_children_translated &= translated;
                        }
                    }
                    "tbody" | "tfoot" => {
                        for row_node in get_node_children(&child) {
                            if let NodeData::Element { name, .. } = &row_node.data
                                && &*name.local == "tr"
                            {
                                // If no thead is found, use the first th row as header
                                if !has_thead && headers.is_empty() {
                                    let (cells, translated) =
                                        extract_row_cells(handlers, &row_node, "th");
                                    headers = cells;
                                    all_children_translated &= translated;
                                    has_thead = !headers.is_empty();

                                    if has_thead {
                                        continue;
                                    }
                                }

                                let (row_cells, translated) =
                                    extract_row_cells(handlers, &row_node, "td");
                                all_children_translated &= translated;
                                if !row_cells.is_empty() {
                                    rows.push(row_cells);
                                }
                            }
                        }
                    }
                    "tr" => {
                        // If no thead is found, use the first row as headers
                        if !has_thead && headers.is_empty() {
                            let (cells, translated) = extract_row_cells(handlers, &child, "th");
                            headers = cells;
                            all_children_translated &= translated;
                            if headers.is_empty() {
                                let (cells, translated) = extract_row_cells(handlers, &child, "td");
                                if !cells.is_empty() {
                                    headers = cells;
                                    all_children_translated &= translated;
                                }
                            }
                            has_thead = !headers.is_empty();
                        } else {
                            let (row_cells, translated) = extract_row_cells(handlers, &child, "td");
                            all_children_translated &= translated;
                            if !row_cells.is_empty() {
                                rows.push(row_cells);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    if handlers.options().translation_mode == TranslationMode::Faithful && !all_children_translated
    {
        return Some(HandlerResult {
            content: serialize_element(handlers, &element),
            markdown_translated: false,
        });
    }

    // If we didn't find any rows or cells, just return the content as-is
    if rows.is_empty() && headers.is_empty() {
        let content = handlers.walk_children(element.node).content;
        let content = content.trim_matches('\n');
        if content.is_empty() {
            return None;
        }
        return Some(concat_strings!("\n\n", content, "\n\n").into());
    }

    // Determine the number of columns by finding the max column count
    let num_columns = headers
        .len()
        .max(rows.iter().map(|row| row.len()).max().unwrap_or(0));

    if num_columns == 0 {
        let content = handlers.walk_children(element.node).content;
        let content = content.trim_matches('\n');
        if content.is_empty() {
            return None;
        }
        return Some(concat_strings!("\n\n", content, "\n\n").into());
    }

    // Build the Markdown table
    let mut table_md = String::from("\n\n");

    let preserve_breaks = handlers.options().translation_mode == TranslationMode::Pure;
    let mut has_caption = false;
    for caption in captions {
        if !caption.is_empty() || !preserve_breaks {
            table_md.push_str(&format!("{caption}\n"));
            has_caption = true;
        }
    }
    if preserve_breaks && has_caption {
        // A caption is a separate Markdown paragraph, not the first table row.
        table_md.push('\n');
    }

    let col_widths = compute_column_widths(&headers, &rows, num_columns);

    if !headers.is_empty() {
        table_md.push_str(&format_row_padded(&headers, num_columns, &col_widths, preserve_breaks));
        table_md.push_str(&format_separator_padded(num_columns, &col_widths));
    }
    for row in rows {
        table_md.push_str(&format_row_padded(&row, num_columns, &col_widths, preserve_breaks));
    }

    table_md.push('\n');
    Some(table_md.into())
}

fn has_explicit_headers(node: &Rc<markup5ever_rcdom::Node>) -> bool {
    fn visit(node: &Rc<markup5ever_rcdom::Node>, is_root: bool) -> bool {
        for child in get_node_children(node) {
            if let NodeData::Element { name, .. } = &child.data {
                let tag_name = &*name.local;
                if !is_root && tag_name == "table" {
                    continue;
                }
                if matches!(tag_name, "th" | "thead") {
                    return true;
                }
            }

            if visit(&child, false) {
                return true;
            }
        }

        false
    }

    visit(node, true)
}

fn is_inside_table_cell(node: &Rc<markup5ever_rcdom::Node>) -> bool {
    let mut current = get_parent_node(node);

    while let Some(parent) = current {
        if get_node_tag_name(&parent).is_some_and(|tag| matches!(tag, "td" | "th")) {
            return true;
        }
        current = get_parent_node(&parent);
    }

    false
}

/// Extract cells from a row node
fn extract_row_cells(
    handlers: &dyn Handlers,
    row_node: &Rc<markup5ever_rcdom::Node>,
    cell_tag: &str,
) -> (Vec<String>, bool) {
    let mut cells = Vec::new();
    let mut all_translated = true;

    for cell_node in get_node_children(row_node) {
        if let NodeData::Element { name, .. } = &cell_node.data
            && &*name.local == cell_tag
        {
            let Some(res) = handlers.handle(&cell_node) else {
                continue;
            };
            if !res.markdown_translated {
                all_translated = false;
            }
            let cell_content = res.content.trim_document_whitespace().to_string();
            cells.push(cell_content);
        }
    }

    (cells, all_translated)
}

/// Normalize cell content for Markdown table representation
fn normalize_cell_content(content: &str, preserve_breaks: bool) -> String {
    let content = if preserve_breaks && content.contains('\n') {
        let flattened = collapse_cell_code_and_math(content);
        flattened.lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("<br>")
    } else {
        content.replace('\n', " ").replace('\r', "")
    };
    let content = content.replace('|', "&#124;");
    content.trim_document_whitespace().to_string()
}

// Code fences and math remain a single line inside a Markdown table.
// Inline math requires a non-whitespace opening/closing neighbor and a
// closing dollar not followed by a digit; e.g. "$10\nChildren $5" is not math.
fn collapse_cell_code_and_math(content: &str) -> String {
    let mut output = String::with_capacity(content.len());
    let mut rest = content;
    while let Some(start) = rest.find(['`', '$']) {
        output.push_str(&rest[..start]);
        rest = &rest[start..];
        let end = if let Some(inner) = rest.strip_prefix("```") {
            inner.find("```").map(|end| end + 6)
        } else if let Some(inner) = rest.strip_prefix("$$") {
            inner.find("$$").map(|end| end + 4)
        } else if let Some(inner) = rest.strip_prefix('$') {
            inner.find('$').filter(|&end| {
                end > 0
                    && inner[..end].chars().next().is_some_and(|ch| !ch.is_whitespace())
                    && inner[..end].chars().next_back().is_some_and(|ch| !ch.is_whitespace())
                    && !inner[end + 1..].chars().next().is_some_and(|ch| ch.is_ascii_digit())
            }).map(|end| end + 2)
        } else {
            None
        };
        if let Some(end) = end {
            let segment = &rest[..end];
            if segment.contains('\n') {
                let mut lines = segment.split('\n').peekable();
                if let Some(first) = lines.next() {
                    output.push_str(first.trim_end());
                }
                while let Some(line) = lines.next() {
                    output.push(' ');
                    if lines.peek().is_none() {
                        output.push_str(line.trim_start());
                    } else {
                        output.push_str(line.trim());
                    }
                }
            } else {
                output.push_str(segment);
            }
            rest = &rest[end..];
        } else {
            output.push_str(&rest[..1]);
            rest = &rest[1..];
        }
    }
    output.push_str(rest);
    output
}

fn format_row_padded(
    row: &[String],
    num_columns: usize,
    col_widths: &[usize],
    preserve_breaks: bool,
) -> String {
    let mut line = String::from("|");
    for (i, col_width) in col_widths.iter().enumerate().take(num_columns) {
        let cell = row
            .get(i)
            .map(|s| normalize_cell_content(s, preserve_breaks))
            .unwrap_or_default();
        let pad = col_width.saturating_sub(cell.chars().count());
        line.push_str(&concat_strings!(" ", cell, " ".repeat(pad), " |"));
    }
    line.push('\n');
    line
}

fn format_separator_padded(num_columns: usize, col_widths: &[usize]) -> String {
    let mut line = String::from("|");
    for (_, col_width) in col_widths.iter().enumerate().take(num_columns) {
        line.push_str(&concat_strings!(" ", "-".repeat(*col_width), " |"));
    }
    line.push('\n');
    line
}

fn compute_column_widths(
    headers: &[String],
    rows: &[Vec<String>],
    num_columns: usize,
) -> Vec<usize> {
    let mut widths = vec![0; num_columns];
    for (i, header) in headers.iter().enumerate() {
        widths[i] = header.chars().count();
    }
    for row in rows {
        for (i, cell) in row.iter().enumerate().take(num_columns) {
            let len = cell.chars().count();
            if len > widths[i] {
                widths[i] = len;
            }
        }
    }
    widths
}

#[cfg(test)]
mod tests {
    use super::normalize_cell_content;

    #[test]
    fn pure_table_cell_retains_breaks_except_code_and_math() {
        assert_eq!(
            normalize_cell_content("First\n\nSecond\nAdults $10\nChildren $5", true),
            "First<br>Second<br>Adults $10<br>Children $5"
        );
        assert_eq!(
            normalize_cell_content("```\nFCO\nCIA\n```\n$$a\nb$$\n$x\ny$", true),
            "``` FCO CIA ```<br>$$a b$$<br>$x y$"
        );
        assert_eq!(
            normalize_cell_content("A\nB", false),
            "A B"
        );
    }
}
