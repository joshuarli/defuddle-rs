use crate::dom::{Document, NodeId};
use rustc_hash::{FxHashMap, FxHashSet};

const LAZY_SOURCES: &[&str] = &["data-src", "data-original", "data-lazy-src", "data-original-src"];
const LAZY_SETS: &[&str] = &["data-srcset", "data-lazy-srcset"];
const LAZY_LOADER: &str = "data-image-loader";

pub(crate) fn localize_images(
    doc: &mut Document,
    content_id: NodeId,
    paths: &FxHashMap<String, String>,
) {
    let from_srcset = |set: &str| {
        let saved: Vec<_> = set
            .split(',')
            .map(str::trim)
            .filter(|item| item.split_whitespace().next().is_some_and(|url| paths.contains_key(url)))
            .collect();
        get_best_src_url(&saved.join(", "))
            .or_else(|| saved.first()?.split_whitespace().next().map(str::to_owned))
            .and_then(|url| paths.get(&url))
    };
    for id in doc.query_selector_all_in_subtree(content_id, "img") {
        let local = doc.get_attr(id, "srcset").and_then(from_srcset)
            .or_else(|| doc.get_attr(id, "src").and_then(|src| paths.get(src.trim())))
            .or_else(|| {
                let picture = doc.closest(id, "picture")?;
                doc.query_selector_all_in_subtree(picture, "source").into_iter()
                    .find_map(|source| doc.get_attr(source, "srcset").and_then(from_srcset))
            })
            .or_else(|| LAZY_SETS.iter().find_map(|attr| doc.get_attr(id, attr).and_then(from_srcset)))
            .or_else(|| {
                LAZY_SOURCES.iter().chain([&LAZY_LOADER]).find_map(|attr| {
                    doc.get_attr(id, attr).and_then(|src| paths.get(src.trim()))
                })
            });
        if let Some(path) = local {
            doc.set_attr(id, "src", path);
            clear_image_alternates(doc, id);
        } else {
            doc.remove(id);
        }
    }
    for id in doc.query_selector_all_in_subtree(content_id, "picture source") {
        doc.remove(id);
    }
    for id in doc.query_selector_all_in_subtree(content_id, "picture") {
        clear_image_alternates(doc, id);
        doc.remove_attr(id, "src");
    }
}

fn clear_image_alternates(doc: &mut Document, id: NodeId) {
    for attr in LAZY_SOURCES.iter().chain(LAZY_SETS).copied()
        .chain([LAZY_LOADER, "srcset", "lowsrc", "dynsrc", "background", "style"])
    {
        doc.remove_attr(id, attr);
    }
}

pub(crate) fn recover_noscript_images(doc: &mut Document, content_id: NodeId) {
    let noscripts = doc.query_selector_all_in_subtree(content_id, "noscript");
    for ns_id in noscripts {
        let imgs = doc.query_selector_all_in_subtree(ns_id, "img");
        if imgs.is_empty() {
            let raw = crate::content_utils::decode_html_entities(&doc.inner_html(ns_id));
            let parsed = Document::parse(&raw);
            let Some(img_id) = parsed.query_selector_all("img").first().copied() else {
                continue;
            };
            let src = parsed.get_attr(img_id, "src").unwrap_or("");
            if src.is_empty() || src.starts_with("data:") {
                continue;
            }
            let alt = parsed.get_attr(img_id, "alt").unwrap_or("");
            let has_caption = doc.closest(ns_id, "figure").is_some_and(|figure| {
                !doc.query_selector_all_in_subtree(figure, "figcaption")
                    .is_empty()
            });
            let caption = if !has_caption && !alt.is_empty() {
                format!("<p>{}</p>", crate::content_utils::escape_html(alt))
            } else {
                String::new()
            };
            doc.replace_with_html(
                ns_id,
                &format!(
                    r#"<img src="{}" alt="{}">{}"#,
                    crate::content_utils::escape_html(src),
                    crate::content_utils::escape_html(alt),
                    caption
                ),
            );
            continue;
        }
        let ns_img = imgs[0];
        let ns_src = doc.get_attr(ns_img, "src").unwrap_or("").to_string();
        let ns_alt = doc.get_attr(ns_img, "alt").unwrap_or("").to_string();
        if ns_src.is_empty() || ns_src.starts_with("data:") {
            continue;
        }
        let parent = doc.parent(ns_id);
        if let Some(pid) = parent {
            let siblings = doc.children(pid).to_vec();
            for sib in siblings {
                if sib == ns_id || !doc.is_element(sib) {
                    continue;
                }
                if !doc.tag_name_is(sib, "img") {
                    for img_id in doc.query_selector_all_in_subtree(sib, "img") {
                        replace_if_placeholder(doc, img_id, &ns_src, &ns_alt);
                    }
                    continue;
                }
                replace_if_placeholder(doc, sib, &ns_src, &ns_alt);
            }
            let has_caption = doc.closest(ns_id, "figure").is_some_and(|figure| {
                !doc.query_selector_all_in_subtree(figure, "figcaption")
                    .is_empty()
            });
            if !has_caption && !ns_alt.is_empty() {
                doc.append_html(
                    pid,
                    &format!("<p>{}</p>", crate::content_utils::escape_html(&ns_alt)),
                );
            }
        }
        doc.remove(ns_id);
    }
}

pub(crate) fn replace_if_placeholder(
    doc: &mut Document,
    img_id: NodeId,
    new_src: &str,
    new_alt: &str,
) {
    let src = doc.get_attr(img_id, "src").unwrap_or("");
    let is_placeholder = src.is_empty() || src.starts_with("data:image/");
    if !is_placeholder {
        return;
    }
    doc.set_attr(img_id, "src", new_src);
    if !new_alt.is_empty() {
        doc.set_attr(img_id, "alt", new_alt);
    }
    doc.remove_attr(img_id, "data-nimg");
}

pub(crate) fn recover_lazy_images(
    doc: &mut Document,
    content_id: NodeId,
    local_images: Option<&FxHashMap<String, String>>,
) {
    let imgs = doc.query_selector_all_in_subtree(content_id, "img");
    for id in imgs {
        for attr in LAZY_SOURCES {
            if let Some(source) = doc.get_attr(id, attr).map(str::trim).map(str::to_owned)
                && !source.is_empty()
                && !crate::sanitize::is_dangerous_url(&source)
                && local_images.is_none_or(|paths| paths.contains_key(&source))
            {
                doc.set_attr(id, "src", &source);
                break;
            }
        }

        for attr in LAZY_SETS {
            if let Some(srcset) = doc.get_attr(id, attr).map(str::trim).map(str::to_owned)
                && !srcset.is_empty()
                && srcset
                    .split(',')
                    .filter_map(|candidate| candidate.split_whitespace().next())
                    .all(|url| !crate::sanitize::is_dangerous_url(url))
                && local_images.is_none_or(|paths| srcset.split(',')
                    .filter_map(|candidate| candidate.split_whitespace().next())
                    .any(|url| paths.contains_key(url)))
            {
                doc.set_attr(id, "srcset", &srcset);
            }
        }

        let src = doc.get_attr(id, "src").unwrap_or("").to_string();
        if (src.is_empty() || src.starts_with("data:image/"))
            && let Some(loader) = doc
                .get_attr(id, LAZY_LOADER)
                .map(str::trim)
                .map(str::to_owned)
            && !loader.is_empty()
            && !crate::sanitize::is_dangerous_url(&loader)
            && local_images.is_none_or(|paths| paths.contains_key(&loader))
        {
            doc.set_attr(id, "src", &loader);
        }
        for attr in LAZY_SOURCES.iter().chain(LAZY_SETS).chain([&LAZY_LOADER]) {
            doc.remove_attr(id, attr);
        }

        if doc
            .get_attr(id, "src")
            .is_none_or(|s| s.starts_with("data:"))
            && let Some(pid) = doc.parent(id)
            && doc.tag_name(pid).eq_ignore_ascii_case("picture")
        {
            for &source_id in &doc.query_selector_all_in_subtree(pid, "source") {
                let srcset = doc
                    .get_attr(source_id, "srcSet")
                    .or_else(|| doc.get_attr(source_id, "srcset"))
                    .unwrap_or("");
                if !srcset.is_empty()
                    && let Some(best) = get_best_src_url(srcset)
                {
                    doc.set_attr(id, "src", &best);
                    break;
                }
            }
        }
    }
}

pub(crate) fn normalize_srcset_attributes(doc: &mut Document, content_id: NodeId) {
    let elements = doc.query_selector_all_in_subtree(content_id, "source,img");
    for id in elements {
        if let Some(srcset) = doc.get_attr(id, "srcSet") {
            let val = srcset.to_string();
            doc.remove_attr(id, "srcSet");
            doc.set_attr(id, "srcset", &val);
        }
    }
}

pub(crate) fn get_best_src_url(srcset: &str) -> Option<String> {
    if let Some(url) = crate::markdown::get_best_image_src(srcset) {
        return Some(url);
    }
    let mut best: Option<(f32, String)> = None;
    for candidate in srcset.split(',') {
        let mut parts = candidate.split_whitespace();
        let Some(url) = parts.next() else { continue };
        let Some(descriptor) = parts.next() else {
            continue;
        };
        let Some(density) = descriptor
            .strip_suffix('x')
            .and_then(|v| v.parse::<f32>().ok())
        else {
            continue;
        };
        if best.as_ref().is_none_or(|(current, _)| density > *current) {
            best = Some((density, url.to_string()));
        }
    }
    best.map(|(_, url)| url)
}

pub(crate) fn remove_base64_placeholder_images(doc: &mut Document, content_id: NodeId) {
    let lazy_attrs = [
        "data-src",
        "data-image-loader",
        "data-original-src",
        "data-original",
        "data-lazy-src",
    ];
    let imgs = doc.query_selector_all_in_subtree(content_id, "img");
    for id in imgs {
        let src = doc.get_attr(id, "src").unwrap_or("");
        if !src.starts_with("data:image/") {
            continue;
        }
        if src.len() > 10_000 {
            continue;
        }
        let alt = doc.get_attr(id, "alt").unwrap_or("");
        if src.starts_with("data:image/png")
            && alt.len() > 20
            && !crate::content_utils::contains_ascii_case_insensitive(alt, "placeholder")
            && !crate::content_utils::contains_ascii_case_insensitive(alt, "unresolvable")
        {
            continue;
        }
        // Don't remove if has a picture parent with sources
        let mut has_fallback = false;
        if let Some(pid) = doc.parent(id)
            && doc.tag_name(pid).eq_ignore_ascii_case("picture")
            && !doc.query_selector_all_in_subtree(pid, "source").is_empty()
        {
            has_fallback = true;
        }
        if has_fallback {
            continue;
        }
        let has_lazy = lazy_attrs.iter().any(|attr| {
            doc.get_attr(id, attr)
                .is_some_and(|v| !v.is_empty() && !v.starts_with("data:"))
        });
        if has_lazy {
            continue;
        }
        doc.remove(id);
    }
}

pub(crate) fn remove_empty_video_elements(doc: &mut Document, content_id: NodeId) {
    for id in doc.query_selector_all_in_subtree(content_id, "video") {
        let has_src = doc.get_attr(id, "src").is_some_and(|s| !s.is_empty());
        let has_source = !doc.query_selector_all_in_subtree(id, "source").is_empty();
        if !has_src && !has_source {
            doc.remove(id);
        }
    }
}

pub(crate) fn dedup_images(doc: &mut Document, content_id: NodeId) {
    for parent_id in doc.query_selector_all_in_subtree(content_id, "figure,div,p") {
        let imgs = if doc.tag_name_is(parent_id, "figure") {
            // A nested figure owns its images; don't merge different panels
            // merely because their outer gallery has a common caption.
            doc.query_selector_all_in_subtree(parent_id, "img").into_iter()
                .filter(|&id| doc.closest(id, "figure") == Some(parent_id))
                .collect::<Vec<_>>()
        } else if doc.closest(parent_id, "figure").is_none() {
            doc.children(parent_id).iter().copied()
                .filter(|&id| doc.tag_name_is(id, "img"))
                .collect()
        } else {
            continue;
        };
        if imgs.len() < 2 {
            continue;
        }
        let mut groups: FxHashMap<_, Vec<NodeId>> = FxHashMap::default();
        for img_id in imgs {
            if let Some(src) = image_source(doc, img_id) {
                groups.entry(image_identity(&src)).or_default().push(img_id);
            }
        }
        for group in groups.into_values() {
            if group.len() < 2 {
                continue;
            }
            let labels: FxHashSet<_> = group.iter()
                .map(|&id| image_label(doc, id))
                .filter(|label| !label.is_empty())
                .collect();
            if labels.len() <= 1 {
                merge_duplicate_images(doc, &group);
            } else {
                // Conflicting meaningful descriptions are not interchangeable.
                // An unlabeled image can't be assigned safely in this case.
                let mut by_label: FxHashMap<_, Vec<NodeId>> = FxHashMap::default();
                for id in group {
                    by_label.entry(image_label(doc, id)).or_default().push(id);
                }
                for same_label in by_label.into_values() {
                    merge_duplicate_images(doc, &same_label);
                }
            }
        }
    }
    lightbox_image_dedup(doc, content_id);
}

fn image_source(doc: &Document, id: NodeId) -> Option<String> {
    // A srcset-only image can still identify its asset, but don't guess
    // which is a copy when its fallback src and responsive source disagree.
    let usable = |src: &str| !src.is_empty() && !src.starts_with("data:");
    let fallback = doc.get_attr(id, "src").map(str::trim).filter(|src| usable(src));
    let selected = doc.get_attr(id, "srcset").and_then(get_best_src_url)
        .filter(|src| usable(src));
    match (fallback, selected) {
        (Some(src), Some(candidate)) if image_identity(src) != image_identity(&candidate) => None,
        (Some(src), _) => Some(src.to_owned()),
        (None, selected) => selected,
    }
}

fn image_label(doc: &Document, id: NodeId) -> String {
    let alt = doc.get_attr(id, "alt").unwrap_or("").trim();
    if is_generic_alt(alt) { String::new() } else { alt.to_owned() }
}

// Preserve the complete origin and directory, case, non-size query values
// (including a proxy's encoded target), and fragment. Only two explicit
// filename-size variants may ignore their extensions. A bare basename or
// identical alt label is not an asset identity.
fn image_identity(src: &str) -> (String, String, String, bool) {
    let (base, fragment) = src.split_once('#').unwrap_or((src, ""));
    let (path, query) = base.split_once('?').unwrap_or((base, ""));
    let filtered_query = query.split('&').filter(|part| {
        !part.split_once('=').is_some_and(|(name, value)| {
            matches!(name, "w" | "h" | "width" | "height" | "dpr")
                && !value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit())
        })
    }).collect::<Vec<_>>().join("&");
    let name = path.rsplit('/').next().unwrap_or("");
    if let Some((stem, extension)) = name.rsplit_once('.')
        && matches!(extension.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "avif")
    {
        let mut trimmed = stem;
        while let Some((prefix, suffix)) = trimmed.rsplit_once(['-', '_', '.', '@']) {
            if prefix.is_empty() || !is_size_suffix(suffix) { break; }
            trimmed = prefix;
        }
        if trimmed != stem {
            let prefix = &path[..path.len() - name.len()];
            return (format!("{prefix}{trimmed}"), filtered_query, fragment.to_owned(), true);
        }
    }
    (path.to_owned(), filtered_query, fragment.to_owned(), false)
}

fn is_size_suffix(word: &str) -> bool {
    if matches!(word, "large" | "medium" | "small" | "thumb" | "thumbnail" | "full" | "original" | "scaled") {
        return true;
    }
    let digits = |value: &str| !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    word.split_once('x').is_some_and(|(w, h)| digits(w) && (h.is_empty() || digits(h)))
        || word.strip_prefix(['w', 'h']).is_some_and(digits)
        || word.strip_suffix(['w', 'h']).is_some_and(digits)
}

fn image_link(doc: &Document, id: NodeId) -> Option<&str> {
    doc.closest(id, "a").and_then(|link| doc.get_attr(link, "href")).filter(|href| !href.is_empty())
}

fn image_rank(doc: &Document, id: NodeId) -> (bool, u8, u32, u8) {
    let tier = if doc.get_attr(id, "srcset").is_some_and(|value| !value.is_empty()) { 2 }
        else if doc.closest(id, "picture").is_some() { 1 } else { 0 };
    let src = doc.get_attr(id, "src").unwrap_or("");
    let width = src.split(['?', '&', '#']).filter_map(|part| {
        let (name, value) = part.split_once('=')?;
        matches!(name, "w" | "width").then(|| value.parse::<u32>().ok()).flatten()
    }).max().unwrap_or(0);
    let name = src.split(['?', '#']).next().unwrap_or("").rsplit('/').next().unwrap_or("");
    let size = name.split(['-', '_', '.']).map(|word| match word {
        "full" | "original" => 4, "large" => 3, "medium" | "scaled" => 2,
        "small" | "thumb" | "thumbnail" => 1, _ => 0,
    }).max().unwrap_or(0);
    (image_link(doc, id).is_some(), tier, width, size)
}

fn merge_duplicate_images(doc: &mut Document, group: &[NodeId]) {
    let Some((&first, others)) = group.split_first() else { return };
    if others.is_empty() { return; }
    // A common selected width can hide different responsive alternatives.
    // Keep separately declared srcsets unless their entire declaration
    // agrees; choosing a best URL does not establish equivalence.
    let responsive_sets: FxHashSet<_> = group.iter()
        .filter_map(|&id| doc.get_attr(id, "srcset").map(str::trim))
        .filter(|value| !value.is_empty())
        .collect();
    if responsive_sets.len() > 1 {
        return;
    }
    // A labeled exact-src repeat may be intentional. Distinct link
    // destinations are also authored content, not interchangeable copies.
    if doc.get_attr(first, "src").is_some_and(|src| !src.is_empty())
        && group.iter().all(|&id| !image_label(doc, id).is_empty()
            && doc.get_attr(id, "src") == doc.get_attr(first, "src"))
    {
        return;
    }
    let links: FxHashSet<_> = group.iter().filter_map(|&id| image_link(doc, id)).collect();
    if links.len() > 1 { return; }
    let mut best = first;
    for &candidate in others {
        let (winner, loser) = if image_rank(doc, candidate) > image_rank(doc, best) {
            (candidate, best)
        } else { (best, candidate) };
        if image_label(doc, winner).is_empty() {
            let alt = image_label(doc, loser);
            if !alt.is_empty() { doc.set_attr(winner, "alt", &alt); }
        }
        if doc.get_attr(winner, "src").is_none_or(|value| value.trim().is_empty())
            && let Some(src) = doc.get_attr(loser, "src").map(str::to_owned)
        {
            doc.set_attr(winner, "src", &src);
        }
        doc.remove(loser);
        best = winner;
    }
}

pub(crate) fn lightbox_image_dedup(doc: &mut Document, content_id: NodeId) {
    let all_imgs = doc.query_selector_all_in_subtree(content_id, "img");
    let mut linked_urls: FxHashSet<String> = FxHashSet::default();
    for &img_id in &all_imgs {
        if let Some(pid) = doc.parent(img_id)
            && doc.tag_name(pid).eq_ignore_ascii_case("a")
            && let Some(href) = doc.get_attr(pid, "href")
            && !href.is_empty()
            && !href.starts_with("javascript:")
        {
            linked_urls.insert(href.to_string());
        }
    }
    let mut to_remove: Vec<NodeId> = Vec::new();
    for &img_id in &all_imgs {
        let src = doc.get_attr(img_id, "src").unwrap_or("").to_string();
        if src.is_empty() || doc.closest(img_id, "a").is_some() {
            continue;
        }
        if linked_urls.contains(&src) {
            to_remove.push(img_id);
        }
    }
    for img_id in to_remove {
        doc.remove(img_id);
    }
}

pub(crate) fn is_generic_alt(alt: &str) -> bool {
    let trimmed = alt.trim();
    trimmed.is_empty()
        || trimmed.eq_ignore_ascii_case("image")
        || trimmed.eq_ignore_ascii_case("picture")
        || trimmed.eq_ignore_ascii_case("photo")
}

const MIN_DIMENSION: f64 = 33.0;

pub(crate) fn remove_small_images(doc: &mut Document, content_id: NodeId) {
    let elements: Vec<NodeId> = doc
        .query_selector_all_in_subtree(content_id, "img, svg")
        .into_iter()
        .filter(|&id| !doc.is_removed(id))
        .collect();

    for id in elements {
        if doc.is_removed(id) {
            continue;
        }

        let tag = doc.tag_name(id);
        let is_img = tag.eq_ignore_ascii_case("img");
        let is_svg = tag.eq_ignore_ascii_case("svg");

        if is_img {
            let src = doc.get_attr(id, "src").unwrap_or("");
            let has_alt_src = !doc.get_attr(id, "srcset").unwrap_or("").is_empty()
                || !doc.get_attr(id, "data-src").unwrap_or("").is_empty()
                || !doc.get_attr(id, "data-srcset").unwrap_or("").is_empty()
                || !doc.get_attr(id, "data-lazy-src").unwrap_or("").is_empty()
                || !doc.get_attr(id, "data-original").unwrap_or("").is_empty();

            if src.is_empty() && !has_alt_src {
                doc.remove(id);
                continue;
            }

            if !has_alt_src
                && !doc.closest(id, "picture").is_some()
                && src.starts_with("data:image/")
                && !src.starts_with("data:image/svg+xml")
            {
                let b64start = src.find(',').map(|i| i + 1).unwrap_or(src.len());
                let b64len = src.len() - b64start;
                if b64len < 133 {
                    doc.remove(id);
                    continue;
                }
            }
        }

        let attr_w: f64 = doc
            .get_attr(id, "width")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);
        let attr_h: f64 = doc
            .get_attr(id, "height")
            .and_then(|v| v.parse().ok())
            .unwrap_or(0.0);

        let style = doc.get_attr(id, "style").unwrap_or("");
        let mut style_w = 0.0;
        let mut style_h = 0.0;
        for part in style.split(';') {
            let trimmed = part.trim();
            if let Some(val) = trimmed
                .strip_prefix("width:")
                .or_else(|| trimmed.strip_prefix("width :"))
            {
                style_w = val
                    .trim()
                    .trim_end_matches("px")
                    .trim()
                    .parse()
                    .unwrap_or(0.0);
            }
            if let Some(val) = trimmed
                .strip_prefix("height:")
                .or_else(|| trimmed.strip_prefix("height :"))
            {
                style_h = val
                    .trim()
                    .trim_end_matches("px")
                    .trim()
                    .parse()
                    .unwrap_or(0.0);
            }
        }

        let mut viewbox_w = 0.0;
        let mut viewbox_h = 0.0;
        if is_svg && let Some(vb) = doc.get_attr(id, "viewBox") {
            let parts: Vec<&str> = vb.split(|c: char| c.is_whitespace() || c == ',').collect();
            if parts.len() == 4 {
                viewbox_w = parts[2].parse().unwrap_or(0.0);
                viewbox_h = parts[3].parse().unwrap_or(0.0);
            }
        }

        let mut url_w = 0.0;
        if is_img
            && attr_w == 0.0
            && attr_h == 0.0
            && style_w == 0.0
            && style_h == 0.0
            && let Some(srcset) = doc.get_attr(id, "srcset")
        {
            for part in srcset.split(',') {
                let trimmed = part.trim();
                if trimmed.ends_with("1x") {
                    let url_part = trimmed.rsplit_once(' ').map(|x| x.0).unwrap_or("");
                    for seg in url_part.split(['?', '&', '/']) {
                        if let Some(w) = seg
                            .strip_prefix("w=")
                            .or_else(|| seg.strip_prefix("width="))
                            .or_else(|| seg.strip_prefix("w:"))
                            .or_else(|| seg.strip_prefix("width:"))
                            .or_else(|| seg.strip_prefix("w_"))
                        {
                            url_w = w.trim().parse().unwrap_or(0.0);
                            if url_w > 0.0 {
                                break;
                            }
                        }
                    }
                    if url_w > 0.0 {
                        break;
                    }
                }
            }
        }

        let widths: Vec<f64> = [attr_w, style_w, viewbox_w, url_w]
            .into_iter()
            .filter(|&d| d > 0.0)
            .collect();
        let heights: Vec<f64> = [attr_h, style_h, viewbox_h]
            .into_iter()
            .filter(|&d| d > 0.0)
            .collect();

        if widths.is_empty() && heights.is_empty() {
            continue;
        }

        let effective_w = widths.iter().cloned().fold(f64::INFINITY, f64::min);
        let effective_h = heights.iter().cloned().fold(f64::INFINITY, f64::min);

        if effective_w >= MIN_DIMENSION && effective_h >= MIN_DIMENSION {
            continue;
        }

        doc.remove(id);
    }
}
