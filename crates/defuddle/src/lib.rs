//! # Defuddle
//!
//! A Rust library for extracting clean, readable content from HTML documents.
//! Defuddle identifies the main article content, strips clutter (ads, navigation,
//! sidebars), extracts metadata, and optionally converts the result to Markdown.
//!
//! This is a port of the [Defuddle](https://github.com/kepano/defuddle)
//! TypeScript library, targeting static HTML parity.
//!
//! ## Quick start
//!
//! ```rust
//! use defuddle::{DefuddleOptions, parse_html};
//!
//! let source_html = r#"
//! <html><head><meta property="og:title" content="Hello World"></head>
//! <body><article><h1>Hello World</h1><p>This is an article.</p></article></body>
//! </html>"#;
//!
//! let parsed_page = parse_html(source_html, DefuddleOptions {
//!     url: Some("https://example.com/article".into()),
//!     ..Default::default()
//! }).unwrap();
//!
//! assert_eq!(parsed_page.title, "Hello World");
//! assert_eq!(parsed_page.domain, "example.com");
//! ```
//!
//! ## Features
//!
//! - HTML parsing via `html5ever`
//! - CSS selector-based content extraction
//! - Metadata extraction (title, author, date, site, etc.)
//! - Schema.org JSON-LD support
//! - Dangerous element/attribute sanitization
//! - HTML-to-Markdown conversion via `htmd`
//! - No network, TLS, proxy, or async runtime dependencies
//!
//! ## Limitations
//!
//! This crate accepts supplied static HTML only; it does not fetch URLs,
//! execute JavaScript, inspect live browser layout, or access browser-only
//! shadow DOM.
// This snapshot is collected only during profiling; extraction still uses the
// mutable DOM.
#[allow(dead_code)]
mod analysis;
mod embeds;
mod extraction_selectors;

mod dom;

mod content_utils;
mod css_selector;
mod extractors;
mod footnotes;
mod markdown;
mod metadata;
mod pipeline;
mod prune;
mod sanitize;
mod schema;
mod scoring;
mod shadow_dom;
mod standardize;

use deser::Serialize;
use deser_value::{Map, Seq, Value};
use rustc_hash::FxHashMap;

pub use content_utils::is_absolute_url;
pub use extractors::adapter_names;

use dom::{Document, NodeId};
use metadata::Metadata;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DefuddleOptions {
    pub debug: bool,
    pub url: Option<String>,
    pub separate_markdown: bool,
    pub remove_exact_selectors: Option<bool>,
    pub remove_partial_selectors: Option<bool>,
    pub remove_iframes: bool,
    pub remove_hidden_elements: Option<bool>,
    pub remove_low_scoring: Option<bool>,
    pub remove_small_images: Option<bool>,
    pub standardize: Option<bool>,
    pub remove_content_patterns: Option<bool>,
    pub content_selector: Option<String>,
    pub extractor: Option<String>,
    pub profile: bool,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct MetaTag {
    pub name: Option<String>,
    pub property: Option<String>,
    pub content: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct DebugInfo {
    pub content_selector: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct DefuddleResult {
    pub content: String,
    pub content_markdown: Option<String>,
    pub title: String,
    pub description: String,
    pub domain: String,
    pub favicon: String,
    pub image: String,
    pub language: String,
    pub meta_tags: Vec<MetaTag>,
    pub parse_time: u64,
    pub published: String,
    pub author: String,
    pub site: String,
    pub schema_org_data: Value,
    pub extractor_type: Option<String>,
    pub debug: Option<DebugInfo>,
    pub variables: Option<Map>,
}

fn schema_org_value(items: &[Value]) -> Value {
    Value::from(items.iter().cloned().collect::<Seq>())
}

/// Timing data collected from one `parse_html()` pipeline execution.
///
/// Phase timings are measured by the same internal diagnostics used by the
/// optional `DEFUDDLE_PROFILE` report. The profiled entry point exposes them
/// to callers that need structured aggregation without parsing stderr.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParseProfile {
    pub phases: Vec<ParsePhaseTiming>,
    pub retry_count: usize,
    pub retry_nanos: u128,
    pub retry_word_counts: Vec<(usize, usize)>,
}

impl ParseProfile {
    /// Sum of the named phase timings, including phases from retries.
    pub fn total_nanos(&self) -> u128 {
        self.phases.iter().map(|phase| phase.elapsed_nanos).sum()
    }
}

/// Timing for one named extraction phase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsePhaseTiming {
    pub name: &'static str,
    pub elapsed_nanos: u128,
}

impl Default for DefuddleResult {
    fn default() -> Self {
        Self {
            content: String::new(),
            content_markdown: None,
            title: String::new(),
            description: String::new(),
            domain: String::new(),
            favicon: String::new(),
            image: String::new(),
            language: String::new(),
            meta_tags: Vec::new(),
            parse_time: 0,
            published: String::new(),
            author: String::new(),
            site: String::new(),
            schema_org_data: Value::from(Seq::new()),
            extractor_type: None,
            debug: None,
            variables: None,
        }
    }
}

struct GenericPipelineConfig<'a> {
    source_html: &'a str,
    metadata: &'a Metadata,
    meta_tags: &'a [MetaTag],
    schema_org_data: &'a [Value],
    page_url: &'a str,
    local_images: Option<&'a FxHashMap<String, String>>,
    remove_exact: bool,
    remove_partial: bool,
    remove_hidden: bool,
    remove_iframes: bool,
    remove_small_images: bool,
    remove_low_scoring: bool,
    remove_content_patterns: bool,
    do_standardize: bool,
    separate_markdown: bool,
    content_selector: Option<&'a str>,
    debug: bool,
    profile: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum DefuddleError {
    #[error("HTML parsing failed: {0}")]
    Parse(String),
}

pub fn parse_html(
    source_html: &str,
    defuddle_options: DefuddleOptions,
) -> Result<DefuddleResult, DefuddleError> {
    parse_html_internal(source_html, defuddle_options, None).map(|(result, _)| result)
}

/// Parse archived HTML using caller-provided local URLs for image sources.
/// Images with no mapped source are omitted from the article.
pub fn parse_html_with_local_images(
    source_html: &str,
    defuddle_options: DefuddleOptions,
    local_images: &FxHashMap<String, String>,
) -> Result<DefuddleResult, DefuddleError> {
    parse_html_internal(source_html, defuddle_options, Some(local_images)).map(|(result, _)| result)
}

/// Parse HTML and return structured timings for every measured pipeline phase.
///
/// The returned timings are collected during the same work as `parse_html()`.
/// Use this entry point for diagnostics and aggregation, not for normal
/// extraction when the profile is not needed.
pub fn parse_html_profiled(
    source_html: &str,
    defuddle_options: DefuddleOptions,
) -> Result<(DefuddleResult, ParseProfile), DefuddleError> {
    parse_html_internal(source_html, defuddle_options, None).map(|(result, diagnostics)| {
        (
            result,
            ParseProfile {
                phases: diagnostics
                    .phases
                    .into_iter()
                    .map(|phase| ParsePhaseTiming {
                        name: phase.name,
                        elapsed_nanos: phase.elapsed_nanos,
                    })
                    .collect(),
                retry_count: diagnostics.retry_count,
                retry_nanos: diagnostics.retry_nanos,
                retry_word_counts: diagnostics.retry_word_counts,
            },
        )
    })
}

/// Parse source HTML and apply structural normalization that must happen
/// identically on every parse of the same page, including scoring retries.
fn parse_source_html(source_html: &str) -> Document {
    let mut doc = Document::parse(source_html);
    for selector in ["script#onefile-loader", "script#onefile-metadata", "#onefile-banner"] {
        for id in doc.query_selector_all(selector) {
            doc.remove(id);
        }
    }
    shadow_dom::flatten_declarative_shadow_roots(&mut doc);
    doc
}

fn parse_html_internal(
    source_html: &str,
    defuddle_options: DefuddleOptions,
    local_images: Option<&FxHashMap<String, String>>,
) -> Result<(DefuddleResult, pipeline::Diagnostics), DefuddleError> {
    let mut diagnostics = pipeline::Diagnostics::default();
    let mut doc = diagnostics.measure("parsing", || parse_source_html(source_html));
    let is_simple_redirect = pipeline::is_simple_redirect_document(&doc);
    let prune_registry = prune::build_registry();
    let pruned = diagnostics.measure("prune", || prune_registry.run(&mut doc));

    let page_url = defuddle_options.url.as_deref().unwrap_or("");
    let schema_org_data = diagnostics.measure("schema", || schema::extract_schema_org_data(&doc));
    let meta_tags_raw = diagnostics.measure("metadata", || schema::collect_meta_tags(&doc));

    let meta_tags: Vec<MetaTag> = meta_tags_raw
        .iter()
        .map(|(name, property, content)| MetaTag {
            name: name.clone(),
            property: property.clone(),
            content: content.clone(),
        })
        .collect();

    let metadata = diagnostics.measure("metadata", || {
        metadata::extract_metadata(&doc, &schema_org_data, &meta_tags_raw, page_url)
    });

    let debug = defuddle_options.debug;
    let separate_markdown = defuddle_options.separate_markdown;
    let remove_exact = defuddle_options.remove_exact_selectors.unwrap_or(true);
    let remove_partial = defuddle_options.remove_partial_selectors.unwrap_or(true);
    let remove_hidden = defuddle_options.remove_hidden_elements.unwrap_or(true);
    let remove_iframes = defuddle_options.remove_iframes;
    let remove_small_images = defuddle_options.remove_small_images.unwrap_or(true);
    let do_standardize = defuddle_options.standardize.unwrap_or(true);
    let content_selector = defuddle_options.content_selector.as_deref();

    if remove_iframes {
        sanitize::remove_iframes(&mut doc);
    }

    let mut context = pipeline::ExtractionContext {
        source_html,
        doc,
        metadata: &metadata,
        meta_tags: &meta_tags,
        schema_org_data: &schema_org_data,
        page_url,
        defuddle_options: &defuddle_options,
        diagnostics,
        is_simple_redirect,
    };

    if let Some((name, adapter)) =
        extractors::find_site_adapter(&context, defuddle_options.extractor.as_deref())
    {
        adapter.prepare(&mut context);
        let (extraction, elapsed_nanos) = pipeline::timed(|| adapter.extract(&mut context));
        context.diagnostics.phases.push(pipeline::PhaseTiming {
            name: "site extraction",
            elapsed_nanos,
        });
        drop(std::mem::replace(&mut context.doc, Document::empty()));
        let mut parsed_page = site_result(extraction, name, &mut context, local_images);
        context.diagnostics.report_if_requested();
        if defuddle_options.profile {
            parsed_page.parse_time = context.diagnostics.total_nanos() as u64 / 1_000_000;
        }
        return Ok((parsed_page, context.diagnostics));
    }

    let config = GenericPipelineConfig {
        source_html,
        metadata: &metadata,
        meta_tags: &meta_tags,
        schema_org_data: &schema_org_data,
        page_url,
        local_images,
        remove_exact,
        remove_partial,
        remove_hidden,
        remove_iframes,
        remove_small_images,
        remove_low_scoring: defuddle_options.remove_low_scoring.unwrap_or(true),
        remove_content_patterns: defuddle_options.remove_content_patterns.unwrap_or(true),
        do_standardize,
        separate_markdown,
        content_selector,
        debug,
        profile: defuddle_options.profile,
    };
    let context = pipeline::ExtractionContext {
        source_html,
        doc: context.doc,
        metadata: config.metadata,
        meta_tags: config.meta_tags,
        schema_org_data: config.schema_org_data,
        page_url: config.page_url,
        defuddle_options: &defuddle_options,
        diagnostics: context.diagnostics,
        is_simple_redirect: context.is_simple_redirect,
    };
    let (parsed_page, diagnostics) =
        parse_internal(context, pruned.then_some(&prune_registry), local_images);
    Ok((parsed_page, diagnostics))
}

fn site_result(
    mut extraction: extractors::SiteExtraction,
    extractor_type: &str,
    context: &mut pipeline::ExtractionContext<'_>,
    local_images: Option<&FxHashMap<String, String>>,
) -> DefuddleResult {
    sanitize::strip_unsafe_elements(&mut extraction.extracted_content.document);
    standardize::resolve_urls(
        &mut extraction.extracted_content.document,
        extraction.extracted_content.root,
        context.page_url,
        local_images.is_some(),
    );
    standardize::standardize_extractor_output(
        &mut extraction.extracted_content.document,
        extraction.extracted_content.root,
        context.defuddle_options.debug,
    );
    if let Some(images) = local_images {
        standardize::localize_images(
            &mut extraction.extracted_content.document,
            extraction.extracted_content.root,
            images,
        );
    }
    let mut variables = extraction.variables;
    let content_html = extraction.extracted_content.html();
    let content_markdown = context.defuddle_options.separate_markdown.then(|| {
        markdown::normalize_origin_links(&markdown::html_to_markdown_with_diagnostics(
            &content_html,
            &mut context.diagnostics,
        ))
    });
    let schema_org_data = schema_org_value(context.schema_org_data);

    DefuddleResult {
        content: content_html,
        content_markdown,
        title: variables
            .remove("title")
            .unwrap_or_else(|| context.metadata.title.clone()),
        description: variables
            .remove("description")
            .unwrap_or_else(|| context.metadata.description.clone()),
        domain: context.metadata.domain.clone(),
        favicon: context.metadata.favicon.clone(),
        image: context.metadata.image.clone(),
        language: context.metadata.language.clone(),
        meta_tags: context.meta_tags.to_vec(),
        published: variables
            .remove("published")
            .unwrap_or_else(|| context.metadata.published.clone()),
        author: variables
            .remove("author")
            .unwrap_or_else(|| context.metadata.author.clone()),
        site: variables
            .remove("site")
            .unwrap_or_else(|| context.metadata.site.clone()),
        schema_org_data,
        extractor_type: Some(extractor_type.to_string()),
        variables: if variables.is_empty() {
            None
        } else {
            let mut entries: Vec<_> = variables.into_iter().collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Some(entries.into_iter().collect::<Map>())
        },
        ..Default::default()
    }
}

/// Run the standard pipeline with a low-word-count retry loop.
///
/// When the initial extraction yields fewer than 200 words, we retry once with
/// `remove_partial` disabled. If still below 50 words we retry again with both
/// `remove_partial` and `remove_hidden` disabled. Each retry re-parses the
/// original HTML — this is simpler than cloning a mutated `Document` and
/// re-running only the affected pipeline steps, and re-parsing is cheap enough
/// for the short HTML documents that reach this path.
fn parse_internal(
    mut context: pipeline::ExtractionContext<'_>,
    retry_prune: Option<&prune::Registry>,
    local_images: Option<&FxHashMap<String, String>>,
) -> (DefuddleResult, pipeline::Diagnostics) {
    let mut config = GenericPipelineConfig {
        source_html: context.source_html,
        metadata: context.metadata,
        meta_tags: context.meta_tags,
        schema_org_data: context.schema_org_data,
        page_url: context.page_url,
        local_images,
        remove_exact: context
            .defuddle_options
            .remove_exact_selectors
            .unwrap_or(true),
        remove_partial: context
            .defuddle_options
            .remove_partial_selectors
            .unwrap_or(true),
        remove_hidden: context
            .defuddle_options
            .remove_hidden_elements
            .unwrap_or(true),
        remove_iframes: context.defuddle_options.remove_iframes,
        remove_small_images: context.defuddle_options.remove_small_images.unwrap_or(true),
        remove_low_scoring: context.defuddle_options.remove_low_scoring.unwrap_or(true),
        remove_content_patterns: context
            .defuddle_options
            .remove_content_patterns
            .unwrap_or(true),
        do_standardize: context.defuddle_options.standardize.unwrap_or(true),
        separate_markdown: context.defuddle_options.separate_markdown,
        content_selector: context.defuddle_options.content_selector.as_deref(),
        debug: context.defuddle_options.debug,
        profile: context.defuddle_options.profile,
    };
    let doc = std::mem::replace(&mut context.doc, Document::empty());
    let mut parsed_page = parse_internal_once(doc, &config, &mut context.diagnostics);

    let mut word_count = pipeline::count_html_words(&parsed_page.content);
    let retry = |config: &GenericPipelineConfig<'_>, diagnostics: &mut pipeline::Diagnostics| {
        let mut doc = parse_source_html(config.source_html);
        if let Some(registry) = retry_prune {
            registry.run(&mut doc);
        }
        parse_internal_once(doc, config, diagnostics)
    };

    if word_count < 200 && !context.is_simple_redirect {
        config.remove_partial = false;
        context.diagnostics.retry_count += 1;
        let (retry_parsed_page, retry_nanos) =
            pipeline::timed(|| retry(&config, &mut context.diagnostics));
        context.diagnostics.retry_nanos += retry_nanos;
        let retry_word_count = pipeline::count_html_words(&retry_parsed_page.content);
        context
            .diagnostics
            .retry_word_counts
            .push((word_count, retry_word_count));
        if retry_word_count > word_count {
            parsed_page = retry_parsed_page;
            word_count = retry_word_count;
        }
    }

    if word_count < 50 && !context.is_simple_redirect {
        config.remove_hidden = false;
        context.diagnostics.retry_count += 1;
        let (retry_parsed_page, retry_nanos) =
            pipeline::timed(|| retry(&config, &mut context.diagnostics));
        context.diagnostics.retry_nanos += retry_nanos;
        let retry_word_count = pipeline::count_html_words(&retry_parsed_page.content);
        context
            .diagnostics
            .retry_word_counts
            .push((word_count, retry_word_count));
        if retry_word_count > word_count {
            parsed_page = retry_parsed_page;
        }
    }

    if context.defuddle_options.profile {
        parsed_page.parse_time = context.diagnostics.total_nanos() as u64 / 1_000_000;
    }
    context.diagnostics.report_if_requested();
    (parsed_page, context.diagnostics)
}

fn parse_internal_once(
    mut doc: Document,
    config: &GenericPipelineConfig<'_>,
    diagnostics: &mut pipeline::Diagnostics,
) -> DefuddleResult {
    let main_content = diagnostics.measure("main content", || {
        pipeline::extract_content(&mut doc, config.content_selector, config.debug)
    });
    let body_ids = doc.query_selector_all("body");
    let content_id = main_content.or_else(|| body_ids.first().copied());

    if config.profile
        && let Some(content_id) = content_id {
            let snapshot = diagnostics.measure("analysis snapshot", || {
                analysis::AnalysisSnapshot::from_subtree(&doc, content_id)
            });
            let overlay = diagnostics.measure("analysis overlay", || snapshot.overlay());
            std::hint::black_box((snapshot.node_count(), overlay.checkpoint()));
        }

    // Convert Bootstrap alerts and Hugo admonitions to callout format
    // BEFORE remove_by_selector strips .alert elements
    diagnostics.measure("callout conversion", || {
        standardize::convert_alert_elements(&mut doc)
    });

    let (content_id, generated_code) = match (content_id, config.do_standardize) {
        (Some(content), true) => {
            let (content, generated) = diagnostics.measure("highlight code tables", || {
                standardize::unwrap_highlight_code_tables(&mut doc, content)
            });
            (Some(content), generated)
        }
        _ => (content_id, rustc_hash::FxHashSet::default()),
    };

    // Preserve only recognized, referenced note sources until standardization.
    let protected_notes = content_id.filter(|_| config.do_standardize)
        .map(|content| footnotes::retain_note_sources(&doc, content))
        .unwrap_or_default();

    // Then apply removals
    if config.remove_exact || config.remove_partial {
        diagnostics.measure("selector removal", || {
            if let Some(content) = content_id {
                pipeline::remove_by_selector_protected(
                    &mut doc,
                    config.remove_exact,
                    config.remove_partial,
                    content,
                    &protected_notes.retained,
                );
            } else {
                pipeline::remove_by_selector(&mut doc, config.remove_exact, config.remove_partial);
            }
        });
    }

    let retained_hidden_notes = if config.remove_hidden {
        diagnostics.measure("hidden removal", || {
            pipeline::remove_hidden_elements(
                &mut doc,
                &protected_notes.retained,
            )
        })
    } else {
        Vec::new()
    };

    if let Some(content) = content_id {
        // Remove low-scoring blocks based on link density
        if config.remove_low_scoring {
            diagnostics.measure("generic scoring", || {
                pipeline::score_and_remove(&mut doc, content, &protected_notes.retained)
            });
        }

        // Remove common boilerplate patterns
        if config.remove_content_patterns {
            diagnostics.measure("content patterns", || {
                pipeline::remove_content_patterns(&mut doc, content)
            });
        }

        // Remove metadata blocks adjacent to the first heading
        diagnostics.measure("metadata blocks", || {
            pipeline::remove_metadata_blocks(&mut doc, content)
        });
        diagnostics.measure("author sibling", || {
            pipeline::remove_author_sibling(&mut doc, content, &config.metadata.author)
        });

        if config.remove_small_images {
            diagnostics.measure("small images", || {
                standardize::remove_small_images(&mut doc, content)
            });
        }

        // Resolve relative URLs before standardization
        diagnostics.measure("resolve urls", || {
            standardize::resolve_urls(&mut doc, content, config.page_url, config.local_images.is_some())
        });

        let note_output = if config.do_standardize {
            diagnostics.measure("standardize", || {
                let note_output = standardize::standardize_content(&mut doc, content, &config.metadata.title, config.local_images, &protected_notes, &generated_code);
                standardize::resolve_urls(&mut doc, content, config.page_url, config.local_images.is_some());
                note_output
            })
        } else {
            footnotes::NoteOutput::default()
        };

        // Recognized hidden note wrappers were retained only for the note
        // collector; anything it did not consume remains hidden and is removed.
        for id in retained_hidden_notes {
            if !doc.is_removed(id) {
                doc.remove(id);
            }
        }

        if let Some(images) = config.local_images {
            standardize::localize_images(&mut doc, content, images);
        }
        if config.remove_iframes {
            diagnostics.measure("iframe removal", || sanitize::remove_iframes(&mut doc));
        }
        diagnostics.measure("sanitize", || sanitize::strip_unsafe_elements(&mut doc));

        let extracted_html = diagnostics.measure("html serialize", || doc.outer_html(content));
        let debug_content_selector =
            config.debug.then(|| element_selector(&doc, content));
        let md = if config.separate_markdown {
            let markdown_raw = markdown::content_to_markdown_mut_with_diagnostics(
                &mut doc,
                content,
                Some(extracted_html.as_str()),
                &note_output,
                config.do_standardize,
                diagnostics,
            );
            let markdown = markdown::normalize_origin_links(&markdown_raw);
            Some(markdown)
        } else {
            None
        };
        let word_count = pipeline::count_html_words(&extracted_html);

        let debug_info = debug_content_selector.map(|content_selector| DebugInfo {
            content_selector,
        });

        let schema_val = schema_org_value(config.schema_org_data);

        // Schema text fallback: if schema.org has significantly longer text
        let content_md = if word_count < 50 {
            let mut best_md = md;
            for item in config.schema_org_data {
                if let Some(text) =
                    crate::schema::object_value(item, "text").and_then(crate::schema::as_str)
                {
                    let schema_words = text.split_whitespace().count();
                    if (schema_words as f64) > (word_count as f64) * 1.5 {
                        let safe_text = sanitize::sanitize_html_fragment(text, config.local_images);
                        best_md = Some(markdown::html_to_markdown(&safe_text));
                        break;
                    }
                }
            }
            best_md
        } else {
            md
        };

        DefuddleResult {
            content: extracted_html,
            content_markdown: content_md,
            title: config.metadata.title.clone(),
            description: config.metadata.description.clone(),
            domain: config.metadata.domain.clone(),
            favicon: config.metadata.favicon.clone(),
            image: config.metadata.image.clone(),
            language: config.metadata.language.clone(),
            meta_tags: config.meta_tags.to_vec(),
            published: config.metadata.published.clone(),
            author: config.metadata.author.clone(),
            site: config.metadata.site.clone(),
            schema_org_data: schema_val,
            debug: debug_info,
            ..<DefuddleResult as Default>::default()
        }
    } else {
        let schema_val = schema_org_value(config.schema_org_data);

        DefuddleResult {
            title: config.metadata.title.clone(),
            description: config.metadata.description.clone(),
            domain: config.metadata.domain.clone(),
            favicon: config.metadata.favicon.clone(),
            image: config.metadata.image.clone(),
            language: config.metadata.language.clone(),
            meta_tags: config.meta_tags.to_vec(),
            published: config.metadata.published.clone(),
            author: config.metadata.author.clone(),
            site: config.metadata.site.clone(),
            schema_org_data: schema_val,
            ..<DefuddleResult as Default>::default()
        }
    }
}

fn element_selector(doc: &Document, node: NodeId) -> String {
    let mut parts = Vec::new();
    let mut current = Some(node);
    while let Some(id) = current {
        let tag = doc.tag_name(id).to_string();
        let mut sel = tag;
        if let Some(id_val) = doc.get_attr(id, "id") {
            sel.push('#');
            sel.push_str(id_val);
        } else if let Some(class) = doc.get_attr(id, "class") {
            let safe: Vec<&str> = class
                .split_whitespace()
                .filter(|c| !c.contains([':', '[', ']', '(', ')', '>', '~', '+', ',']))
                .collect();
            if !safe.is_empty() {
                sel.push('.');
                sel.push_str(&safe.join("."));
            }
        }
        parts.push(sel);
        current = doc.parent(id);
    }
    parts.reverse();
    parts.join(" > ")
}
