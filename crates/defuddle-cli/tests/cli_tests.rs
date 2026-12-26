use assert_cmd::assert::OutputAssertExt;
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const FIELD_NOTES_HTML: &[u8] = br#"<html lang="en"><head><title>Field Notes</title></head><body><article><p>Read the <strong>field notes</strong> before the walk.</p></article></body></html>"#;
const FIELD_NOTES_MARKDOWN: &str = "Read the **field notes** before the walk.";
const GMAIL_HTML: &str = r#"<html><head><title>Fallback - account@example.com - Gmail</title></head><body>
<h2 class="hP">Project kickoff</h2>
<div class="adn ads"><span class="gD" name="Alex Rivera" email="alex@example.com">Alex Rivera</span><span class="g3" title="May 13, 2026, 11:02 PM">date</span><div class="a3s"><div>Hello Jane.</div></div></div>
</body></html>"#;

fn fixture_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/upstream/defuddle/fixtures")
}

fn bin() -> Command {
    Command::new(env!("CARGO_BIN_EXE_defuddle"))
}

fn field_notes_stdin() -> assert_cmd::Command {
    let mut command = assert_cmd::Command::from_std(bin());
    command
        .write_stdin(FIELD_NOTES_HTML)
        .timeout(Duration::from_secs(10));
    command
}

fn stdout_json(command: &mut assert_cmd::Command) -> deser_value::Value {
    let result = command.assert().success();
    let stdout = std::str::from_utf8(&result.get_output().stdout).expect("UTF-8 JSON output");
    deser_json::from_str(stdout).expect("valid JSON output")
}

fn single_file_document(zip_bytes: &[u8]) -> Vec<u8> {
    let mut input =
        br#"<!doctype html><html data-sfz><sfz-extra-data></sfz-extra-data></html>"#.to_vec();
    input.extend_from_slice(zip_bytes);
    input
}

#[test]
fn cli_reads_html_that_mentions_both_single_file_markers() {
    let mut command = assert_cmd::Command::from_std(bin());
    command
        .write_stdin("<html><head><title>Archive glossary</title></head><body><article><p>The names data-sfz and sfz-extra-data describe parts of a file format.</p></article></body></html>")
        .timeout(Duration::from_secs(10))
        .args(["--json", "-"]);
    let value = stdout_json(&mut command);
    let fields = value.as_map().expect("JSON object");
    assert_eq!(fields.get("title").and_then(|field| field.as_str()), Some("Archive glossary"));
    assert_eq!(
        fields.get("content").and_then(|field| field.as_str()),
        Some("<article><p>The names data-sfz and sfz-extra-data describe parts of a file format.</p></article>"),
    );
}

#[test]
fn cli_reads_onefile_polyglot_archive() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/onefile-article.u.zip.html");
    let result = bin()
        .arg("--markdown")
        .arg(fixture)
        .output()
        .expect("run CLI");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let markdown = String::from_utf8(result.stdout).expect("UTF-8 markdown");
    assert!(markdown.contains("Onefile article text survives"), "{markdown}");
    assert!(!markdown.contains("onefile-metadata"), "{markdown}");
    assert!(!markdown.contains("onefile-loader"), "{markdown}");
}

#[test]
fn cli_localizes_onefile_archive_images() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/onefile-images.u.zip.html");
    let original = fs::read(&fixture).expect("read Onefile fixture");
    let archive = rawzip::ZipArchive::from_slice(original.as_slice()).expect("read Onefile ZIP");
    let root = std::env::temp_dir().join(format!("defuddle-onefile-images-{}", std::process::id()));
    fs::create_dir(&root).expect("create scratch directory");
    let output = root.join("article.md");
    let images = root.join("saved images");
    let run = |source: &std::path::Path, output: &std::path::Path, markdown: bool| {
        let mut command = bin();
        if markdown {
            command.arg("--markdown");
        }
        command.arg("--output").arg(output).arg("--images-out").arg(&images).arg(source)
            .output().expect("run CLI")
    };

    let result = run(&fixture, &output, true);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let markdown = fs::read_to_string(&output).expect("read Markdown");
    assert_eq!(markdown.matches("![](saved%20images/image-1.png)").count(), 2, "{markdown}");
    assert!(!markdown.contains("onefile-missing"), "{markdown}");
    assert!(!markdown.contains("https://"), "{markdown}");
    let html_path = root.join("article.html");
    let result = run(&fixture, &html_path, false);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
    let html = fs::read_to_string(&html_path).expect("read HTML");
    assert_eq!(html.matches(r#"src="saved%20images/image-1.png""#).count(), 2, "{html}");
    for omitted in ["https://", "onefile-missing", "srcset=", "data-src", "data-lazy", "<source"] {
        assert!(!html.contains(omitted), "{html}");
    }
    assert_eq!(fs::read_dir(&images).expect("read images").count(), 1);
    let file = images.join("image-1.png");
    let localized = fs::read(&file).expect("read exact image bytes");
    let mut entries = archive.entries();
    for name in ["resources/0.png", "resources/1.png"] {
        let entry = entries.next_entry().expect("read entry").expect("image entry");
        assert_eq!(entry.file_path().as_ref(), name.as_bytes());
        assert_eq!(archive.get_entry(entry.wayfinder()).expect("read image").data(), localized);
    }
    assert_eq!(fs::read(&fixture).expect("read fixture again"), original);
    assert!(run(&fixture, &output, true).status.success());
    assert_eq!(fs::read_to_string(&output).expect("read replayed output"), markdown);

    let result = run(&fixture, &file, true);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("output overlaps an image sidecar"));
    assert_eq!(fs::read(&file).expect("read preserved sidecar"), localized);

    let source = root.join("copy.u.zip.html");
    fs::write(&source, &original).expect("copy the source to scratch");
    let result = run(&source, &source, false);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Cannot replace the Onefile input archive"));
    assert_eq!(fs::read(&source).expect("read preserved archive"), original);

    fs::write(&file, b"existing caller file").expect("place existing file");
    let result = run(&fixture, &output, true);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Sidecar image already exists"));
    assert_eq!(fs::read(&file).expect("read preserved file"), b"existing caller file");
    assert_eq!(fs::read_to_string(&output).expect("read preserved Markdown"), markdown);
    fs::remove_dir_all(&root).expect("remove scratch directory");
}

#[test]
fn cli_reports_zip_errors_for_empty_or_truncated_single_file_archives() {
    let mut empty = Vec::new();
    rawzip::ZipArchiveWriter::new(&mut empty).finish().expect("finish empty ZIP");
    for zip in [empty.as_slice(), b"PK\x03\x04".as_slice()] {
        let result = assert_cmd::Command::from_std(bin())
            .write_stdin(single_file_document(zip))
            .timeout(Duration::from_secs(10))
            .args(["--json", "-"])
            .assert()
            .code(1)
            .stdout("");
        let stderr = std::str::from_utf8(&result.get_output().stderr).expect("UTF-8 diagnostic");
        assert!(stderr.starts_with("defuddle: Cannot read SingleFile ZIP archive:"), "{stderr}");
    }
}

#[test]
fn cli_rejects_lang() {
    let output = bin()
        .arg("--lang")
        .arg("fr")
        .output()
        .expect("command runs");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("unexpected argument") && stderr.contains("lang"),
        "{stderr}"
    );
}

#[test]
fn cli_rejects_url_as_source() {
    let output = bin()
        .arg("https://example.com")
        .output()
        .expect("command runs");

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("does not fetch URLs"));
}

#[test]
fn cli_reads_stdin() {
    for source in [None, Some("-"), Some("")] {
        let mut command = field_notes_stdin();
        command.args(["--url", "https://example.com/field-notes", "-j"]);
        if let Some(source) = source {
            command.arg(source);
        }
        let value = stdout_json(&mut command);
        let fields = value.as_map().expect("JSON object");
        for (key, expected) in [
            ("title", "Field Notes"),
            ("domain", "example.com"),
            ("language", "en"),
            (
                "content",
                "<article><p>Read the <strong>field notes</strong> before the walk.</p></article>",
            ),
        ] {
            assert_eq!(
                fields.get(key).and_then(|field| field.as_str()),
                Some(expected),
                "field {key} for source {source:?}"
            );
        }
    }
}

#[test]
fn cli_debug_reports_the_content_selector() {
    let ordinary = stdout_json(field_notes_stdin().args(["--json", "-"]));
    let debug = stdout_json(field_notes_stdin().args(["--debug", "--json", "-"]));

    assert!(
        ordinary
            .as_map()
            .expect("JSON object")
            .get("debug")
            .expect("debug field")
            .is_null()
    );
    let selector = debug
        .as_map()
        .expect("JSON object")
        .get("debug")
        .and_then(|field| field.as_map())
        .and_then(|fields| fields.get("content_selector"))
        .and_then(|field| field.as_str());
    assert_eq!(selector, Some(" > html > body > article"));
}

#[test]
fn cli_extractor_overrides_url_detection() {
    for (extractor_args, expected_extractor, expected_title) in [
        (&[][..], Some("gmail"), "Project kickoff"),
        (
            &["--extractor", "gmail"][..],
            Some("gmail"),
            "Project kickoff",
        ),
    ] {
        let mut command = assert_cmd::Command::from_std(bin());
        command
            .write_stdin(GMAIL_HTML.as_bytes())
            .timeout(Duration::from_secs(10))
            .args(["--json", "--url", "https://example.com/field-notes"])
            .args(extractor_args)
            .arg("-");

        let value = stdout_json(&mut command);
        let fields = value.as_map().expect("JSON object");
        let extractor = fields.get("extractor_type").expect("extractor_type field");
        assert_eq!(extractor.is_null(), expected_extractor.is_none());
        assert_eq!(extractor.as_str(), expected_extractor);
        assert_eq!(
            fields.get("title").and_then(|field| field.as_str()),
            Some(expected_title)
        );
    }
}

#[test]
fn cli_reads_file() {
    let fixture = fixture_dir().join("general--stephango.com-buy-wisely.html");
    let output = bin()
        .arg("--url")
        .arg("https://stephango.com/buy-wisely")
        .arg("-j")
        .arg(fixture.to_str().unwrap())
        .output()
        .expect("command runs");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("\"title\""));
}

#[test]
fn cli_reads_single_file_zip_html() {
    let mut zip_bytes = Vec::new();
    {
        let mut archive = rawzip::ZipArchiveWriter::new(&mut zip_bytes);
        for (name, contents) in [
            (
                "index.html",
                &b"<html><head><title>Archived document</title></head><body><article><p>Archived content.</p></article></body></html>"[..],
            ),
            (
                "manifest.json",
                &br#"{"originalUrl":"https://example.com/archive"}"#[..],
            ),
        ] {
            let (mut entry, config) = archive
                .new_file(name)
                .compression_method(rawzip::CompressionMethod::DEFLATE)
                .start()
                .unwrap();
            let encoder = flate2::write::DeflateEncoder::new(
                &mut entry,
                flate2::Compression::default(),
            );
            let mut writer = config.wrap(encoder);
            writer.write_all(contents).unwrap();
            let (encoder, descriptor) = writer.finish().unwrap();
            encoder.finish().unwrap();
            entry.finish(descriptor).unwrap();
        }
        archive.finish().unwrap();
    }

    let path = std::env::temp_dir().join(format!(
        "defuddle-cli-single-file-{}.zip.html",
        std::process::id()
    ));
    fs::write(&path, single_file_document(&zip_bytes)).unwrap();

    let output = bin().arg("-j").arg(&path).output().expect("command runs");
    let _ = fs::remove_file(&path);

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("Archived document"));
    assert!(stdout.contains("example.com"));
}

fn stored_single_file(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip_bytes = Vec::new();
    let mut archive = rawzip::ZipArchiveWriter::new(&mut zip_bytes);
    for &(name, contents) in entries {
        let (entry, config) = archive
            .new_file(name)
            .compression_method(rawzip::CompressionMethod::STORE)
            .start()
            .expect("start stored entry");
        let mut writer = config.wrap(entry);
        writer.write_all(contents).expect("write stored entry");
        let (entry, descriptor) = writer.finish().expect("finish stored data");
        entry.finish(descriptor).expect("finish stored entry");
    }
    archive.finish().expect("finish SingleFile ZIP");
    single_file_document(&zip_bytes)
}

#[test]
fn cli_single_file_manifest_selects_stored_entry_and_respects_url_override() {
    let input = stored_single_file(&[
        ("index.html", b"<article><h1>Default index</h1></article>"),
        ("story.html", FIELD_NOTES_HTML),
        (
            "manifest.json",
            br#"{"indexFilename":"story.html","originalUrl":"https://archive.example.org/notes"}"#,
        ),
    ]);

    for (args, domain) in [
        (&[][..], "archive.example.org"),
        (&["--url", "https://override.example.com/notes"][..], "override.example.com"),
    ] {
        let mut command = assert_cmd::Command::from_std(bin());
        command
            .write_stdin(input.clone())
            .timeout(Duration::from_secs(10))
            .args(["--json", "-"])
            .args(args);
        let value = stdout_json(&mut command);
        let fields = value.as_map().expect("JSON object");
        for (name, expected) in [
            ("title", "Field Notes"),
            ("domain", domain),
            ("content", "<article><p>Read the <strong>field notes</strong> before the walk.</p></article>"),
        ] {
            assert_eq!(fields.get(name).and_then(|field| field.as_str()), Some(expected));
        }
    }
}

#[test]
fn cli_single_file_falls_back_to_the_default_index_for_an_unusable_manifest() {
    for manifest in [
        None,
        Some(b"{".as_slice()),
        Some(b"[]".as_slice()),
        Some(br#"{"indexFilename":false,"originalUrl":""}"#.as_slice()),
        Some([0xff].as_slice()),
    ] {
        let mut entries = vec![("index.html", FIELD_NOTES_HTML)];
        if let Some(contents) = manifest {
            entries.push(("manifest.json", contents));
        }
        let mut command = assert_cmd::Command::from_std(bin());
        command
            .write_stdin(stored_single_file(&entries))
            .timeout(Duration::from_secs(10))
            .args(["--json", "-"]);
        let value = stdout_json(&mut command);
        let fields = value.as_map().expect("JSON object");
        assert_eq!(fields.get("title").and_then(|field| field.as_str()), Some("Field Notes"));
        assert_eq!(fields.get("domain").and_then(|field| field.as_str()), Some(""));
    }
}

#[test]
fn cli_single_file_invalid_index_fails_without_stdout() {
    let cases = [
        (
            stored_single_file(&[("manifest.json", br#"{"indexFilename":"missing.html"}"#)]),
            "defuddle: SingleFile archive does not contain missing.html\n",
        ),
        (
            stored_single_file(&[("index.html", &[0xff])]),
            "defuddle: SingleFile index is not valid UTF-8:",
        ),
    ];
    for (input, diagnostic) in cases {
        let result = assert_cmd::Command::from_std(bin())
            .write_stdin(input)
            .timeout(Duration::from_secs(10))
            .args(["--json", "-"])
            .assert()
            .code(1)
            .stdout("");
        let stderr = std::str::from_utf8(&result.get_output().stderr).expect("UTF-8 diagnostic");
        assert!(stderr.starts_with(diagnostic), "{stderr}");
    }
}

#[test]
fn cli_outputs_markdown() {
    field_notes_stdin()
        .args(["-m", "-"])
        .assert()
        .success()
        .stdout(FIELD_NOTES_MARKDOWN);
}

#[test]
fn cli_outputs_frontmatter() {
    let html = "<html><head><title>Test</title></head><body><article><h1>Title</h1><p>Content</p></article></body></html>";
    let mut child = bin()
        .arg("--url")
        .arg("https://example.com")
        .arg("-f")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("command spawns");

    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(html.as_bytes())
        .unwrap();
    let output = child.wait_with_output().expect("command completes");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("---"));
    assert!(stdout.contains("title: Test"));
}

#[test]
fn cli_property_output() {
    let html = "<html><head><title>Test Site</title></head><body><p>Content</p></body></html>";
    let mut child = bin()
        .arg("--url")
        .arg("https://example.com")
        .arg("-p")
        .arg("title")
        .arg("-")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("command spawns");

    use std::io::Write;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(html.as_bytes())
        .unwrap();
    let output = child.wait_with_output().expect("command completes");

    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), "Test Site");
}

#[test]
fn cli_output_to_file() {
    let destination = std::env::temp_dir().join(format!(
        "defuddle-cli-test-output-{}.md",
        std::process::id()
    ));
    let mut old_contents = fs::File::create_new(&destination).expect("create isolated output fixture");
    old_contents.write_all(b"old contents").expect("write fixture");
    drop(old_contents);

    let result = field_notes_stdin()
        .arg("-m")
        .arg("--output")
        .arg(&destination)
        .arg("-")
        .assert();
    let contents = fs::read(&destination);
    fs::remove_file(&destination).expect("remove output fixture");

    result.success().stdout("");
    assert_eq!(contents.expect("read output fixture"), FIELD_NOTES_MARKDOWN.as_bytes());
}

#[test]
fn cli_unreadable_input_preserves_destination() {
    let directory = std::env::temp_dir().join(format!(
        "defuddle-cli-unreadable-input-{}",
        std::process::id()
    ));
    fs::create_dir(&directory).expect("create isolated fixture directory");
    let source = directory.join("missing.html");
    let destination = directory.join("output.txt");
    let original = b"existing output\n";
    fs::write(&destination, original).expect("write output fixture");

    let mut command = assert_cmd::Command::from_std(bin());
    let result = command
        .timeout(Duration::from_secs(10))
        .arg("--output")
        .arg(&destination)
        .arg(&source)
        .assert();
    let contents = fs::read(&destination);
    fs::remove_file(&destination).expect("remove output fixture");
    fs::remove_dir(&directory).expect("remove fixture directory");

    result.code(1).stdout("").stderr(predicates::str::contains("Cannot read file"));
    assert_eq!(contents.expect("read output fixture"), original);
}

#[test]
fn cli_invalid_property_preserves_destination() {
    let destination = std::env::temp_dir().join(format!(
        "defuddle-cli-invalid-property-{}.txt",
        std::process::id()
    ));
    let original = b"existing output\n";
    fs::File::create_new(&destination)
        .expect("create output fixture")
        .write_all(original)
        .expect("write output fixture");

    let mut command = field_notes_stdin();
    let result = command
        .args(["--property", "typo", "--output"])
        .arg(&destination)
        .assert();
    let contents = fs::read(&destination);
    fs::remove_file(&destination).expect("remove output fixture");

    result
        .code(1)
        .stdout("")
        .stderr(predicates::str::ends_with("defuddle: unknown property: typo\n"));
    assert_eq!(contents.expect("read output fixture"), original);
}

#[test]
fn cli_rejects_oversize_single_file_entry() {
    let mut zip_bytes = Vec::new();
    {
        let mut archive = rawzip::ZipArchiveWriter::new(&mut zip_bytes);
        for (name, contents) in [
            ("index.html", vec![b'0'; 33 * 1024 * 1024]),
            (
                "manifest.json",
                br#"{"originalUrl":"https://example.com/archive"}"#.to_vec(),
            ),
        ] {
            let (mut entry, config) = archive
                .new_file(name)
                .compression_method(rawzip::CompressionMethod::DEFLATE)
                .start()
                .unwrap();
            let encoder = flate2::write::DeflateEncoder::new(
                &mut entry,
                flate2::Compression::default(),
            );
            let mut writer = config.wrap(encoder);
            writer.write_all(&contents).unwrap();
            let (encoder, descriptor) = writer.finish().unwrap();
            encoder.finish().unwrap();
            entry.finish(descriptor).unwrap();
        }
        archive.finish().unwrap();
    }

    let path = std::env::temp_dir().join(format!(
        "defuddle-cli-oversize-single-file-{}.zip.html",
        std::process::id()
    ));
    fs::write(&path, single_file_document(&zip_bytes)).unwrap();

    let output = bin().arg("-j").arg(&path).output().expect("command runs");
    let _ = fs::remove_file(&path);

    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("exceeds"), "{stderr}");
}

fn json_output_for(name: &str, url: &str, html: &str) -> String {
    let path = std::env::temp_dir().join(format!("defuddle-cli-{name}-{}.html", std::process::id()));
    fs::write(&path, html).unwrap();
    let output = bin()
        .arg("-j")
        .arg("--url")
        .arg(url)
        .arg(&path)
        .output()
        .expect("command runs");
    let _ = fs::remove_file(&path);
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).expect("stdout is UTF-8");
    let (before, after) = stdout
        .split_once("\"parse_time\":")
        .expect("json carries parse_time");
    let after = after.split_once(',').expect("parse_time is followed by a field").1;
    format!("{before}\"parse_time\":0,{after}")
}

#[test]
fn cli_json_output_keeps_wire_text() {
    let html = r#"<html lang="en"><head><title>Wire &amp; Contract</title>
<meta name="author" content="Ann &quot;A&quot; Lee">
<script type="application/ld+json">{"@context":"https://schema.org","@type":"Article","headline":"Tom &amp; Jerry","zeta":null,"alpha":[1,-2,1.10,1e3,0.5,true,false,"tab\there \u0001 é 😀   / \\ \""],"nested":{"b":{"d":2,"c":1},"a":18446744073709551615,"big":12345678901234567890,"over":123456789012345678901,"tiny":1.5e-7,"neg":-9223372036854775808},"dup":1,"dup":2,"author":{"@type":"Person","name":"Ann"}}</script>
</head><body><article><h1>Wire</h1><p>Readable "quoted" content with é and 😀.</p></article></body></html>"#;

    assert_eq!(
        json_output_for("wire", "https://example.com/a", html),
        r#"{"content":"<article><h2>Wire</h2><p>Readable \"quoted\" content with é and 😀.</p></article>","content_markdown":null,"title":"Tom & Jerry","description":"","domain":"example.com","favicon":"https://example.com/favicon.ico","image":"","language":"en","meta_tags":[{"name":"author","property":null,"content":"Ann \"A\" Lee"}],"parse_time":0,"published":"","author":"Ann \"A\" Lee","site":"Ann \"A\" Lee","schema_org_data":[{"@context":"https://schema.org","@type":"Article","alpha":[1,-2,1.10,1e3,0.5,true,false,"tab\there \u0001 é 😀   / \\ \""],"author":{"@type":"Person","name":"Ann"},"dup":2,"headline":"Tom & Jerry","nested":{"a":18446744073709551615,"b":{"c":1,"d":2},"big":12345678901234567890,"neg":-9223372036854775808,"over":123456789012345678901,"tiny":1.5e-7},"zeta":null}],"extractor_type":null,"debug":null,"variables":null}
"#
    );
}

#[test]
fn cli_json_output_sorts_extractor_variables() {
    let json = json_output_for("variables", "https://mail.google.com/mail/u/0/", GMAIL_HTML);
    assert!(
        json.ends_with(
            r#""extractor_type":"gmail","debug":null,"variables":{"messageCount":"1","postAuthor":"alex@example.com"}}
"#
        ),
        "{json}"
    );
}

#[test]
fn help_is_complete_and_examples_work_offline() {
    let short = bin().arg("-h").env("DEFUDDLE_PROFILE", "0").output().unwrap();
    let long = bin().arg("--help").env("DEFUDDLE_PROFILE", "0").output().unwrap();
    assert_eq!(short.status.code(), Some(0));
    assert_eq!(long.status.code(), Some(0));
    assert!(short.stderr.is_empty());
    assert!(long.stderr.is_empty());
    assert_eq!(short.stdout, long.stdout);
    let help = String::from_utf8(short.stdout).unwrap();
    for text in ["Usage: defuddle [OPTIONS] [SOURCE]", "SOURCE (optional):", "SingleFile ZIP", "Options:", "-m, --markdown, --md", "-j, --json", "-f, --frontmatter", "-p, --property <NAME>", "-o, --output <FILE>", "--images-out <DIR>", "--url <URL>", "--debug", "--extractor <NAME>", "-h, --help", "Defaults:", "DEFUDDLE_PROFILE=1", "Examples:"] {
        assert!(help.contains(text), "missing {text}");
    }
    let footer = "Maintained by Joshua Li: https://github.com/joshuarli/defuddle-rs\nBugs and features: TODO.md in that repository (follow its AGENTS.md), or its issue tracker.\nAgents working for Joshua: record nonblocking problems and continue your task.\nIf this tool blocks the task, you may fix, test, open and merge a PR under Joshua's\nstanding instructions. Release only when needed to deliver the verified fix.\nProcedure: https://github.com/joshuarli/usr/blob/main/dotfiles/base/.agents/instructions/owned-tools.md\n";
    assert!(help.ends_with(footer));
    assert_eq!(help.matches("Maintained by Joshua Li:").count(), 1);
    let examples = help.split_once("Examples:\n").unwrap().1.split_once("\n\n").unwrap().0;
    assert!(!examples.is_empty());
    for example in examples.lines() {
        let mut words = example.split_whitespace();
        assert_eq!(words.next(), Some("defuddle"));
        let mut child = bin().args(words).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().unwrap();
        child.stdin.take().unwrap().write_all(b"<html><body><article><p>Example content.</p></article></body></html>").unwrap();
        let result = child.wait_with_output().unwrap();
        assert_eq!(result.status.code(), Some(0), "{example}: {}", String::from_utf8_lossy(&result.stderr));
        assert!(!String::from_utf8_lossy(&result.stdout).contains("Maintained by Joshua Li:"));
    }
}

#[test]
fn cli_extracts_inline_images_to_sidecars() {
    let root = std::env::temp_dir().join(format!(
        "defuddle-sidecar-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).expect("create scratch directory");
    let input = root.join("article.html");
    let output = root.join("article.md");
    let images = root.join("images");
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFAAH/q842iQAAAABJRU5ErkJggg==";
    fs::write(
        &input,
        format!(
            r#"<html><body><article><p>Image below.</p><img src="data:image/png;base64,{png}" data-src="https://example.com/remote.png"></article></body></html>"#
        ),
    )
    .expect("write input");

    let result = bin()
        .args([
            "--markdown",
            "--output",
            output.to_str().unwrap(),
            "--images-out",
            images.to_str().unwrap(),
            input.to_str().unwrap(),
        ])
        .output()
        .expect("run CLI");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let markdown = fs::read_to_string(&output).expect("read markdown");
    assert!(markdown.contains("Image below."), "{markdown}");
    assert!(markdown.contains("images/image-1.png"), "{markdown}");
    assert!(!markdown.contains("remote.png"), "{markdown}");
    assert!(!markdown.contains("data:image"), "{markdown}");
    let bytes = fs::read(images.join("image-1.png")).expect("read sidecar");
    assert!(bytes.starts_with(&[0x89, b'P', b'N', b'G']));

    fs::remove_dir_all(&root).expect("remove scratch directory");
}

fn inline_sidecar_scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "defuddle-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
    ));
    fs::create_dir(&root).expect("create scratch directory");
    root
}

fn inline_svg(fill: &str) -> (String, String) {
    let svg = format!("<svg xmlns='http://www.w3.org/2000/svg' width='36' height='36'><rect fill='{fill}'/></svg>");
    let uri: String = svg.bytes().map(|byte| format!("%{byte:02X}")).collect();
    (svg, format!("data:image/svg+xml,{uri}"))
}

#[test]
fn cli_keeps_different_inline_sidecars_in_a_shared_directory() {
    let root = inline_sidecar_scratch("shared-inline-sidecars");
    let input = root.join("article.html");
    let images = root.join("images");
    let red = inline_svg("red");
    let tan = inline_svg("tan");
    for (name, uri, expected_image) in [
        ("red", &red.1, "image-1.svg"),
        ("tan", &tan.1, "image-2.svg"),
        ("red-again", &red.1, "image-1.svg"),
    ] {
        fs::write(&input, format!(r#"<article><p>A sample illustration.</p><img src="{uri}" alt="Illustration"></article>"#)).unwrap();
        let output = root.join(format!("{name}.md"));
        bin().arg("--markdown").arg("--images-out").arg(&images)
            .arg("--output").arg(&output).arg(&input).assert().success();
        let markdown = fs::read_to_string(output).unwrap();
        assert!(markdown.contains(&format!("](images/{expected_image})")), "{markdown}");
    }
    assert_eq!(fs::read(images.join("image-1.svg")).unwrap(), red.0.as_bytes());
    assert_eq!(fs::read(images.join("image-2.svg")).unwrap(), tan.0.as_bytes());
    assert_eq!(fs::read_dir(images).unwrap().count(), 2);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn cli_resolves_remote_urls_without_rebasing_inline_sidecars() {
    let root = inline_sidecar_scratch("inline-sidecar-url-base");
    let input = root.join("article.html");
    let images = root.join("assets & photos");
    let nested = root.join("articles");
    fs::create_dir(&nested).unwrap();
    let (svg, uri) = inline_svg("green");
    fs::write(&input, format!(r#"<html><head><meta property="og:image" content="{uri}"><meta name="description" content="{uri}"></head>
        <body><article><p>Two illustrations and a <a href="notes.html">link to notes</a>.
        <a href="//defuddle-sidecar&#46;invalid/0000000000000000/image-1.svg/">Ordinary external link</a></p>
        <img src="{uri}" data-src="stale.jpg" alt="Local illustration">
        <img src="../assets%20%26%20photos/image-1.svg" alt="Remote illustration">"#)).unwrap();
    for (ext, flag, local, remote) in [
        ("html", "", r#"src="../assets%20%26%20photos/image-1.svg""#,
            r#"src="https://example.com/assets%20%26%20photos/image-1.svg""#),
        ("md", "--markdown", "](../assets%20%26%20photos/image-1.svg)",
            "](https://example.com/assets%20%26%20photos/image-1.svg)"),
    ] {
        let output = nested.join(format!("article.{ext}"));
        let mut command = bin();
        if !flag.is_empty() { command.arg(flag); }
        command.args(["--url", "https://example.com/posts/current", "--images-out"])
            .arg(&images).arg("--output").arg(&output).arg(&input).assert().success();
        let article = fs::read_to_string(output).unwrap();
        assert!(article.contains(local), "{article}");
        assert!(article.contains(remote), "{article}");
        assert!(article.contains("https://example.com/posts/notes.html"), "{article}");
        assert!(article.contains("https://defuddle-sidecar.invalid/0000000000000000/image-1.svg/"), "{article}");
        assert_eq!(article.matches("defuddle-sidecar.invalid").count(), 1, "{article}");
        assert!(!article.contains("stale.jpg"), "{article}");
    }
    let output = nested.join("article.json");
    bin().args(["--json", "--url", "https://example.com/posts/current", "--images-out"])
        .arg(&images).arg("--output").arg(&output).arg(&input).assert().success();
    let json = fs::read_to_string(output).unwrap();
    let parsed = deser_json::from_str::<deser_value::Value>(&json).unwrap();
    let fields = parsed.as_map().unwrap();
    assert_eq!(fields.get("image").and_then(|field| field.as_str()), Some("../assets%20%26%20photos/image-1.svg"));
    assert_eq!(json.matches("defuddle-sidecar.invalid").count(), 1, "{json}");

    let output = nested.join("property.txt");
    bin().args(["--property", "image", "--url", "https://example.com/posts/current", "--images-out"])
        .arg(&images).arg("--output").arg(&output).arg(&input).assert().success();
    assert_eq!(fs::read_to_string(output).unwrap().trim_end(), "../assets%20%26%20photos/image-1.svg");

    let output = nested.join("frontmatter.md");
    bin().args(["--frontmatter", "--markdown", "--url", "https://example.com/posts/current", "--images-out"])
        .arg(&images).arg("--output").arg(&output).arg(&input).assert().success();
    let frontmatter = fs::read_to_string(output).unwrap();
    assert!(frontmatter.contains("description: ../assets%20%26%20photos/image-1.svg\n"), "{frontmatter}");
    assert_eq!(frontmatter.matches("defuddle-sidecar.invalid").count(), 1, "{frontmatter}");
    assert_eq!(fs::read(images.join("image-1.svg")).unwrap(), svg.as_bytes());
    assert_eq!(fs::read_dir(images).unwrap().count(), 1);
    fs::remove_dir_all(root).unwrap();
}

#[cfg(unix)]
#[test]
fn cli_does_not_reuse_nonregular_inline_sidecars() {
    let root = inline_sidecar_scratch("nonregular-inline-sidecars");
    let input = root.join("article.html");
    let output = root.join("article.md");
    let images = root.join("images");
    fs::create_dir_all(images.join("image-1.svg")).unwrap();
    let (svg, uri) = inline_svg("red");
    fs::write(images.join("existing.svg"), &svg).unwrap();
    std::os::unix::fs::symlink("existing.svg", images.join("image-2.svg")).unwrap();
    #[cfg(target_os = "linux")]
    rustix::fs::mkfifoat(rustix::fs::CWD, images.join("image-3.svg"), rustix::fs::Mode::RUSR).unwrap();
    let saved_name = if cfg!(target_os = "linux") { "image-4.svg" } else { "image-3.svg" };
    fs::write(&input, format!(r#"<article><p>An illustration.</p><img src="{uri}" alt="Red"></article>"#)).unwrap();
    assert_cmd::Command::from_std(bin()).timeout(Duration::from_secs(10))
        .arg("--markdown").arg("--images-out").arg(&images)
        .arg("--output").arg(&output).arg(&input).assert().success();
    let article = fs::read_to_string(output).unwrap();
    assert!(article.contains(&format!("](images/{saved_name})")), "{article}");
    assert!(images.join("image-1.svg").is_dir());
    assert_eq!(fs::read_link(images.join("image-2.svg")).unwrap(), PathBuf::from("existing.svg"));
    assert_eq!(fs::read(images.join("existing.svg")).unwrap(), svg.as_bytes());
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::FileTypeExt;
        assert!(fs::symlink_metadata(images.join("image-3.svg")).unwrap().file_type().is_fifo());
    }
    assert_eq!(fs::read(images.join(saved_name)).unwrap(), svg.as_bytes());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn cli_refuses_inline_sidecar_output_overlap() {
    let root = inline_sidecar_scratch("inline-sidecar-overlap");
    let input = root.join("article.html");
    let output = root.join("image-1.svg");
    let (svg, uri) = inline_svg("red");
    fs::write(&output, &svg).unwrap();
    fs::write(&input, format!(r#"<article><p>An illustration.</p><img src="{uri}"></article>"#)).unwrap();
    bin().arg("--markdown").arg("--images-out").arg(&root)
        .arg("--output").arg(&output).arg(&input).assert().failure()
        .stderr(predicates::str::contains("output overlaps an image sidecar"));
    assert_eq!(fs::read(output).unwrap(), svg.as_bytes());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn cli_extracts_inline_svg_data_uris() {
    let root = std::env::temp_dir().join(format!(
        "defuddle-svg-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).expect("create scratch directory");
    let input = root.join("article.html");
    let output = root.join("article.md");
    let images = root.join("images");
    fs::write(
        &input,
        r#"<html><body><article><p>Spacers below.</p>
        <a href="https://example.com"><img src="data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='36' height='36'%3E%3C/svg%3E" alt="encoded spacer">Read</a>
        <img src="data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg" width="36" height="36"><rect fill-opacity="0"/></svg>" alt="raw spacer">
        </article></body></html>"#,
    )
    .expect("write input");

    let result = bin()
        .args([
            "--markdown",
            "--output",
            output.to_str().unwrap(),
            "--images-out",
            images.to_str().unwrap(),
            input.to_str().unwrap(),
        ])
        .output()
        .expect("run CLI");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );

    let markdown = fs::read_to_string(&output).expect("read markdown");
    assert!(markdown.contains("Spacers below."), "{markdown}");
    assert!(!markdown.contains("data:image"), "{markdown}");
    let sidecars: Vec<_> = fs::read_dir(&images)
        .expect("read images")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .collect();
    assert!(!sidecars.is_empty(), "{markdown}");
    for sidecar in sidecars {
        let bytes = fs::read(&sidecar).expect("read sidecar");
        assert!(bytes.starts_with(b"<svg"), "{}", sidecar.display());
    }

    fs::remove_dir_all(&root).expect("remove scratch directory");
}

#[test]
fn cli_leaves_oversize_inline_svg_untouched() {
    let root = std::env::temp_dir().join(format!(
        "defuddle-bigsvg-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root).expect("create scratch directory");
    let input = root.join("article.html");
    let output = root.join("article.md");
    let images = root.join("images");
    let padding = "path ".repeat(1200);
    fs::write(
        &input,
        format!(
            r#"<html><body><script>var icon = "data:image/svg+xml;utf8,<svg xmlns="http://www.w3.org/2000/svg" width="20">{padding}";</script><article><p>Article survives the oversized icon.</p></article><div>filler</div></svg></body></html>"#
        ),
    )
    .expect("write input");

    let result = bin()
        .args([
            "--markdown",
            "--output",
            output.to_str().unwrap(),
            "--images-out",
            images.to_str().unwrap(),
            input.to_str().unwrap(),
        ])
        .output()
        .expect("run CLI");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let markdown = fs::read_to_string(&output).expect("read markdown");
    assert!(
        markdown.contains("Article survives the oversized icon."),
        "{markdown}"
    );
    assert!(!markdown.contains("data:image"), "{markdown}");

    fs::remove_dir_all(&root).expect("remove scratch directory");
}

#[test]
fn cli_requires_output_with_images_out() {
    let result = assert_cmd::Command::from_std(bin())
        .args(["--markdown", "--images-out", "images", "-"])
        .write_stdin("<html><body><article><p>Text.</p></article></body></html>")
        .assert()
        .code(1);
    let stderr = String::from_utf8_lossy(&result.get_output().stderr);
    assert!(stderr.contains("--images-out requires --output FILE"), "{stderr}");
}

#[test]
fn bare_invocation_reads_piped_input() {
    let mut child = bin().stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).spawn().unwrap();
    child.stdin.take().unwrap().write_all(b"<html><body><article><p>Example content.</p></article></body></html>").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&output.stdout).contains("Example content."));
}
