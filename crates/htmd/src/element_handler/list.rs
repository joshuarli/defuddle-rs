use markup5ever_rcdom::NodeData;
use std::rc::Rc;

use crate::{
    Element,
    element_handler::{HandlerResult, Handlers, serialize_element},
    node_util::{get_node_tag_name, get_parent_node},
    options::{Options, TranslationMode},
    serialize_if_faithful,
    text_util::{concat_strings, indent_text_except_first_line, indent_text_except_first_line_with, join_blocks},
};

pub(super) fn list_handler(handlers: &dyn Handlers, element: Element) -> Option<HandlerResult> {
    // In faithful mode, ...
    if handlers.options().translation_mode == TranslationMode::Faithful {
        // ...make sure this element's attributes can be translated as markdown.
        let has_start = element
            .attrs
            .first()
            .is_some_and(|attr| &attr.name.local == "start");
        serialize_if_faithful!(handlers, element, if has_start { 1 } else { 0 });

        // ...all children must be translated as Markdown, and all children must
        // be li elements.
        if !element.markdown_translated
            || !element.node.children.borrow().iter().all(|node| {
                let tag_name = get_node_tag_name(node);
                // In addition to elements, there will be text nodes, generally
                // with whitespace; these should be ignored.
                tag_name == Some("li") || tag_name.is_none()
            })
        {
            return Some(HandlerResult {
                content: serialize_element(handlers, &element),
                markdown_translated: false,
            });
        }
    }
    let parent = get_parent_node(element.node);
    let parent_tag = parent.as_ref().and_then(get_node_tag_name);
    let is_parent_li = parent_tag == Some("li");

    let result = if element.tag == "ol" {
        let (content, translated) = get_ol_content(handlers, &element);
        HandlerResult {
            content,
            markdown_translated: translated,
        }
    } else {
        handlers.walk_children(element.node)
    };

    if handlers.options().translation_mode == TranslationMode::Faithful
        && !result.markdown_translated
    {
        return Some(HandlerResult {
            content: serialize_element(handlers, &element),
            markdown_translated: false,
        });
    }

    let trimmed = result.content.trim_matches(|ch| ch == '\n');
    if trimmed.is_empty() {
        return None;
    }

    if is_parent_li {
        Some(concat_strings!("\n", trimmed, "\n").into())
    } else if uses_tab_indentation(handlers.options()) && matches!(parent_tag, Some("ul" | "ol")) {
        // Invalid but common HTML puts the nested list directly in its parent.
        // Ordered parents add the actual preceding marker's indent below.
        let has_preceding_item = parent_tag == Some("ul")
            && parent.as_ref().is_some_and(|parent| {
                parent.children.borrow().iter()
                    .take_while(|sibling| !Rc::ptr_eq(sibling, element.node))
                    .any(|sibling| get_node_tag_name(sibling) == Some("li"))
            });
        let prefix = if has_preceding_item { "\t" } else { "" };
        let nested = indent_text_except_first_line_with(trimmed, prefix, true);
        Some(concat_strings!("\n", prefix, nested, "\n").into())
    } else {
        Some(concat_strings!("\n\n", trimmed, "\n\n").into())
    }
}

struct ListChildContent {
    text: String,
    is_li: bool,
    is_nested_list: bool,
}

fn get_ol_content(handlers: &dyn Handlers, element: &Element) -> (String, bool) {
    let mut buffer: Vec<ListChildContent> = Vec::new();
    let mut li_count = 0;
    let mut all_translated = true;

    let start_idx = element
        .attrs
        .iter()
        .find(|attr| &attr.name.local == "start")
        .map(|attr| attr.value.to_string().parse::<i32>().unwrap_or(1).max(1) as usize)
        .unwrap_or(1);

    for child in element.node.children.borrow().iter() {
        let Some(res) = handlers.handle(child) else {
            continue;
        };
        if !res.markdown_translated {
            all_translated = false;
        }

        if let NodeData::Element { ref name, .. } = child.data
            && &name.local == "li"
        {
            buffer.push(ListChildContent {
                text: res.content,
                is_li: true,
                is_nested_list: false,
            });
            li_count += 1;
        } else {
            buffer.push(ListChildContent {
                text: res.content,
                is_li: false,
                is_nested_list: matches!(get_node_tag_name(child), Some("ul" | "ol")),
            });
        }
    }

    // `start_idx` is one-based, not zero-based
    let highest_index = start_idx + li_count - 1;

    let mut curr_li_idx = start_idx - 1;

    let contents = buffer
        .into_iter()
        .map(|content| {
            if content.is_li {
                curr_li_idx += 1;
                add_ol_li_marker(
                    handlers.options(),
                    &content.text,
                    curr_li_idx,
                    highest_index,
                )
            } else if content.is_nested_list
                && uses_tab_indentation(handlers.options())
                && curr_li_idx >= start_idx
            {
                let prefix = tab_indent(curr_li_idx.to_string().len() + 1 + usize::from(handlers.options().ol_number_spacing));
                let text = content.text.trim_matches('\n');
                let nested = indent_text_except_first_line_with(text, &prefix, true);
                concat_strings!("\n", prefix, nested, "\n")
            } else {
                content.text
            }
        })
        .collect::<Vec<String>>();

    (join_blocks(&contents), all_translated)
}

// Add 1 before computing log10, then take the ceiling: it avoids log10(0) =
// Nan, and changes log10(10) = 1 into 2, log10(100) into 3, etc.
fn digits(num: usize) -> usize {
    if num == 0 {
        return 1;
    }
    ((num + 1) as f32).log10().ceil() as usize
}

fn add_ol_li_marker(
    options: &Options,
    content: &str,
    index: usize,
    highest_index: usize,
) -> String {
    let index_str = index.to_string();
    let spacing = if uses_tab_indentation(options) {
        // Pure output normalizes markers to one space; do not align different
        // digit widths with padding that would make continuation offsets wrong.
        " ".repeat(usize::from(options.ol_number_spacing))
    } else {
        " ".repeat(options.ol_number_spacing as usize + digits(highest_index) - index_str.len())
    };
    let content = content.trim_start_matches('\n');
    let content = indent_list_continuations(options, content, index_str.len() + 1 + spacing.len());
    concat_strings!("\n", index_str, ".", spacing, content)
}

fn uses_tab_indentation(options: &Options) -> bool {
    options.list_item_tab_indentation && options.translation_mode == TranslationMode::Pure
}

fn tab_indent(width: usize) -> String {
    // Keep all list prefixes on four-column stops even at mixed nesting depths.
    // At most three extra columns are legal in an item's Markdown continuation.
    "\t".repeat(width.div_ceil(4).max(1))
}

pub(super) fn indent_list_continuations(options: &Options, content: &str, width: usize) -> String {
    if uses_tab_indentation(options) {
        indent_text_except_first_line_with(content, &tab_indent(width), true)
    } else {
        indent_text_except_first_line(content, width, true)
    }
}

#[cfg(test)]
mod tests {
    use crate::element_handler::list::digits;

    #[test]
    fn tab_indentation_is_opt_in_and_does_not_change_faithful_mode() {
        use crate::{HtmlToMarkdown, options::{Options, TranslationMode}};
        let html = "<ul><li>Parent<ul><li>Child</li></ul></li></ul>";
        let default = HtmlToMarkdown::new().convert(html).unwrap();
        assert!(default.contains("\n    *   Child"), "{default}");
        assert!(!default.contains('\t'));
        let faithful = |tab| HtmlToMarkdown::builder().options(Options {
            translation_mode: TranslationMode::Faithful,
            list_item_tab_indentation: tab,
            ..Default::default()
        }).build().convert(html).unwrap();
        assert_eq!(faithful(false), faithful(true));
        assert!(!faithful(true).contains('\t'));
    }

    #[test]
    fn test_count_digits() {
        assert_eq!(1, digits(1));
        assert_eq!(1, digits(0));
        assert_eq!(2, digits(45));
        assert_eq!(3, digits(450));
    }
}
