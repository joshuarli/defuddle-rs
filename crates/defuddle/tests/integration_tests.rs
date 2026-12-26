#[test]
fn parse_html_profiled_reports_pipeline_phases() {
    let html = "<article><h1>Profiled article</h1><p>This paragraph contains enough text to exercise the extraction and Markdown pipeline.</p></article>";
    let (result, profile) = defuddle::parse_html_profiled(
        html,
        defuddle::DefuddleOptions {
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("profiled parse succeeds");

    assert!(result.content_markdown.is_some());
    assert!(profile.total_nanos() > 0);
    assert!(profile.phases.iter().any(|phase| phase.name == "parsing"));
    assert!(
        profile
            .phases
            .iter()
            .any(|phase| phase.name == "markdown convert")
    );
}

#[test]
fn short_article_retries_preserve_document_pruning() {
    let html = "<html><body><article><p>Short article text.</p><div><hr></div><p>For More news and commentary visit our publication every day.</p><p>Subscribe to receive every new article and more special reports.</p></article></body></html>";
    let (result, profile) =
        defuddle::parse_html_profiled(html, defuddle::DefuddleOptions::default())
            .expect("profiled parse succeeds");

    assert_eq!(profile.retry_count, 2);
    assert_eq!(result.content, "<article><p>Short article text.</p></article>");
}

#[test]
fn simple_redirect_documents_skip_retries_without_changing_output() {
    let html = r#"<html><head><title>Coenzymes and cofactors</title><meta http-equiv="refresh" content="0;URL='./Enzyme#Cofactors_and_coenzymes'"></head><body><a href="./Enzyme#Cofactors_and_coenzymes">Coenzymes and cofactors</a></body></html>"#;
    let (result, profile) = defuddle::parse_html_profiled(
        html,
        defuddle::DefuddleOptions {
            separate_markdown: true,
            url: Some("https://en.wikipedia.org/wiki/Coenzymes_and_cofactors".into()),
            ..Default::default()
        },
    )
    .expect("redirect parse succeeds");

    assert_eq!(profile.retry_count, 0);
    assert_eq!(
        result.content_markdown.as_deref(),
        Some(
            "[Coenzymes and cofactors](https://en.wikipedia.org/wiki/Enzyme#Cofactors_and_coenzymes)"
        )
    );
}


#[test]
fn relative_article_links_preserve_origin_path_and_suffix() {
    let html = r#"<article><p>Read <a href="../notes//index?next=/x/../y#section">notes</a>, <a href="../../../../manual">the manual</a>, and <a href="./">this section</a>.</p></article>"#;
    let (result, _) = defuddle::parse_html_profiled(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.org:8443/docs/start/page?next=/a/b#intro".into()),
            separate_markdown: true,
            content_selector: Some("article".into()),
            ..Default::default()
        },
    ).expect("article parses");

    let markdown = result.content_markdown.as_deref().unwrap();
    for (text, url) in [
        ("notes", "https://example.org:8443/docs/notes//index?next=/x/../y#section"),
        ("the manual", "https://example.org:8443/manual"),
        ("this section", "https://example.org:8443/docs/start/"),
    ] {
        assert!(result.content.contains(&format!("href=\"{url}\"")), "{}", result.content);
        assert!(markdown.contains(&format!("[{text}]({url})")), "{markdown}");
    }
}

#[test]
fn archive_redirect_shortcut_requires_a_single_nonempty_body_link() {
    let refresh = r#"<meta http-equiv="ReFrEsH" content="0;url=/target">"#;
    let link = r#"<a href="/target">Archived page</a>"#;
    let cases = [
        (refresh.to_owned(), format!(" \n{link}\n "), 0),
        (String::new(), link.to_owned(), 2),
        (format!("{refresh}{refresh}"), link.to_owned(), 2),
        (refresh.to_owned(), format!("{link}{link}"), 2),
        (
            refresh.to_owned(),
            r#"<a href="/target">Archived page<svg><a href="/alternate">Alternate</a></svg></a>"#.to_owned(),
            2,
        ),
        (refresh.to_owned(), format!("<div>{link}</div>"), 2),
        (refresh.to_owned(), format!("Archive text {link}"), 2),
        (refresh.to_owned(), r#"<a href="/target"> </a>"#.to_owned(), 2),
        (refresh.to_owned(), "Archive text".to_owned(), 2),
    ];
    for (head, body, retries) in cases {
        let html = format!("<html><head>{head}</head><body>{body}</body></html>");
        let (_, profile) = defuddle::parse_html_profiled(&html, defuddle::DefuddleOptions::default())
            .expect("archive fixture parses");
        assert_eq!(profile.retry_count, retries, "{html}");
    }
}

#[test]
fn preserves_video_elements_that_use_source_children() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Video With Source</title></head>
<body>
<article>
<h1>Video With Source</h1>
<p>This article includes a real video element.</p>
<video controls poster="https://example.com/poster.jpg">
    <source src="https://example.com/video.mp4" type="video/mp4">
</video>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com/video-with-source".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    let content = result.content.to_lowercase();
    assert!(
        content.contains("<video"),
        "video element should be preserved"
    );
    assert!(
        content.contains("<source"),
        "source element should be preserved"
    );
    assert!(
        content.contains("video.mp4"),
        "video URL should be preserved"
    );
}

#[test]
fn onefile_injected_nodes_are_ignored() {
    let html = r#"<html><head><script id="onefile-metadata" type="application/json">{}</script></head><body><div id="onefile-banner">Missing files</div><script id="onefile-loader">window._preloads = {body_html: "<p>Injected</p>"};</script><article><p>Real article text survives the injected viewer.</p></article></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.substack.com/p/article".into()),
            content_selector: Some("article".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");
    assert!(result.content.contains("Real article text survives"), "{}", result.content);
    assert!(!result.content.contains("loaderNoise"), "{}", result.content);
    assert!(!result.content.contains("Missing files"), "{}", result.content);
}

#[test]
fn gmail_adapter_selects_without_page_url() {
    let html = r#"<html><head><title>Fallback - account@example.com - Gmail</title></head><body><div class="adn ads"><span class="gD" name="Alex Rivera" email="alex@example.com">Alex Rivera</span><div class="a3s"><p>Hello Jane.</p></div></div></body></html>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions::default())
        .expect("Gmail extraction succeeds");
    assert_eq!(result.extractor_type.as_deref(), Some("gmail"));
    assert!(result.content.contains("Hello Jane."));
}

#[test]
fn substack_adapter_ignores_empty_article_markup() {
    let html = r#"<html><head><title>Comments - A post</title></head><body><div class="body markup"><p>xoxo</p></div><article><p>Comment thread text stays available.</p></article></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.substack.com/p/post".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");
    assert_ne!(result.extractor_type.as_deref(), Some("substack"));
    assert!(result.content.contains("Comment thread text stays"), "{}", result.content);
}

#[test]
fn substack_adapter_ignores_pages_without_article_markup() {
    let html = r#"<html><head><title>Comments - A post</title></head><body><article><p>Comment thread text stays available.</p></article></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.substack.com/p/post".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");
    assert_ne!(result.extractor_type.as_deref(), Some("substack"));
    assert!(result.content.contains("Comment thread text stays"), "{}", result.content);
}

#[test]
fn gmail_dom_match_requires_a_gmail_title() {
    let html = r#"<html><head><title>Medium article</title></head><body><div class="adn ads"><div class="a3s"><p>Article prose.</p></div></div></body></html>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions::default())
        .expect("parse succeeds");
    assert_ne!(result.extractor_type.as_deref(), Some("gmail"));
    assert!(result.content.contains("Article prose."), "{}", result.content);
}

#[test]
fn scoring_keeps_prose_blocks_with_many_links() {
    let mut paragraphs = String::new();
    for index in 1..=4 {
        paragraphs.push_str(&format!(
            "<p>Paragraph {index} explains the craft in detail. The makers describe how they select materials, shape each piece by hand, and finish the surface with care. Their notes record the exact temperature and timing for every step, because small changes alter the result.</p>"
        ));
    }
    let mut links = String::new();
    for index in 1..=40 {
        links.push_str(&format!("<a href=\"/related/{index}\">Related {index}</a> "));
    }
    let html = format!(
        "<html><body><article><p>Intro.</p><div class=\"text\">{paragraphs}{links}<p>navigation</p></div></article></body></html>"
    );
    let result = defuddle::parse_html(
        &html,
        defuddle::DefuddleOptions {
            content_selector: Some("article".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");
    assert!(
        result.content.contains("Paragraph 4 explains the craft in detail."),
        "{}",
        result.content
    );
}

#[test]
fn markdown_emits_footnote_definitions_with_dash_ids() {
    let html = r#"<html><body><article><p>Text with a footnote.</p><div id="footnotes"><ol><li id="fn-1">Definition one.</li></ol></div></article></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            separate_markdown: true,
            content_selector: Some("article".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");
    let markdown = result.content_markdown.expect("markdown output");
    assert!(markdown.contains("[^1]: Definition one."), "{markdown}");
}

#[test]
fn promotes_explicit_lazy_image_sources_with_fixed_precedence() {
    let html = r#"<html><body><article><p>This article has enough text to keep its image in extracted content.</p><img src="/preview" data-lazy-src="/third" data-original="/second" data-src="/first" resource="/wrong.jpg"><img src="data:image/svg+xml,%3Csvg/%3E" data-image-loader="/photo"><img src="/preview" srcset="/preview 1x" data-lazy-srcset="/photo 1x, /large 2x"><img src="/safe.jpg" data-src="javascript:alert(1)"></article></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com/article".into()),
            content_selector: Some("article".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.content.contains("src=\"https://example.com/first\""));
    assert!(result.content.contains("src=\"https://example.com/photo\""));
    assert!(
        result
            .content
            .contains("srcset=\"https://example.com/photo 1x, /large 2x\""),
        "{}",
        result.content
    );
    assert!(result.content.contains("src=\"https://example.com/safe.jpg\""));
    assert!(!result.content.contains("wrong.jpg"));
    assert!(!result.content.contains("data-image-loader"));
}

#[test]
fn keeps_screen_reader_content_and_removes_link_annotations() {
    let html = r#"<html><body><article><p>Article text with a <a href="https://example.com">useful link<span class="sr-only"> (opens in a new tab)</span></a>.</p><p class="visually-hidden">A description for screen reader users.</p></article></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com/article".into()),
            content_selector: Some("article".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.content.contains("A description for screen reader users."));
    assert!(
        !result.content.contains("opens in a new tab"),
        "{}",
        result.content
    );
}

#[test]
fn standardizes_callouts_without_code_block_rules() {
    let html = r#"<!DOCTYPE html>
<html><head><title>Callout test</title></head><body><article>
<p>This article contains enough ordinary prose for the extractor to select the article as its main content.</p>
<div class="alert alert-info"><h4 class="alert-heading">Important</h4><p>Read this carefully before continuing.</p></div>
</article></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            separate_markdown: true,
            url: Some("https://example.com/callout".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    let markdown = result.content_markdown.expect("markdown output");
    assert!(markdown.contains("> [!info] Important"));
    assert!(markdown.contains("> Read this carefully before continuing."));
}

#[test]
fn strips_style_inside_svg() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>SVG style leak</title></head>
<body>
<article>
<h1>SVG style leak</h1>
<p>Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.</p>
<svg viewBox="0 0 200 200" width="200" height="200">
<style>@import url("http://attacker.example/leak.css"); .x { fill: url("http://attacker.example/img.png"); }</style>
<circle class="x" cx="100" cy="100" r="80"/>
</svg>
<p>More content here.</p>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com/svg-style".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        !result.content.contains("@import"),
        "@import should be stripped"
    );
    assert!(
        !result.content.contains("attacker.example"),
        "attacker URL should be stripped"
    );
    assert!(
        !result.content.to_lowercase().contains("<style"),
        "style elements should be stripped"
    );
}

#[test]
fn markdown_true_converts_content() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test Page</title></head>
<body>
    <article>
        <h1>Test Article</h1>
        <p>This is a <strong>test</strong> paragraph.</p>
        <p>Another paragraph here.</p>
    </article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.content.contains("<p>"), "content should be HTML");
    assert!(
        result.content.contains("<strong>"),
        "content should contain strong"
    );

    let md = result.content_markdown.unwrap_or_default();
    assert!(!md.is_empty(), "markdown should not be empty");
    assert!(!md.contains("<p>"), "markdown should not contain HTML");
    assert!(md.contains("**test**"), "markdown should contain bold");
}

#[test]
fn without_markdown_options_no_markdown_conversion() {
    let html = r#"<html><head><title>Test</title></head><body><p>Test</p></body></html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            separate_markdown: false,
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.content.contains("<p>"), "content should be HTML");
    assert!(
        result.content_markdown.is_none(),
        "content_markdown should be None"
    );
}

#[test]
fn parse_does_not_mutate_input() {
    // Our parse_html takes &str, so the input is always immutable.
    // This test confirms that parsing a document yields valid content
    // without panicking.
    let html = r#"
<!DOCTYPE html>
<html>
<head><title>Live Page</title></head>
<body>
    <style id="page-style">.headline { color: red }</style>
    <article>
        <h1 class="headline">Real article headline</h1>
        <p>This is a normal article with enough words for the content scorer to
        extract it as the main content without falling back to anything. It keeps
        going with several sentences so the word count is comfortably high.</p>
        <p>A second paragraph adds more text so extraction succeeds on the first try.</p>
        <script>console.log('inline script')</script>
    </article>
</body>
</html>"#;

    let original = html.to_string();
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert_eq!(html, original, "input HTML must not be mutated");
    assert!(
        result.content.contains("second paragraph"),
        "content should be extracted"
    );
}

#[test]
fn debug_true_returns_debug_info() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body><article><h1>Title</h1><p>Content here.</p></article></body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            debug: true,
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.debug.is_some(), "debug should be present");
    let debug = result.debug.unwrap();
    assert!(
        !debug.content_selector.is_empty(),
        "content_selector should be set"
    );
}

#[test]
fn debug_false_does_not_include_debug_field() {
    let html = r#"<html><head><title>Test</title></head><body><p>Content.</p></body></html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            debug: false,
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.debug.is_none(), "debug should be None");
}

#[test]
fn content_selector_selects_specified_element() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
    <nav><a href="/">Home</a></nav>
    <main>
        <article><h1>Article</h1><p>Article content.</p></article>
    </main>
    <footer>Copyright</footer>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            content_selector: Some("article".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.content.contains("Article content."));
    assert!(!result.content.contains("Home"));
    assert!(!result.content.contains("Copyright"));
}

#[test]
fn content_selector_falls_back_to_auto_detection() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body><article><p>Some content here that should be found.</p></article></body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            content_selector: Some(".nonexistent-class-xyz".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        result.content.contains("Some content"),
        "should fall back to auto-detection"
    );
}

// Declarative shadow DOM (`<template shadowrootmode>`) is static HTML markup
// a browser attaches during parsing. This crate has no browser attaching it,
// so the content must be hoisted into the light DOM to be extracted at all,
// and any payload inside it must still go through normal sanitization.
#[test]
fn declarative_shadow_dom_content_is_hoisted_and_sanitized() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Declarative shadow DOM</title></head>
<body>
<article>
<h1>Declarative shadow DOM</h1>
<p>Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.</p>
<div>
<template shadowrootmode="open">
<p>Shadow body text worth keeping.</p>
<img src="x" onerror="alert(1)">
<script>alert(2)</script>
<a href="javascript:alert(3)">z</a>
</template>
</div>
<p>Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.</p>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com/dsd".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.content.contains("Shadow body text worth keeping."));
    assert!(!result.content.contains("<template"));
    assert!(!result.content.contains("onerror"));
    assert!(!result.content.to_lowercase().contains("<script"));
    assert!(!result.content.contains("javascript:"));
}

// A content_selector can name an unsafe element directly, making it the
// serialization root rather than a descendant reached by normal traversal.
#[test]
fn content_selector_naming_unsafe_element_yields_empty_content() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Unsafe root</title></head>
<body>
    <script id="payload">alert(1)</script>
    <template id="tpl"><img src="x" onerror="alert(2)"></template>
    <article><p>Lorem ipsum dolor sit amet consectetur adipiscing elit sed do eiusmod tempor incididunt ut labore.</p></article>
</body>
</html>"#;

    let script_root = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            content_selector: Some("#payload".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");
    assert_eq!(
        script_root.content, "",
        "a <script> named directly by content_selector must not be serialized"
    );

    let template_root = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            content_selector: Some("#tpl".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");
    assert_eq!(
        template_root.content, "",
        "a <template> named directly by content_selector must not be serialized"
    );
}

#[test]
fn remove_low_scoring_false_produces_more_content() {
    let html = r#"<!DOCTYPE html>
<html><head><title>Test</title></head>
<body><article><h1>Title</h1><p>Content that should be extracted normally.</p></article></body>
</html>"#;

    let defaults = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            ..Default::default()
        },
    )
    .expect("parse");

    let all_off = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            remove_low_scoring: Some(false),
            remove_hidden_elements: Some(false),
            remove_exact_selectors: Some(false),
            remove_partial_selectors: Some(false),
            ..Default::default()
        },
    )
    .expect("parse");

    assert!(
        all_off.content.len() >= defaults.content.len(),
        "all-off should produce >= content"
    );
}

#[test]
fn strips_script_tags_from_content() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<h1>Title</h1>
<p>Safe content.</p>
<script>alert('xss')</script>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            debug: true,
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        result.content.contains("Safe content"),
        "content should contain safe text"
    );
    assert!(
        !result.content.to_lowercase().contains("<script"),
        "script should be removed"
    );
    assert!(
        !result.content.contains("alert"),
        "script content should be removed"
    );
}

#[test]
fn strips_event_handlers() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<h1>Title</h1>
<p>Content.</p>
<img src="x.jpg" onerror="alert('xss')" onclick="steal()" onpointerenter="steal()">
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        !result.content.contains("onerror"),
        "onerror should be stripped"
    );
    assert!(
        !result.content.contains("onclick"),
        "onclick should be stripped"
    );
    assert!(
        !result.content.contains("onpointerenter"),
        "unlisted event handlers should be stripped"
    );
}

#[test]
fn strips_javascript_uris() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<p>Content.</p>
<a href="javascript:alert('xss')">click me</a>
<a href="  javascript:void(0)">spaced</a>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        !result.content.to_lowercase().contains("javascript:"),
        "javascript: URLs should be stripped"
    );
}

#[test]
fn strips_data_text_html_uris() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<p>Content.</p>
<img src="data:text/html,<script>alert(1)</script>">
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        !result.content.to_lowercase().contains("data:text/html"),
        "data:text/html should be stripped"
    );
}

#[test]
fn preserves_iframes_with_src() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<p>Content.</p>
<iframe src="https://www.youtube.com/embed/abc123"></iframe>
<iframe src="https://open.spotify.com/embed/track/xyz"></iframe>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            remove_hidden_elements: Some(false),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(result.content.contains("youtube.com/embed/abc123"));
    assert!(result.content.contains("spotify.com/embed/track/xyz"));
}

#[test]
fn removes_iframes_when_requested() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<p>Content.</p>
<iframe src="https://substack.com/channel-frame"></iframe>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            remove_iframes: true,
            remove_hidden_elements: Some(false),
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(!result.content.contains("substack.com/channel-frame"));
    assert!(
        !result
            .content_markdown
            .unwrap_or_default()
            .contains("substack.com/channel-frame")
    );
}

#[test]
fn strips_srcdoc_from_iframes() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<p>Content.</p>
<iframe srcdoc="<script>alert('xss')</script>"></iframe>
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        !result.content.contains("srcdoc"),
        "srcdoc should be stripped"
    );
    assert!(
        !result.content.contains("alert"),
        "script content should be stripped"
    );
}

#[test]
fn strips_object_and_embed_elements() {
    let html = r#"<!DOCTYPE html>
<html>
<head><title>Test</title></head>
<body>
<article>
<p>Content.</p>
<object data="https://evil.com/flash.swf"></object>
<embed src="https://evil.com/plugin">
</article>
</body>
</html>"#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com".into()),
            ..Default::default()
        },
    )
    .expect("parse succeeds");

    assert!(
        !result.content.to_lowercase().contains("<object"),
        "object should be stripped"
    );
    assert!(
        !result.content.to_lowercase().contains("<embed"),
        "embed should be stripped"
    );
    assert!(
        !result.content.contains("evil.com"),
        "evil URLs should be stripped"
    );
}

#[test]
fn hackernews_adapter_handles_listing_and_more_link() {
    let html = r#"
        <html><head><title>Hacker News</title></head><body>
        <table><tr class="athing" id="42">
          <td class="titleline"><a href="https://example.com/story">A story</a></td>
          <span class="sitestr">example.com</span>
        </tr><tr><td class="subtext"><span class="score">10 points</span>
          <a href="user?id=alice">alice</a><a href="item?id=42">3 comments</a>
        </td></tr></table>
        <a class="morelink" href="news?p=2">More</a>
        </body></html>
    "#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://news.ycombinator.com/news".into()),
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("listing extraction succeeds");

    assert_eq!(result.extractor_type.as_deref(), Some("hackernews"));
    assert!(result.content.contains("<ol>"));
    assert!(
        result
            .content
            .contains("href=\"https://news.ycombinator.com/news?p=2\"")
    );
    assert!(
        result
            .content_markdown
            .unwrap_or_default()
            .contains("A story")
    );
}

#[test]
fn hackernews_adapter_handles_posts_without_comments() {
    let html = r#"
        <html><head><title>A post | Hacker News</title></head><body>
        <table class="fatitem"><tr class="athing" id="42">
          <td class="titleline"><a href="https://example.com/story">A post</a></td>
          <a href="user?id=alice">alice</a><span class="age" title="2025-01-15T12:00:00 1736942400">today</span>
          <div class="toptext"><p class="page-body" style="color:red" onclick="bad()">
            Post body. <a href="javascript:alert(1)">Unsafe link</a>
            <script>alert('bad')</script>
          </p></div>
        </tr></table>
        </body></html>
    "#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://news.ycombinator.com/item?id=42".into()),
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("post extraction succeeds");

    assert_eq!(result.title, "A post");
    assert_eq!(result.author, "alice");
    assert!(!result.content.contains("Comments"));
    assert!(!result.content.contains("page-body"));
    assert!(!result.content.contains("style="));
    assert!(!result.content.contains("onclick"));
    assert!(!result.content.contains("javascript:"));
    assert!(!result.content.contains("<script"));
    assert!(
        result
            .content_markdown
            .unwrap_or_default()
            .contains("Post body.")
    );
}

#[test]
fn substack_adapter_keeps_content_dom_until_output() {
    let html = r#"
        <html><head>
          <meta property="og:title" content="A Substack post">
          <meta property="og:site_name" content="Example publication">
          <meta name="author" content="Ada Lovelace">
        </head><body>
          <div class="body markup">
            <p>Keep this paragraph.</p>
            <p class="button-wrapper">Remove this CTA.</p>
            <div data-component-name="SubscribeWidgetToDOM">Remove this widget.</div>
            <a href="/subscribe">Read full story</a>
          </div>
        </body></html>
    "#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            extractor: Some("substack".into()),
            url: Some("https://newsletter.example.com/p/post".into()),
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("Substack extraction succeeds");

    assert_eq!(result.extractor_type.as_deref(), Some("substack"));
    assert_eq!(result.title, "A Substack post");
    assert_eq!(result.author, "Ada Lovelace");
    assert_eq!(result.site, "Example publication");
    assert!(result.content.contains("Keep this paragraph."));
    assert!(!result.content.contains("Remove this"));
    assert!(
        result
            .content_markdown
            .unwrap_or_default()
            .contains("Keep this paragraph.")
    );
}

#[test]
fn substack_adapter_reads_embedded_preload_content() {
    let html = r#"
        <html><head></head><body><script>
          window._preloads = true;
          JSON.parse("{\"feedData\":{\"initialPost\":{\"post\":{\"title\":\"Preloaded post\",\"publishedBylines\":[{\"name\":\"Grace Hopper\"}],\"body_html\":\"<p>Preloaded body.</p>\"}}}}")
        </script></body></html>
    "#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            extractor: Some("substack".into()),
            url: Some("https://substack.com/p/preloaded".into()),
            ..Default::default()
        },
    )
    .expect("Substack preload extraction succeeds");

    assert_eq!(result.title, "Preloaded post");
    assert_eq!(result.author, "Grace Hopper");
    assert!(result.content.contains("Preloaded body."));
}

#[test]
fn gmail_adapter_extracts_static_thread_messages() {
    let html = r#"
        <html><head><title>Fallback - account@example.com - Gmail</title></head><body>
          <h2 class="hP">Project kickoff</h2>
          <div class="adn ads">
            <span class="gD" name="Alex Rivera" email="alex@example.com">Alex Rivera</span>
            <span class="g3" title="May 13, 2026, 11:02 PM">date</span>
            <div class="a3s"><p>Hello Jane.</p></div>
          </div>
          <div class="adn ads">
            <span class="gD" name="Jane Doe" email="jane@example.com">Jane Doe</span>
            <span class="g3" title="May 14, 2026, 9:15 AM">date</span>
            <div class="a3s">
              <p>Thanks!</p>
              <div class="gmail_quote"><blockquote>Quoted history.</blockquote></div>
            </div>
          </div>
        </body></html>
    "#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://mail.google.com/mail/u/0/#inbox/thread-f:1".into()),
            ..Default::default()
        },
    )
    .expect("Gmail extraction succeeds");

    assert_eq!(result.extractor_type.as_deref(), Some("gmail"));
    assert_eq!(result.title, "Project kickoff");
    assert_eq!(result.author, "Alex Rivera");
    assert_eq!(result.site, "Gmail");
    assert_eq!(result.published, "2026-05-13");
    assert!(result.content.contains("Hello Jane."));
    assert!(result.content.contains("Thanks!"));
    assert!(!result.content.contains("Quoted history."));
}

#[test]
fn line_broken_code_is_wrapped_as_a_block() {
    let html = r#"<article><h1>Code</h1><p>This example uses explicit line breaks inside code.</p><p><code>first()<br>second()</code></p><p>Inline <code>run()</code> stays in its sentence.</p></article>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("article parses");

    assert!(result.content.contains("<pre><code"), "{}", result.content);
    assert!(
        result.content_markdown.as_deref().is_some_and(|md| md.contains("```\nfirst()\nsecond()\n```")),
        "{:?}",
        result.content_markdown
    );
    assert!(result.content.contains("<code>run()</code>"));
}

#[test]
fn empty_math_nodes_are_preserved() {
    let html = r#"<article><h1>Math</h1><p>Subscript: <math data-latex="{}_k"><msub><mrow></mrow><mi>k</mi></msub></math> keeps its empty argument slot.</p></article>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions::default()).expect("article parses");

    assert!(result.content.contains("<mrow></mrow>"), "{}", result.content);
}

#[test]
fn title_inside_math_is_removed() {
    let html = r#"<article><h1>Math</h1><p>Formula <math><title><img src=x onerror=alert(1)></title><mi>x</mi></math> with a dangerous title.</p></article>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions::default()).expect("article parses");

    assert!(!result.content.contains("<title"), "{}", result.content);
    assert!(!result.content.contains("onerror"), "{}", result.content);
}

#[test]
fn empty_hidden_class_only_hides_empty_elements() {
    let html = r#"<article><h1>Guide</h1><p>These notes explain which elements stay visible.</p><div class="empty:hidden"><p>Kept note.</p></div><div class="empty:hidden"></div><p>Review the notes after reading.</p></article>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions::default()).expect("article parses");

    assert!(result.content.contains("Kept note."), "{}", result.content);
}

fn parse_with_article_selector(html: &str) -> defuddle::DefuddleResult {
    defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            content_selector: Some("article".into()),
            ..Default::default()
        },
    )
    .expect("article parses")
}

#[test]
fn inline_paragraph_terms_with_anchor_ids_are_kept() {
    let html = r#"<article><h1>Section 1: Dismissal of claims</h1><p>(1) This section applies where, in proceedings on a claim for damages in respect of personal injury, the court finds that the claimant is entitled to damages in respect of the claim. The court must consider all of the evidence submitted by the parties before reaching its decision on the application.</p><ul><li><p>"<span class="LegTerm" id="term-related-claim">related claim</span>" means a claim for damages made by a person other than the person who made the primary claim.</p></li></ul><div id="related-posts"><p>Read other articles about recent cases.</p></div></article>"#;
    let result = parse_with_article_selector(html);
    assert!(result.content.contains("related claim"), "{}", result.content);
}

#[test]
fn with_ad_wrappers_keep_article_content() {
    let html = r#"<article><h1>Reading the research results</h1><p>The opening section introduces a research project and describes how the observations were collected. The team compared several methods over a full season, recording both the measurements and the conditions in which they were taken.</p><div class="with-ad"><div class="ad-zone ad-unit"><p>Advertisement: paid placement.</p></div><blockquote><p>The first continuation explains the measurements behind the chart. Each point represents a separate observation, and the differences between groups reflect changes in the conditions.</p></blockquote></div></article>"#;
    let result = parse_with_article_selector(html);
    assert!(result.content.contains("The first continuation"), "{}", result.content);
    assert!(!result.content.contains("Advertisement: paid placement"), "{}", result.content);
}

#[test]
fn data_date_on_content_wrapper_does_not_remove_it() {
    let html = r#"<article><h1>Learning Through Practice</h1><p class="date" data-date="2026-10-27">October 27, 2026</p><div class="content" data-date="2026-10-27"><p>Practical experience grows through deliberate work on meaningful problems. Choose a small project, understand the constraints, and explain the decisions you make along the way.</p></div></article>"#;
    let result = parse_with_article_selector(html);
    assert!(result.content.contains("Practical experience grows"), "{}", result.content);
    assert!(!result.content.contains("October 27"), "{}", result.content);
}

#[test]
fn jumpto_matches_only_standalone_tokens() {
    let html = r#"<article><h1>Article Sections</h1><p>This invented article demonstrates a publishing layout in which the full text is divided into anchored sections, and the navigation control must be removed while the section wrappers survive.</p><div class="jumpto"><p>Jump navigation that should be removed.</p></div><div class="section ftJumpToAnchor"><h2>First anchored section</h2><p>This section is ordinary article prose and must survive extraction even though its class contains the shorter clutter token as a substring.</p></div></article>"#;
    let result = parse_with_article_selector(html);
    assert!(result.content.contains("First anchored section"), "{}", result.content);
    assert!(!result.content.contains("Jump navigation"), "{}", result.content);
}

#[test]
fn headings_with_tailwind_arbitrary_values_are_kept() {
    let html = r#"<article><p>This article describes a storage system with separate paths for document updates and query requests. Each path has different requirements for latency, capacity, and recovery.</p><h2 class="scroll-mt-[var(--article-breadcrumb-height)]">Storage requirements</h2><p>Document updates arrive continuously and must be recorded durably before they are published. Query requests read prepared records in batches.</p><div class="breadcrumb">Navigation trail that should be removed.</div></article>"#;
    let result = parse_with_article_selector(html);
    assert!(result.content.contains("Storage requirements"), "{}", result.content);
    assert!(!result.content.contains("Navigation trail"), "{}", result.content);
}

#[test]
fn structured_table_cells_are_kept() {
    let html = r#"<article><h1>Guide</h1><table><thead><tr><th>Topic</th></tr></thead><tbody><tr><td>Table body content that must survive selector cleanup.</td></tr></tbody></table><p>The table above holds the information readers need.</p></article>"#;
    let result = parse_with_article_selector(html);
    assert!(result.content.contains("Table body content"), "{}", result.content);
}

#[test]
fn voiceover_player_is_removed() {
    let html = r#"<article><h1>Post</h1><p>This post body contains enough text to exercise the extraction pipeline without falling back to another candidate.</p><div aria-label="Voiceover player"><p>Audio player controls.</p></div></article>"#;
    let result = parse_with_article_selector(html);
    assert!(!result.content.contains("Audio player controls"), "{}", result.content);
}

#[test]
fn author_and_share_tokens_inside_code_are_kept() {
    let html = r#"<article><h1>Reading results</h1><p>This guide shows how to read the object the parser returns. The parser takes a document, finds the main content, removes clutter such as navigation and sidebars, and returns the cleaned content.</p><pre><code><span class="line">Written by</span>
<span class="line">Share</span>
<span class="line">12 Likes</span></code></pre><p><code>3 Comments</code></p><p>That is the whole result.</p></article>"#;
    let result = parse_with_article_selector(html);
    assert!(result.content.contains("Written by"), "{}", result.content);
    assert!(result.content.contains("Share"), "{}", result.content);
    assert!(result.content.contains("12 Likes"), "{}", result.content);
    assert!(result.content.contains("3 Comments"), "{}", result.content);
}

#[test]
fn nested_lists_after_a_colon_are_kept() {
    let html = r#"<article><h1>Release Notes</h1><p>This release brings a number of changes to the layout engine. Most of them are small, but a few change default behavior. Read the notes below before you update, and check your configuration file for options that were renamed or removed.</p><p>New layout options include:</p><ul><li>for the scrolling layout:<ul><li>option_one</li><li>option_two</li></ul></li><li>for the stacked layout:<ul><li>option_three</li></ul></li></ul><p>See the documentation for the full list of options.</p></article>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("article parses");
    assert!(result.content.contains("option_one"), "{}", result.content);
}

#[test]
fn short_page_with_comments_heading_keeps_article_body() {
    let html = r#"<html><head><title>A short page about foxes</title></head><body><aside class="hidden"><h2>Contents</h2><ol><li><a href="/c1">Chapter 1 of the long book title</a></li><li><a href="/c2">Chapter 2 of the long book title</a></li></ol></aside><main><div class="page"><h1>Short page</h1><p>Red foxes are small, adaptable mammals found across much of the northern hemisphere. They live in forests, grasslands, mountains and even busy cities. Foxes are mostly active at dawn and dusk, when they hunt rodents, rabbits and birds.</p><section><h2>Comments</h2><p>No comments yet.</p></section></div></main></body></html>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.org/p".into()),
            ..Default::default()
        },
    )
    .expect("page parses");
    assert!(result.content.contains("Red foxes are small"), "{}", result.content);
}

#[test]
fn substack_adapter_reads_preloads_json_script() {
    let html = r#"
        <html><head></head><body>
        <script id="preloads-json">{"post":{"title":"JSON post","publishedBylines":[{"name":"Ada Lovelace"}],"body_html":"<p>Body from preloads JSON.</p>"}}</script>
        </body></html>
    "#;

    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            extractor: Some("substack".into()),
            url: Some("https://substack.com/p/json-post".into()),
            ..Default::default()
        },
    )
    .expect("Substack preloads-json extraction succeeds");

    assert_eq!(result.title, "JSON post");
    assert_eq!(result.author, "Ada Lovelace");
    assert!(result.content.contains("Body from preloads JSON."));
}

#[test]
fn loose_task_list_items_keep_checkboxes() {
    let html = r#"<article><h1>Release checklist</h1><p>Before we ship the next version of the app, we go through every step below and tick them off one at a time so nothing gets missed.</p><ul><li><p><input type="checkbox" checked> Update the changelog.</p></li><li><p><input type="checkbox"> Run the test suite.</p></li></ul></article>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            separate_markdown: true,
            ..Default::default()
        },
    )
    .expect("article parses");
    let md = result.content_markdown.unwrap_or_default();
    assert!(md.contains("- [x] Update the changelog."), "{md}");
    assert!(md.contains("- [ ] Run the test suite."), "{md}");
}

#[test]
fn local_image_policy_applies_to_schema_markdown_fallback() {
    let html = r#"<html><head><title>Notes</title>
        <script type="application/ld+json">
        {"@type":"Article","text":"Archived schema body with several sentences about an ordinary illustration. Here is the stored photograph. <img src='resources/0.png'> The other photograph is absent. <img src='https://archive.example.test/missing.png'>"}
        </script></head><body><article><p>Brief note.</p></article></body></html>"#;
    let images = [("resources/0.png".to_string(), "images/image-1.png".to_string())]
        .into_iter().collect();
    let result = defuddle::parse_html_with_local_images(
        html,
        defuddle::DefuddleOptions { separate_markdown: true, ..Default::default() },
        &images,
    )
    .expect("parse archive content");
    let markdown = result.content_markdown.expect("Markdown fallback");
    assert!(markdown.contains("Archived schema body"), "{markdown}");
    assert!(markdown.contains("![](images/image-1.png)"), "{markdown}");
    assert!(!markdown.contains("missing.png"), "{markdown}");
}

#[test]
fn upstream_table_cell_breaks_caption_and_prices() {
    let input = include_str!("fixtures/upstream-table/elements--table-cell-breaks.html");
    let oracle = include_str!("fixtures/upstream-table/elements--table-cell-breaks.md");
    let expected = oracle.split_once("\n```\n\n").unwrap().1.trim_end();
    let result = defuddle::parse_html(
        input,
        defuddle::DefuddleOptions {
            url: Some("https://www.example.com/article/airports".into()),
            separate_markdown: true,
            ..Default::default()
        },
    ).expect("upstream fixture parses");
    assert_eq!(result.content_markdown.as_deref(), Some(expected));
}

#[test]
fn table_markdown_preserves_real_breaks_but_escapes_literal_markup() {
    let html = r#"<article><h1>Table example</h1><p>Before<br>after.</p>
        <p>The following table describes text values and literal markup examples.</p>
        <table><caption><em>Text</em> and <a href="/report">report</a></caption>
        <thead><tr><th>Type</th><th>Content</th></tr></thead>
        <tbody><tr><td>Break</td><td>One<br>Two</td></tr>
        <tr><td>Literal</td><td>&lt;br&gt; and &lt;img&gt;</td></tr>
        <tr><td>Pipe</td><td>One | Two</td></tr></tbody></table>
        <p>End<br>of prose.</p></article>"#;
    let result = defuddle::parse_html(
        html,
        defuddle::DefuddleOptions {
            url: Some("https://example.com/page".into()),
            content_selector: Some("article".into()),
            separate_markdown: true,
            ..Default::default()
        },
    ).expect("table fixture parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("*Text* and [report](https://example.com/report)\n\n|"), "{md}");
    assert!(md.contains("| Break | One<br>Two |"), "{md}");
    assert!(md.contains(r"| Literal | \<br> and \<img> |"), "{md}");
    assert!(md.contains("| Pipe | One &#124; Two |"), "{md}");
    assert!(md.contains("Before after."), "{md}");
    assert!(md.contains("End of prose."), "{md}");
}

#[test]
fn upstream_gallery_preserves_distinct_images_and_captions() {
    let html = include_str!("fixtures/upstream-gallery/elements--image-gallery.html");
    let oracle = include_str!("fixtures/upstream-gallery/elements--image-gallery.md");
    let expected = oracle.split_once("\n```\n\n").unwrap().1;
    // Rust intentionally omits Markdown image alt text; preserve all URLs
    // and text in document order. Paragraph layout is not an image identity
    // contract, but losing a source or caption is.
    let omit_alt = regex_lite::Regex::new(r"!\[[^\]]*\]\(").unwrap();
    let normalized = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        url: Some("https://www.example.com/article/harbor-gallery".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("gallery fixture parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert_eq!(normalized(md), normalized(&omit_alt.replace_all(expected, "![](")));
    assert_eq!(md.matches("1920.jpg?width=620").count(), 1, "{md}");
    assert!(result.content.contains(r#"alt="The ferry leaving the harbor""#), "{}", result.content);
}

#[test]
fn upstream_figure_caption_keeps_links_emphasis_and_citation() {
    let html = include_str!("fixtures/upstream-gallery/elements--figcaption-markup.html");
    let expected = include_str!("fixtures/upstream-gallery/elements--figcaption-markup.md");
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        url: Some("https://www.example.com/article/harbor-photos".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("caption fixture parses");
    let md = result.content_markdown.as_deref().unwrap();
    for line in expected.lines().filter(|line| line.starts_with("Harbor at dawn,") || line.starts_with("[The painter]") || line.starts_with("[^1]:")) {
        assert!(md.contains(line), "missing {line:?} in {md}");
    }
}

#[test]
fn gallery_identity_does_not_merge_ambiguous_assets_or_links() {
    let html = r#"<article><h1>Gallery</h1><p>The gallery records distinct items, even when their labels and filenames resemble each other.</p>
      <figure><img src="https://example.com/a/photo-large.jpg" alt="Shared">
      <img src="https://example.com/b/photo-small.jpg" alt="Shared">
      <img src="https://other.example/a/photo-small.jpg" alt="Shared">
      <img src="https://example.com/a/chart.png?id=one" alt="Shared">
      <img src="https://example.com/a/chart.png?id=two" alt="Shared">
      <img src="https://example.com/_next/image?url=%2Fa.png&w=640" alt="Shared">
      <img src="https://example.com/_next/image?url=%2Fb.png&w=640" alt="Shared">
      <figcaption>Distinct items</figcaption></figure>
      <figure><img src="https://example.com/p/photo-small.jpg" alt="Same asset">
      <img src="https://example.com/p/photo-large.webp" alt="Same asset">
      <figcaption>Two size variants</figcaption></figure>
      <figure><a href="/first"><img src="https://example.com/x/logo-small.png"></a>
      <a href="/second"><img src="https://example.com/x/logo-large.png"></a>
      <figcaption>Different links</figcaption></figure>
      <figure><img src="https://example.com/repeat.png" alt="Intentional repeat">
      <img src="https://example.com/repeat.png" alt="Intentional repeat">
      <figcaption>Repeated image</figcaption></figure><p>End of gallery.</p></article>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        url: Some("https://example.com/article".into()),
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("gallery parses");
    let md = result.content_markdown.as_deref().unwrap();
    for src in ["https://example.com/a/photo-large.jpg", "https://example.com/b/photo-small.jpg",
        "https://other.example/a/photo-small.jpg", "https://example.com/a/chart.png?id=one",
        "https://example.com/a/chart.png?id=two", "https://example.com/_next/image?url=%2Fa.png&w=640",
        "https://example.com/_next/image?url=%2Fb.png&w=640", "https://example.com/p/photo-large.webp"] {
        assert!(md.contains(src), "missing {src}: {md}");
    }
    assert!(!md.contains("https://example.com/p/photo-small.jpg"), "{md}");
    assert!(md.contains("[![](https://example.com/x/logo-small.png)](https://example.com/first)"), "{md}");
    assert!(md.contains("[![](https://example.com/x/logo-large.png)](https://example.com/second)"), "{md}");
    assert_eq!(md.matches("![](https://example.com/repeat.png)").count(), 2, "{md}");
}

#[test]
fn gallery_archive_keeps_distinct_mapped_resources_and_omits_missing() {
    let html = r#"<article><h1>Saved gallery</h1><p>The archive contains distinct images despite similar source names.</p>
      <figure><img src="asset-small.png" alt="Shared"><img src="asset-large.png" alt="Shared">
      <img src="asset-medium.png" alt="Shared"><figcaption>Saved assets</figcaption></figure>
      <p>End of archived article.</p></article>"#;
    let images = [
        ("asset-small.png".to_string(), "saved/image-1.png".to_string()),
        ("asset-large.png".to_string(), "saved/image-2.png".to_string())
    ].into_iter().collect();
    let result = defuddle::parse_html_with_local_images(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }, &images).expect("archive gallery parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("![](saved/image-1.png)"), "{md}");
    assert!(md.contains("![](saved/image-2.png)"), "{md}");
    assert!(!md.contains("asset-medium.png"), "{md}");
    assert!(!result.content.contains("asset-medium.png"), "{}", result.content);
}

#[test]
fn ambiguous_responsive_gallery_sources_and_unsafe_caption_links() {
    let html = r#"<article><h1>Responsive gallery</h1><p>Two independently authored fallback images share a responsive source.</p>
      <figure><img src="https://example.com/fallback-a.png" srcset="https://example.com/shared.png 800w" alt="Shared">
      <img src="https://example.com/fallback-b.png" srcset="https://example.com/shared.png 800w" alt="Shared">
      <figcaption><a href="javascript:alert(1)" onclick="alert(2)">Unsafe label</a> and <a href="https://example.com/source">Safe source</a></figcaption>
      </figure><p>End of article content.</p></article>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("responsive gallery parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(result.content.contains("fallback-a.png"), "{}", result.content);
    assert!(result.content.contains("fallback-b.png"), "{}", result.content);
    assert_eq!(md.matches("![](https://example.com/shared.png)").count(), 2, "{md}");
    assert!(md.contains("Unsafe label and [Safe source](https://example.com/source)"), "{md}");
    assert!(!result.content.contains("javascript:") && !result.content.contains("onclick="), "{}", result.content);
}

#[test]
fn gallery_shared_responsive_winner_does_not_hide_other_candidates() {
    let html = r#"<article><h1>Responsive image alternatives</h1>
      <p>Two image pairs have a shared selected width, but independent smaller alternatives.</p>
      <figure><img src="https://example.com/common.png" srcset="https://example.com/a.png 100w, https://example.com/common.png 800w">
      <img src="https://example.com/common.png" srcset="https://example.com/b.png 100w, https://example.com/common.png 800w">
      <figcaption>Same fallback, distinct alternatives</figcaption></figure>
      <figure><img srcset="https://example.com/c.png 100w, https://example.com/shared.png 800w">
      <img srcset="https://example.com/d.png 100w, https://example.com/shared.png 800w">
      <figcaption>No fallback, distinct alternatives</figcaption></figure>
      <p>End of article.</p></article>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("responsive gallery parses");
    for name in ["a.png", "b.png", "c.png", "d.png"] {
        assert!(result.content.contains(name), "missing {name}: {}", result.content);
    }
    let md = result.content_markdown.as_deref().unwrap();
    assert_eq!(md.matches("![](https://example.com/common.png)").count(), 2, "{md}");
    assert_eq!(md.matches("![](https://example.com/shared.png)").count(), 2, "{md}");
}

#[test]
fn archive_gallery_keeps_lightbox_variants_and_repeated_mapped_content() {
    let html = r#"<article><h1>Saved gallery</h1><p>The archive includes both the thumbnail and full-size image.</p>
      <figure><a href="full.png"><img src="thumb.png"></a><img src="full.png">
      <img src="full.png"><img src="absent.png"><figcaption>Saved assets</figcaption></figure>
      <p>End of archived article.</p></article>"#;
    let images = [
        ("thumb.png".to_string(), "saved/thumb.png".to_string()),
        ("full.png".to_string(), "saved/full.png".to_string()),
    ].into_iter().collect();
    let result = defuddle::parse_html_with_local_images(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }, &images).expect("saved lightbox parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("![](saved/thumb.png)"), "{md}");
    assert_eq!(md.matches("![](saved/full.png)").count(), 2, "{md}");
    assert!(!md.contains("absent.png") && !result.content.contains("absent.png"), "{}", result.content);
}

#[test]
fn enclosing_sup_normalization_keeps_sibling_markup() {
    let html = r##"<article><h1>References</h1><p>Before <em>kept emphasis</em><sup id="cite_ref-1"><a href="#cite_note-1">[1]</a></sup><strong>kept strong</strong> and <a href="https://example.com/source">kept link</a>.</p>
       <p>More article context to preserve.</p><ol class="references"><li id="cite_note-1">Reference text.</li></ol></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("reference article parses");
    let md = result.content_markdown.as_deref().unwrap();
    for needle in ["*kept emphasis*", "[^1]", "**kept strong**", "[kept link](https://example.com/source)", "[^1]: Reference text."] {
        assert!(md.contains(needle), "missing {needle}: {md}");
    }
}

#[test]
fn upstream_list_item_blocks_preserve_continuations() {
    let html = include_str!("fixtures/upstream-lists/elements--list-item-blocks.html");
    let oracle = include_str!("fixtures/upstream-lists/elements--list-item-blocks.md");
    let expected = oracle.split_once("\n```\n\n").unwrap().1.trim_end();
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        url: Some("https://www.example.com/article/packing-steps".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("list fixture parses");
    assert_eq!(result.content_markdown.as_deref().unwrap(), expected);
}

#[test]
fn upstream_lists_after_colon_remain_nested() {
    let html = include_str!("fixtures/upstream-lists/content-patterns--nested-list-after-colon.html");
    let oracle = include_str!("fixtures/upstream-lists/content-patterns--nested-list-after-colon.md");
    let expected = oracle.split_once("\n```\n\n").unwrap().1.trim_end();
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        separate_markdown: true,
        ..Default::default()
    }).expect("nested fixture parses");
    assert_eq!(result.content_markdown.as_deref().unwrap(), expected);
}

#[test]
fn upstream_latexml_footnotes_preserve_bodies_and_references() {
    let html = include_str!("fixtures/upstream-footnotes/footnotes--latexml-body.html");
    let oracle = include_str!("fixtures/upstream-footnotes/footnotes--latexml-body.md");
    // Existing Rust Markdown deliberately spaces references from preceding words.
    let expected = oracle.split_once("\n```\n\n").unwrap().1.trim_end()
        .replace("qualification[^1]", "qualification [^1]")
        .replace("twice[^2]", "twice [^2]")
        .replace("compared[^2]", "compared [^2]");
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        url: Some("https://example.org/article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("LaTeXML fixture parses");
    assert_eq!(result.content_markdown.as_deref().unwrap(), expected, "{}", result.content);
    assert_eq!(result.content.matches("id=\"fn:2\"").count(), 1);
    assert!(result.content.contains("id=\"fnref:2-2\""), "{}", result.content);
}

#[test]
fn upstream_mixed_footnote_styles_keep_each_identity() {
    let cases = [
        (r##"<p>Side<span class="sidenote-container"><span class="sidenote">Sidenote text</span></span> and list<sup id="fnref:1"><a href="#fn:1">1</a></sup>.</p><div class="footnotes"><ol><li id="fn:1"><p>List text <a href="#fnref:1">↩</a></p></li></ol></div>"##,
         "Side [^1] and list [^2].\n\n[^1]: Sidenote text\n\n[^2]: List text"),
        (r##"<p>A<span data-definition="note-a"><a href="#">*</a></span> B<sup id="fnref:b"><a href="#fn:b">1</a></sup> C<sup id="fnref:c"><a href="#fn:c">2</a></sup>.</p><aside id="note-a" style="display:none">Aside text</aside><div class="footnotes"><ol><li id="fn:b"><p>Note B</p></li><li id="fn:c"><p>Note C</p></li></ol></div>"##,
         "A [^1] B [^2] C [^3].\n\n[^1]: Aside text\n\n[^2]: Note B\n\n[^3]: Note C"),
        (r##"<p>Text<sup id="fnref:1"><a href="#fn:1">1</a></sup>.</p><div class="footnotes"><aside><ol start="1"><li id="fn:1">Only note</li></ol></aside></div>"##,
         "Text [^1].\n\n[^1]: Only note"),
    ];
    for (body, expected) in cases {
        let html = format!("<article>{body}</article>");
        let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
            url: Some("https://example.com/post".into()),
            content_selector: Some("article".into()),
            separate_markdown: true,
            ..Default::default()
        }).expect("mixed footnote fixture parses");
        assert_eq!(result.content_markdown.as_deref().unwrap(), expected);
    }
}


#[test]
fn explicit_footnotes_reject_ambiguous_hidden_sources_and_preserve_distinct_bodies() {
    let html = r##"<article>
      <p>First<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" hidden><span class="ltx_note_content">Shared label <a href="https://example.com/first">link</a><span hidden>Unrelated hidden lure</span><script>untrusted script</script><a href="javascript:alert(1)">safe text</a></span></span></span>.</p>
      <p>Second<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" style="display:none"><span class="ltx_note_content">Shared label <a href="https://example.com/second">link</a></span></span></span>.</p>
      <p>Missing mark<span class="ltx_note ltx_role_footnote"><span class="ltx_note_outer" hidden><span class="ltx_note_content">Unnumbered note</span></span></span>.</p>
      <p>Repeated missing mark<span class="ltx_note ltx_role_footnote"><span class="ltx_note_outer" hidden><span class="ltx_note_content">Unnumbered note</span></span></span>.</p>
      <p>Conflicting<span data-definition="dup"><a href="#">*</a></span> Missing<span data-definition="missing"><a href="#">*</a></span>.</p>
      <aside id="dup" style="display:none">Duplicate hidden first</aside>
      <aside id="dup" style="display:none">Duplicate hidden second</aside>
      <aside id="unreferenced" style="display:none">Unreferenced aside</aside>
      <span class="ltx_note_outer" hidden>Unrelated hidden wrapper</span>
      <p>Final ordinary prose.</p>
    </article>"##;
    let options = defuddle::DefuddleOptions {
        url: Some("https://example.org/article".into()),
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    };
    let result = defuddle::parse_html(html, options.clone()).expect("explicit note controls parse");
    let md = result.content_markdown.as_deref().unwrap();
    for line in ["First [^1].", "Second [^2].", "Missing mark [^3].", "Repeated missing mark [^4].",
        "[^3]: Unnumbered note", "[^4]: Unnumbered note", "Final ordinary prose."] {
        assert!(md.contains(line), "missing {line:?} in {md}");
    }
    assert!(md.contains("[link](https://example.com/first)"), "{md}");
    assert!(md.contains("[link](https://example.com/second)"), "{md}");
    assert!(md.contains("safe text"), "{md}");
    for omitted in ["Unrelated hidden lure", "untrusted script", "javascript:", "Duplicate hidden first",
        "Duplicate hidden second", "Unreferenced aside", "Unrelated hidden wrapper", "[^5]"] {
        assert!(!md.contains(omitted) && !result.content.contains(omitted), "unexpected {omitted:?} in {md}");
    }
    let raw = defuddle::parse_html(html, defuddle::DefuddleOptions {
        standardize: Some(false), ..options
    }).expect("raw extraction");
    assert!(!raw.content.contains("Shared label"), "{}", raw.content);
    assert!(!raw.content.contains("Unnumbered note"), "{}", raw.content);
}

#[test]
fn explicit_footnotes_never_bind_to_id_made_unique_by_pruning() {
    let html = r##"<article>
      <p>Text<span data-definition="ambiguous"><a href="#">*</a></span>.</p>
      <aside id="ambiguous" style="display:none">Hidden ambiguous first</aside>
      <aside id="ambiguous" class="callout" style="display:none">Hidden ambiguous second</aside>
      <p>Other<sup id="fnref:x"><a href="#fn:x">1</a></sup>.</p>
      <div class="footnotes"><ol><li id="fn:x">Visible orphan list</li></ol></div>
      <nav id="fn:x">Pruned duplicate ID</nav>
      <p>Final.</p>
    </article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("ambiguous IDs parse");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(!md.contains("[^1]:") && !md.contains("[^2]:"), "{md}");
    assert!(!md.contains("Hidden ambiguous first"), "{md}");
    assert!(!result.content.contains("defuddle-note-content"), "{}", result.content);
}

#[test]
fn explicit_footnote_references_do_not_overwrite_legacy_numeric_notes() {
    let html = r##"<article><p>Legacy<sup>1</sup> and new<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" hidden><span class="ltx_note_content">New note</span></span></span>.</p><p class="footnote"><sup>1</sup> Classic note</p></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("mixed legacy note parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("Legacy [^1] and new [^2]."), "{md}");
    assert!(md.contains("[^1]: Classic note"), "{md}");
    assert!(md.contains("[^2]: New note"), "{md}");
    assert_eq!(result.content.matches(r#"id="footnotes""#).count(), 1, "{}", result.content);
}


#[test]
fn explicit_note_math_text_cannot_create_active_markup() {
    let html = r##"<article><p>Claim<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" hidden><span class="ltx_note_content">Formula <math alttext="x &lt;img src=x onerror=alert(1)&gt; [bad](javascript:alert(1))"><mi>x</mi></math>.</span></span></span>.</p></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("hostile math remains inert");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(!result.content.contains("<img"), "{}", result.content);
    let body = md.split_once("[^1]: Formula ").expect("formula definition").1;
    assert!(body.starts_with('`') && body.ends_with("`."), "{md}");
    assert!(body.contains("[bad](javascript:") && body.contains("<img src=x"), "{md}");
    assert!(result.content.contains("<code>x &lt;img"), "{}", result.content);
}


#[test]
fn explicit_note_math_inert_code_has_unambiguous_backtick_delimiters() {
    let html = r##"<article><p>Ordinary <code>let x = 1</code> stays.</p><p>Claim<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" hidden><span class="ltx_note_content">Formula <math alttext="`x$ [bad](javascript:alert(1))&#10;y``"><mi>x</mi></math>.</span></span></span>.</p></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("literal fences in math text remain inert");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("Ordinary `let x = 1` stays."), "{md}");
    let body = md.split_once("[^1]: Formula ").expect("formula definition").1;
    assert!(body.starts_with("``` ") && body.ends_with(" ```."), "{md}");
    assert_eq!(body.matches("```").count(), 2, "{md}");
    assert!(body.contains("[bad](javascript:") && !body.contains('\n'), "{md}");
}


#[test]
fn explicit_note_repeated_aside_refs_do_not_bind_a_different_note_style() {
    let html = r##"<article><p>First<span data-definition="note-a"><a href="#">*</a></span> repeated<span data-definition="note-a"><a href="#">*</a></span> list<sup id="fnref:x"><a href="#fn:x">1</a></sup> invalid<span data-definition="fn:x"><a href="#">*</a></span>.</p><aside id="note-a" style="display:none">Aside content</aside><div class="footnotes"><ol><li id="fn:x">List content</li></ol></div></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("mixed repeated aside");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("First [^1] repeated[^1] list[^2] invalid"), "{md}");
    assert!(md.contains("[^1]: Aside content") && md.contains("[^2]: List content"), "{md}");
    assert_eq!(md.matches("[^2]").count(), 2, "{md}");
    assert!(result.content.contains(r#"id="fnref:1-2""#), "{}", result.content);
}

#[test]
fn explicit_note_does_not_duplicate_unrelated_footnotes_id() {
    let html = r##"<article><p id="footnotes">An unrelated heading-like label.</p><p>Claim<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" hidden><span class="ltx_note_content">New note</span></span></span>.</p></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("unrelated id remains unrelated");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("An unrelated heading-like label.") && md.contains("[^1]: New note"), "{md}");
    assert_eq!(result.content.matches(r#"id="footnotes""#).count(), 1, "{}", result.content);
}

#[test]
fn explicit_note_does_not_repurpose_authored_footnotes_list() {
    let html = r##"<article><div id="footnotes"><ol><li>Ordinary first</li><li>Ordinary second</li></ol></div><p>Claim<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" hidden><span class="ltx_note_content">New note</span></span></span>.</p></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("authored list remains independent");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("1. Ordinary first\n2. Ordinary second"), "{md}");
    assert!(md.contains("[^1]: New note"), "{md}");
    assert!(result.content.contains(r#"<div id="footnotes"><ol><li>Ordinary first</li><li>Ordinary second</li></ol></div>"#), "{}", result.content);
    assert_eq!(result.content.matches(r#"id="footnotes""#).count(), 1);
    assert_eq!(result.content.matches(r#"class="defuddle-explicit-footnotes""#).count(), 1);
}

#[test]
fn only_actual_generated_note_markers_enable_special_markdown() {
    let html = r##"<article>
      <div class="defuddle-explicit-footnotes"><ol><li id="fn:77">Authored fake list</li></ol></div>
      <div id="footnotes"><ol><li id="fn:4"><div class="defuddle-note-content"><span class="math math-inline">literal</span></div></li></ol></div>
      <p>Claim<span class="ltx_note ltx_role_footnote"><sup class="ltx_note_mark">1</sup><span class="ltx_note_outer" hidden><span class="ltx_note_content">New note</span></span></span>.</p>
    </article>"##;
    let options = defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    };
    let result = defuddle::parse_html(html, options.clone()).expect("actual and authored markers");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("1. Authored fake list") && !md.contains("[^77]:"), "{md}");
    // The authored ID already had the preexisting legacy renderer; the
    // authored body class must not switch that legacy body to math rendering.
    assert!(md.contains("[^4]: literal") && !md.contains("[^4]: $literal$"), "{md}");
    assert!(md.contains("[^78]: New note"), "{md}");
    assert!(result.content.contains(r#"class="defuddle-explicit-footnotes""#), "{}", result.content);
    assert!(result.content.contains(r#"id="fn:77""#), "{}", result.content);
    let raw = defuddle::parse_html(html, defuddle::DefuddleOptions {
        standardize: Some(false), ..options
    }).expect("raw authored marker extraction");
    let raw_md = raw.content_markdown.as_deref().unwrap();
    assert!(raw_md.contains("1. Authored fake list") && !raw_md.contains("[^77]:"), "{raw_md}");
    assert!(raw_md.contains("[^4]: literal") && !raw_md.contains("[^4]: $literal$"), "{raw_md}");
}

#[test]
fn upstream_chroma_line_number_tables_preserve_complete_code() {
    let html = include_str!("fixtures/upstream-chroma/code-blocks--chroma-linenums.html");
    let oracle = include_str!("fixtures/upstream-chroma/code-blocks--chroma-linenums.md");
    let expected = oracle.split_once("\n```\n\n").unwrap().1.trim_end();
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        separate_markdown: true,
        ..Default::default()
    }).expect("Chroma fixture parses");
    assert_eq!(result.content_markdown.as_deref().unwrap(), expected, "{}", result.content);
    assert!(!result.content.contains("<table"), "{}", result.content);
    assert!(result.content.contains(r#"class="language-cpp""#));
    assert!(result.content.contains(r#"class="language-nasm""#));
    assert!(result.content.contains("[](</span>"), "{}", result.content);
}

#[test]
fn chroma_table_extraction_preserves_line_offsets_blanks_and_data_tables() {
    let cases = [
        (r#"<div class="chroma"><table class="lntable"><tr><td class="lntd"><pre class="chroma"><code><span class="lnt">10
</span><span class="lnt">11
</span><span class="lnt">12
</span></code></pre></td><td class="lntd"><pre class="chroma"><code class="language-rust"><span class="line">let a = 1;
</span><span class="line">
</span><span class="line">    a + 2
</span></code></pre></td></tr></table></div>"#, true),
        (r#"<table><tr><th>Number</th><th>Code data</th></tr><tr><td><pre><code>1
2</code></pre></td><td><pre><code>first
second</code></pre></td></tr></table>"#, false),
        (r#"<div class="chroma"><table class="lntable"><tr><td class="lntd"><pre class="chroma"><code><span class="lnt">1
</span><span class="lnt">3
</span></code></pre></td><td class="lntd"><pre class="chroma"><code>first
second</code></pre></td></tr></table></div>"#, false),
        (r#"<div class="chroma"><table class="lntable"><tr><td class="lntd"><pre class="chroma"><code><span class="lnt">1
</span><span class="lnt">2
</span></code></pre></td><td class="lntd"><pre class="chroma"><code>first
second</code></pre><p>Authored annotation</p></td></tr></table></div>"#, false),
        (r#"<div class="chroma"><table class="lntable"><tr><td class="lntd"><pre class="chroma"><code><span class="lnt">1
</span><span class="lnt">2
</span><span class="lnt">3
</span></code></pre></td><td class="lntd"><pre class="chroma"><code>first
second</code></pre></td></tr></table></div>"#, false),
    ];
    for (body, unwrapped) in cases {
        let html = format!("<article><p>Before.</p>{body}<p>After <a href='https://example.org/link'>link</a>.</p></article>");
        let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
            content_selector: Some("article".into()),
            separate_markdown: true,
            ..Default::default()
        }).expect("table boundary parses");
        let md = result.content_markdown.as_deref().unwrap();
        assert_eq!(!result.content.contains("<table"), unwrapped, "{}", result.content);
        assert!(md.contains("Before.") && md.contains("After [link](https://example.org/link)."), "{md}");
        if unwrapped {
            assert!(md.contains("```rust\nlet a = 1;\n\n    a + 2\n```"), "{md}");
            assert!(!result.content.contains(r#"class="lnt""#), "{}", result.content);
        } else {
            assert!(md.contains("first") && md.contains("second"), "{md}");
        }
    }
}

#[test]
fn chroma_does_not_discard_authored_gutter_or_wrapper_metadata() {
    let template = r#"<article><p>Before.</p><div class="chroma"><table class="lntable"><tr><td class="lntd"><pre class="chroma"><code><span class="lnt">1
</span><span class="lnt">2
</span></code></pre></td><td class="lntd"><pre class="chroma"><code class="language-rust"><span class="line">first
</span><span class="line">second
</span></code></pre></td></tr></table></div><p>After.</p></article>"#;
    let positive = defuddle::parse_html(template, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("genuine generator table parses");
    assert!(!positive.content.contains("<table"), "{}", positive.content);
    let cases = [
        (template.replacen(r#""lnt">1"#, r#""lnt">+1"#, 1), "+1"),
        (template.replacen(r#""lnt">1"#, r#""lnt">1&nbsp;"#, 1), "1"),
        (template.replacen(r#"class="lnt">1"#, r#"class="lnt" title="Authored gutter">1"#, 1), "Authored gutter"),
        (template.replacen(r#"class="lntable""#, r#"class="lntable" aria-label="Authored table""#, 1), "Authored table"),
        (template.replacen(r#"class="lntd""#, r#"class="lntd" id="authored-gutter""#, 1), "authored-gutter"),
        (template.replacen("1\n</span>", "1</span>", 1), "first"),
        (template.replace(r#"<span class="line">"#, "<span>"), "second"),
        (template.replacen(r#""lnt">2"#, r#""lnt">3"#, 1), "3"),
        (template.replace("<span class=\"lnt\">2\n</span>", ""), "second"),
        (template.replace("second\n</span></code></pre></td>", "second\n</span></code></pre><p>Authored sibling</p></td>"), "Authored sibling"),
    ];
    for (html, retained) in cases {
        let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
            content_selector: Some("article".into()),
            separate_markdown: true,
            ..Default::default()
        }).expect("authored table parses");
        assert!(result.content.contains("<table") && result.content.contains(retained), "{}", result.content);
    }
}

#[test]
fn upstream_heading_refs_preserve_named_definition_and_permalinks() {
    let html = include_str!("fixtures/upstream-headings/headings--footnote-references.html");
    let expected = include_str!("fixtures/upstream-headings/headings--footnote-references.md")
        .split_once("\n```\n\n").unwrap().1.trim_end();
    let options = defuddle::DefuddleOptions {
        url: Some("https://example.com/article".into()),
        separate_markdown: true,
        ..Default::default()
    };
    let result = defuddle::parse_html(html, options).expect("heading notes parse");
    // Rust preserves the genuine link destination and incumbent space before
    // explicit note markers; upstream deliberately flattens heading links.
    let expected = expected.replace("Results[^1] and the method", "Results [^1] and [the method](https://example.com/method#details)")
        .replace("explanation[^1]", "explanation [^1]");
    assert_eq!(result.content_markdown.as_deref().unwrap(), expected, "{}", result.content);
}

#[test]
fn upstream_rich_heading_retains_math_and_custom_inline_text() {
    let html = include_str!("fixtures/upstream-headings/headings--inline-content.html");
    let expected = include_str!("fixtures/upstream-headings/headings--inline-content.md")
        .split_once("\n```\n\n").unwrap().1.trim_end();
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        url: Some("https://example.com/article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("rich heading parses");
    let expected = expected.replace("THE dependence on $x^2$ and $x^2$: method ordinary detail",
        "THE *dependence* on $x^2$ and $x^2$: [method](https://example.com/method) ordinary detail");
    let actual = result.content_markdown.as_deref().unwrap();
    assert_eq!(actual, expected, "{}", result.content);
    assert!(result.content.contains("id=\"measurement\"") && result.content.matches("<math").count() == 2, "{}", result.content);
}

#[test]
fn named_heading_notes_do_not_guess_missing_or_duplicate_targets() {
    let template = r##"<article><h2>Named heading<sup class="footnote-reference"><a role="doc-noteref" href="#named-note">1</a></sup></h2>
<p>The real ordinary legacy reference remains distinct<sup><a href="#fn:1">1</a></sup>. This is explanatory content.</p>
<div class="footnotes"><ol><li id="fn:1">Legacy note body</li></ol></div>
TARGET</article>"##;
    let cases = [
        ("", false),
        (r#"<div id="named-note">Unrelated authored section</div>"#, false),
        (r#"<div class="footnotes"><ol><li id="named-note">Ambiguous body</li></ol></div><p hidden id="named-note">Hidden duplicate</p>"#, false),
        (r#"<div class="footnotes"><ol><li id="named-note">Named note body</li></ol></div>"#, true),
    ];
    for (target, valid) in cases {
        let html = template.replace("TARGET", target);
        let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
            content_selector: Some("article".into()),
            separate_markdown: true,
            ..Default::default()
        }).expect("mixed note identities parse");
        let md = result.content_markdown.as_deref().unwrap();
        assert!(md.contains("Legacy note body"), "{md}");
        if valid {
            assert!(md.contains("Named note body"), "{md}");
            assert!(result.content.contains("id=\"named-note\""), "{}", result.content);
            assert!(!result.content.contains("role=\"doc-noteref\""), "{}", result.content);
        } else {
            assert!(result.content.contains("href=\"#named-note\""), "{}", result.content);
            assert!(!md.lines().find(|line| line.starts_with("## Named heading")).unwrap_or("").contains("[^"), "{md}");
        }
    }
}

#[test]
fn rich_heading_preserves_links_and_safe_math_in_html_without_markdown_activation() {
    let html = r##"<article><h2 id="rich"><span><a href="#rich">#</a>Formula</span>
<math display="inline" alttext="x^2"><mi>x</mi></math> <heading-detail aria-label="Detail text">detail</heading-detail>
<math display="inline"><semantics><mi>y</mi><annotation encoding="application/x-tex">y^2</annotation></semantics></math>
<math display="inline" alttext="[bad](https://example.org/unwanted)"><mi>z</mi></math>
<a href="#named-note">ordinary note link</a><sup class="footnote-reference"><a role="doc-noteref" href="#named-note">1</a></sup>
<a href="#other">section link</a></h2><p>After the rich heading.</p>
<h2 id="other">Other ordinary <a href="https://example.org/meaningful">heading link</a></h2><p>Another paragraph.</p>
<div class="footnotes"><ol><li id="named-note">Unique note content.</li></ol></div></article>"##;
    let opts = defuddle::DefuddleOptions {
        content_selector: Some("article".into()), separate_markdown: true, ..Default::default()
    };
    let result = defuddle::parse_html(html, opts.clone()).expect("rich heading parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("$x^2$") && md.contains("$y^2$"), "{md}");
    assert!(md.contains("`[bad](https://example.org/unwanted)`"), "{md}");
    assert!(md.contains("[ordinary note link](#named-note)") && md.contains("[section link](#other)"), "{md}");
    assert!(md.contains("Other ordinary heading link"), "{md}");
    assert_eq!(result.content.matches("id=\"named-note\"").count(), 1, "{}", result.content);
    assert_eq!(result.content.matches("<math").count(), 3, "{}", result.content);
    assert!(result.content.contains("aria-label=\"Detail text\"") && result.content.contains("id=\"rich\""), "{}", result.content);
    let raw = defuddle::parse_html(html, defuddle::DefuddleOptions { standardize: Some(false), ..opts }).expect("raw heading parses");
    let raw_md = raw.content_markdown.as_deref().unwrap();
    assert!(!raw_md.contains("$x^2$"), "{raw_md}");
}

#[test]
fn rich_heading_symbol_links_and_named_citation_are_not_decorations() {
    let html = r##"<article><h2 id="results"><a href="#results">#</a>Results
<sup class="footnote-reference"><a role="doc-noteref" href="#named-note">§</a></sup>
<a href="#other">¶</a> <a href="#results" aria-label="Return to actual Results">🔗</a></h2><p>Explanation.</p>
<h2 id="other">Other location</h2><p>More details.</p>
<div class="footnotes"><ol><li id="named-note">Actual named note.</li></ol></div></article>"##;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()), separate_markdown: true, ..Default::default()
    }).expect("rich symbol heading parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("[^1]") && md.contains("[^1]: Actual named note."), "{md}");
    assert!(md.contains("[¶](#other)") && md.contains("[🔗](#results)"), "{md}");
    assert!(result.content.contains("aria-label=\"Return to actual Results\""), "{}", result.content);
    assert!(!result.content.contains("href=\"#results\">#</a>"), "{}", result.content);
}

#[test]
fn rich_heading_multiline_inline_tex_cannot_emit_new_markdown_heading() {
    let html = r#"<article><h2>Formula <math display="inline" alttext="x&#10;&#10;## forged heading"><mi>x</mi></math></h2><p>Actual paragraph.</p></article>"#;
    let result = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()), separate_markdown: true, ..Default::default()
    }).expect("multiline heading math parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(!md.lines().any(|line| line == "## forged heading$" || line == "## forged heading"), "{md}");
    assert!(md.contains("`x") && md.contains("## forged heading`"), "{md}");
    assert!(result.content.contains("<math"), "{}", result.content);
}

#[test]
fn rich_heading_duplicate_metadata_title_keeps_substantive_note() {
    let html = r##"<html><head><title>Results</title></head><body><article>
<h2>Results<sup class="footnote-reference"><a role="doc-noteref" href="#named-note">1</a></sup></h2>
<p>Actual explanation follows the title.</p><div class="footnotes"><ol><li id="named-note">Substantive title note.</li></ol></div>
</article></body></html>"##;
    let opts = defuddle::DefuddleOptions {
        content_selector: Some("article".into()), separate_markdown: true, ..Default::default()
    };
    let result = defuddle::parse_html(html, opts.clone()).expect("title note parses");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("## Results [^1]") && md.contains("[^1]: Substantive title note."), "{md}");
    let ordinary = defuddle::parse_html("<html><head><title>Results</title></head><body><article><h2>Results</h2><p>Actual explanation follows the title.</p></article></body></html>", opts).expect("ordinary title parses");
    assert!(!ordinary.content_markdown.as_deref().unwrap().contains("## Results"), "{}", ordinary.content);
}

#[test]
fn upstream_heading_limitations_tail_is_not_a_cta() {
    let html = include_str!("fixtures/upstream-headings/headings--inline-content.html");
    let opts = defuddle::DefuddleOptions {
        url: Some("https://example.com/article".into()), separate_markdown: true, ..Default::default()
    };
    let without = defuddle::parse_html(html, defuddle::DefuddleOptions { remove_content_patterns: Some(false), ..opts.clone() }).expect("content-pattern bypass diagnostic");
    let baseline = defuddle::parse_html(html, opts).expect("ordinary extraction");
    assert!(without.content.contains("Limitations") && without.content.contains("The comparison does not account for differences between instruments."), "{}", without.content);
    assert!(baseline.content.contains("Limitations") && baseline.content.contains("The comparison does not account for differences between instruments."), "{}", baseline.content);
}

#[test]
fn heading_copy_link_widget_removal_requires_exact_decoration() {
    let cases = [
        (r##"<div class="actions"><a href="#section" class="anchor">#</a><span>Copy link</span></div>"##, false, "Copy link"),
        (r##"<div class="actions"><a href="#section" class="anchor">#</a><span>Copy link</span><span>Authored detail</span></div>"##, true, "Authored detail"),
        (r##"<div class="actions"><a href="#other" class="anchor">#</a><span>Copy link</span></div>"##, true, "href=\"#other\""),
        (r##"<div class="actions"><a href="#section" aria-label="Actual accessible target">#</a><span>Copy link</span></div>"##, true, "Actual accessible target"),
        (r##"<div class="actions" title="Authored wrapper"><a href="#section">#</a><span>Copy link</span></div>"##, true, "Authored wrapper"),
    ];
    for (widget, retained, marker) in cases {
        let html = format!(r#"<article><h2 id="section">Section {widget}</h2><p>Authored body.</p><h2 id="other">Other target</h2><p>Another body.</p></article>"#);
        let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
            content_selector: Some("article".into()),
            remove_content_patterns: Some(false), separate_markdown: true,
            ..Default::default()
        }).expect("ordinary heading widget parses");
        assert_eq!(result.content.contains(marker), retained, "{}", result.content);
        assert!(result.content.contains("id=\"section\"") && result.content.contains("Authored body."), "{}", result.content);
    }
}

#[test]
fn upstream_highlight_table_preserves_complete_source() {
    let html = include_str!("fixtures/upstream-highlight-table/codeblocks--highlight-table.html");
    let expected = include_str!("fixtures/upstream-highlight-table/codeblocks--highlight-table.md")
        .split_once("\n```\n\n").unwrap().1.trim_end();
    let opts = defuddle::DefuddleOptions {
        url: Some("https://example.com/code".into()),
        separate_markdown: true,
        ..Default::default()
    };
    let result = defuddle::parse_html(html, opts.clone()).expect("highlighted code table parses");
    assert_eq!(result.content_markdown.as_deref().unwrap(), expected, "{}", result.content);
    assert!(!result.content.contains("<table") && result.content.contains("<pre><code class=\"language-js\">"), "{}", result.content);
    let raw = defuddle::parse_html(html, defuddle::DefuddleOptions { standardize: Some(false), ..opts }).expect("raw code table parses");
    assert!(raw.content.contains("<table"), "{}", raw.content);
}

#[test]
fn highlight_table_source_rows_preserve_large_exact_source_and_fence() {
    let mut html = String::from(r#"<article><p>Before.</p><table class="highlight" data-language="js"><tbody>"#);
    let mut source = String::new();
    for index in 0..4096 {
        let line = match index {
            0 | 4 | 4095 => String::new(),
            1 => "    const value = \"[literal](https://example.org/path)\";  ".to_owned(),
            2 => "Comments".to_owned(),
            3 => "\tconst label = \"a\u{a0}b & <c>\";\t".to_owned(),
            5 => "```".to_owned(),
            _ => format!("    const value{index} = {index};  "),
        };
        html.push_str("<tr><td>");
        html.push_str(&line.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;"));
        html.push_str("</td></tr>\n");
        source.push_str(&line);
        source.push('\n');
    }
    html.push_str("</tbody></table><p>After.</p></article>");
    let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
        content_selector: Some("article".into()),
        separate_markdown: true,
        ..Default::default()
    }).expect("large highlighted code table parses");
    let md = result.content_markdown.as_deref().unwrap();
    let expected = format!("Before.\n\n````js\n{source}````\n\nAfter.");
    assert_eq!(md.len(), expected.len(), "source bytes differ; actual prefix {:?}, expected prefix {:?}; actual suffix {:?}, expected suffix {:?}",
        md.chars().take(200).collect::<String>(), expected.chars().take(200).collect::<String>(),
        md.chars().rev().take(100).collect::<Vec<_>>().into_iter().rev().collect::<String>(),
        expected.chars().rev().take(100).collect::<Vec<_>>().into_iter().rev().collect::<String>());
    assert_eq!(md, expected, "line/fence/source mismatch");
    assert!(!result.content.contains("<table"), "highlight table survived");
    let escaped = source.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    assert!(result.content.contains(&format!("<pre><code class=\"language-js\">{escaped}</code></pre>")), "decoded source HTML differs");
}

#[test]
fn highlight_table_refuses_ambiguous_tables_and_authored_metadata() {
    let template = r#"<article><p>Before.</p><table class="highlight" data-language="js"><tbody><tr><td>first</td></tr><tr><td>second</td></tr></tbody></table><p>After.</p></article>"#;
    let cases = [
        template.replace("class=\"highlight\" ", ""),
        template.replace(" data-language=\"js\"", ""),
        template.replace("data-language=\"js\"", "data-language=\"js invalid\""),
        template.replace("data-language=\"js\"", "data-language=\"```js\""),
        template.replace("data-language=\"js\"", "data-language=\"js\" title=\"Authored table\""),
        template.replace("data-language=\"js\"", "data-language=\"js\" id=\"authored-table\""),
        template.replace("<tbody>", "<caption>Authored caption</caption><tbody>"),
        template.replace("<tr><td>first", "<tr><td>1</td><td>first"),
        template.replace("<td>first</td>", "<th>first</th>"),
        template.replace("<td>first", "<td aria-label=\"Meaningful source metadata\">first"),
        template.replace("<td>first", "<td colspan=\"2\">first"),
        template.replace("</tr><tr>", "</tr></tbody><tbody><tr>"),
        template.replace("<td>first</td>", "<td><a href=\"https://example.org/first\">first</a></td>"),
        template.replace("<td>first</td>", "<td><span>first</span></td>"),
        template.replace("<td>first</td>", "<td>first\ncontinued</td>"),
    ];
    for html in cases {
        let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
            content_selector: Some("article".into()), separate_markdown: true,
            ..Default::default()
        }).expect("ambiguous table parses");
        assert!(result.content.contains("<table") && result.content.contains("first") && result.content.contains("second"), "{}", result.content);
    }
}

#[test]
fn highlight_table_selected_root_and_ordinary_pre_boundaries() {
    let html = r#"<article><p>Before.</p><table class="highlight" data-language="c++"><tbody><tr><td>  first </td></tr><tr><td></td></tr></tbody></table><pre><code class="language-js" data-generated-code="true">
    old

</code></pre><p>After.</p></article>"#;
    let opts = defuddle::DefuddleOptions {
        content_selector: Some("article".into()), separate_markdown: true, ..Default::default()
    };
    let result = defuddle::parse_html(html, opts.clone()).expect("mixed generated and ordinary code");
    let md = result.content_markdown.as_deref().unwrap();
    assert!(md.contains("```c++\n  first \n\n```") && md.contains("```js\nold\n```"), "{md}");
    assert!(result.content.contains("<pre><code class=\"language-c++\">  first \n\n</code></pre>"), "{}", result.content);
    let selected = defuddle::parse_html(html, defuddle::DefuddleOptions {
        content_selector: Some("table.highlight".into()), ..opts
    }).expect("explicit selected table root");
    assert_eq!(selected.content_markdown.as_deref().unwrap(), "```c++\n  first \n\n```", "{}", selected.content);
    assert!(selected.content.contains("<pre><code class=\"language-c++\">  first \n\n</code></pre>"), "{}", selected.content);
}

#[test]
fn highlight_table_does_not_expose_hidden_or_authored_row_content() {
    let cases = [
        r#"<table class="highlight" data-language="js"><tbody><tr><td>first</td></tr><tr style="display:none"><td>Hidden source</td></tr><tr><td>second</td></tr></tbody></table>"#,
        r#"<table class="highlight" data-language="js"><tbody><tr><td>first</td></tr><tr><td class="hidden">Hidden source</td></tr><tr><td>second</td></tr></tbody></table>"#,
        r#"<table class="highlight hidden" data-language="js"><tbody><tr><td>Hidden source</td></tr><tr><td>second</td></tr></tbody></table>"#,
        r#"<table class="highlight" data-language="js"><tbody class="invisible"><tr><td>Hidden source</td></tr><tr><td>second</td></tr></tbody></table>"#,
        r#"<table class="highlight" data-language="js" style="visibility:hidden"><tbody><tr><td>Hidden source</td></tr><tr><td>second</td></tr></tbody></table>"#,
    ];
    // Use substantial real article prose so the incumbent short-content
    // retry does not intentionally disable the hidden-element filter.
    let prose = "This article describes the implementation and the source listings with enough context for readers to follow the author and understand the results. ".repeat(14);
    for table in cases {
        let html = format!("<article><p>{prose}</p>{table}<p>After.</p></article>");
        let result = defuddle::parse_html(&html, defuddle::DefuddleOptions {
            content_selector: Some("article".into()),
            separate_markdown: true,
            ..Default::default()
        }).expect("hidden table control parses");
        assert!(!result.content.contains("Hidden source") && !result.content_markdown.as_deref().unwrap().contains("Hidden source"), "{}", result.content);
    }
}
