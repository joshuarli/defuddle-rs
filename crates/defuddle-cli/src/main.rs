use std::fs;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process;

use rustc_hash::FxHashMap;

mod sidecar;

#[cfg(feature = "alloc-profile")]
#[global_allocator]
static ALLOCATOR: dhat::Alloc = dhat::Alloc;

#[derive(Clone, Copy)]
enum OptionKind {
    Markdown, Json, Frontmatter, Property, Output, ImagesOut, Url, Debug, Extractor, Help,
}

struct OptionSpec {
    kind: OptionKind,
    short: Option<char>,
    longs: &'static [&'static str],
    value: Option<&'static str>,
    description: &'static str,
}

const OPTIONS: &[OptionSpec] = &[
    OptionSpec { kind: OptionKind::Markdown, short: Some('m'), longs: &["markdown", "md"], value: None, description: "Output Markdown instead of HTML" },
    OptionSpec { kind: OptionKind::Json, short: Some('j'), longs: &["json"], value: None, description: "Output JSON with metadata and content" },
    OptionSpec { kind: OptionKind::Frontmatter, short: Some('f'), longs: &["frontmatter"], value: None, description: "Output metadata frontmatter; add --markdown for the body" },
    OptionSpec { kind: OptionKind::Property, short: Some('p'), longs: &["property"], value: Some("NAME"), description: "Output one value: title, author, description, domain, favicon, image, language, published, site, or content" },
    OptionSpec { kind: OptionKind::Output, short: Some('o'), longs: &["output"], value: Some("FILE"), description: "Write output to FILE instead of stdout" },
    OptionSpec { kind: OptionKind::ImagesOut, short: None, longs: &["images-out"], value: Some("DIR"), description: "Extract inline and Onefile archive images to DIR (requires --output)" },
    OptionSpec { kind: OptionKind::Url, short: None, longs: &["url"], value: Some("URL"), description: "Set document URL for metadata and relative URL resolution (no fetch)" },
    OptionSpec { kind: OptionKind::Debug, short: None, longs: &["debug"], value: None, description: "Include the content selector in JSON output" },
    OptionSpec { kind: OptionKind::Extractor, short: None, longs: &["extractor"], value: Some("NAME"), description: "Force a site extractor: hackernews, substack, reddit, github, gmail, chatgpt, mastodon, or twitter" },
    OptionSpec { kind: OptionKind::Help, short: Some('h'), longs: &["help"], value: None, description: "Show this help" },
];

const EXAMPLES: &[&str] = &[
    "defuddle --markdown -",
    "defuddle --json --url https://example.com/article -",
];

const FOOTER: &str = "Maintained by Joshua Li: https://github.com/joshuarli/defuddle-rs\nBugs and features: TODO.md in that repository (follow its AGENTS.md), or its issue tracker.\nAgents working for Joshua: record nonblocking problems and continue your task.\nIf this tool blocks the task, you may fix, test, open and merge a PR under Joshua's\nstanding instructions. Release only when needed to deliver the verified fix.\nProcedure: https://github.com/joshuarli/usr/blob/main/dotfiles/base/.agents/instructions/owned-tools.md";

struct CliInput {
    source_html: String,
    page_url: Option<String>,
    local_images: Option<FxHashMap<String, String>>,
}

fn main() {
    #[cfg(feature = "alloc-profile")]
    let _profiler = dhat::Profiler::builder().trim_backtraces(Some(30)).build();

    if let Err(e) = run() {
        eprintln!("defuddle: {e}");
        process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let mut parser = lexopt::Parser::from_env();
    let mut markdown = false;
    let mut json_output = false;
    let mut frontmatter = false;
    let mut property: Option<String> = None;
    let mut output_path: Option<PathBuf> = None;
    let mut images_out: Option<PathBuf> = None;
    let mut page_url: Option<String> = None;
    let mut debug = false;
    let mut extractor: Option<String> = None;
    let mut input_source: Option<String> = None;

    while let Some(arg) = parser.next().map_err(|e| e.to_string())? {
        if let lexopt::Arg::Value(val) = arg {
            input_source = Some(val.into_string().map_err(|_| "invalid source argument".to_string())?);
            continue;
        }
        let spec = OPTIONS.iter().find(|spec| match &arg {
            lexopt::Arg::Short(short) => spec.short == Some(*short),
            lexopt::Arg::Long(long) => spec.longs.contains(long),
            lexopt::Arg::Value(_) => false,
        }).ok_or_else(|| format!("unexpected argument: {arg:?}"))?;
        match spec.kind {
            OptionKind::Markdown => markdown = true,
            OptionKind::Json => json_output = true,
            OptionKind::Frontmatter => frontmatter = true,
            OptionKind::Property => {
                property = Some(parser.value().map_err(|e| e.to_string())?.into_string().map_err(|_| "invalid property value".to_string())?);
            }
            OptionKind::Output => {
                output_path = Some(PathBuf::from(parser.value().map_err(|e| e.to_string())?.to_str().ok_or("invalid output path")?));
            }
            OptionKind::ImagesOut => {
                images_out = Some(PathBuf::from(parser.value().map_err(|e| e.to_string())?.to_str().ok_or("invalid image directory")?));
            }
            OptionKind::Url => {
                page_url = Some(parser.value().map_err(|e| e.to_string())?.into_string().map_err(|_| "invalid url value".to_string())?);
            }
            OptionKind::Debug => debug = true,
            OptionKind::Extractor => {
                extractor = Some(parser.value().map_err(|e| e.to_string())?.into_string().map_err(|_| "invalid extractor value".to_string())?);
            }
            OptionKind::Help => {
                print_help();
                return Ok(());
            }
        }
    }

    if images_out.is_some() && output_path.is_none() {
        return Err("--images-out requires --output FILE so sidecar paths can be relative".to_string());
    }

    if let Some(ref source) = input_source
        && defuddle::is_absolute_url(source)
    {
        return Err(
                "The defuddle CLI does not fetch URLs. Pass a local HTML file path or pipe HTML via stdin.\n\
                 Use --url <url> to set the document URL for metadata and relative URL resolution."
                    .to_string(),
            );
    }

    let sidecar_paths = images_out.as_deref().zip(output_path.as_deref());
    let mut cli_input = read_cli_input(&input_source, sidecar_paths)?;
    if page_url.is_none() {
        page_url = cli_input.page_url;
    }
    let inline_sidecars = if let Some((images_dir, output)) = sidecar_paths
        && cli_input.local_images.is_none()
    {
        let (rewritten, paths) = sidecar::prepare_sidecars(
            &cli_input.source_html, images_dir, output, page_url.as_deref(),
        )?;
        cli_input.source_html = rewritten;
        Some(paths)
    } else {
        None
    };

    let options = defuddle::DefuddleOptions {
        url: page_url,
        debug,
        extractor,
        separate_markdown: markdown,
        ..Default::default()
    };

    let parsed_page = match &cli_input.local_images {
        Some(images) => defuddle::parse_html_with_local_images(&cli_input.source_html, options, images),
        None => defuddle::parse_html(&cli_input.source_html, options),
    }
    .map_err(|e| format!("Parse error: {e}"))?;
    eprintln!(
        "defuddle: detected extractor: {}",
        parsed_page.extractor_type.as_deref().unwrap_or("generic")
    );

    let property_value = match property.as_deref() {
        Some(prop) => Some(match prop {
            "title" => &parsed_page.title,
            "author" => &parsed_page.author,
            "description" => &parsed_page.description,
            "domain" => &parsed_page.domain,
            "favicon" => &parsed_page.favicon,
            "image" => &parsed_page.image,
            "language" => &parsed_page.language,
            "published" => &parsed_page.published,
            "site" => &parsed_page.site,
            "content" => &parsed_page.content,
            other => return Err(format!("unknown property: {other}")),
        }),
        None => None,
    };

    let out: Box<dyn Write> = if let Some(ref path) = output_path {
        Box::new(fs::File::create(path).map_err(|e| format!("Cannot open output file: {e}"))?)
    } else {
        Box::new(io::stdout())
    };

    if let Some(value) = property_value {
        let mut out = out;
        writeln!(out, "{}", sidecar::restore_inline(value, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        return Ok(());
    }

    if json_output {
        let mut out = out;
        let json = deser_json::to_string(&parsed_page).map_err(|e| e.to_string())?;
        writeln!(out, "{}", sidecar::restore_inline(&json, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        return Ok(());
    }

    if frontmatter {
        let mut out = out;
        writeln!(out, "---").map_err(|e| e.to_string())?;
        writeln!(out, "title: {}", sidecar::restore_inline(&parsed_page.title, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        writeln!(out, "author: {}", sidecar::restore_inline(&parsed_page.author, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        if !parsed_page.description.is_empty() {
            writeln!(out, "description: {}", sidecar::restore_inline(&parsed_page.description, inline_sidecars.as_ref()))
                .map_err(|e| e.to_string())?;
        }
        writeln!(out, "site: {}", sidecar::restore_inline(&parsed_page.site, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        if !parsed_page.published.is_empty() {
            writeln!(out, "published: {}", sidecar::restore_inline(&parsed_page.published, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        }
        writeln!(out, "language: {}", parsed_page.language).map_err(|e| e.to_string())?;
        writeln!(out, "domain: {}", sidecar::restore_inline(&parsed_page.domain, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        writeln!(out, "---").map_err(|e| e.to_string())?;
        if markdown && let Some(ref md) = parsed_page.content_markdown {
            write!(out, "{}", sidecar::restore_inline(md, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let mut out = out;
    if markdown {
        if let Some(ref md) = parsed_page.content_markdown {
            write!(out, "{}", sidecar::restore_inline(md, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
        }
    } else {
        write!(out, "{}", sidecar::restore_inline(&parsed_page.content, inline_sidecars.as_ref())).map_err(|e| e.to_string())?;
    }

    Ok(())
}

fn read_cli_input(
    input_source: &Option<String>,
    sidecar_paths: Option<(&Path, &Path)>,
) -> Result<CliInput, String> {
    let bytes = match input_source {
        Some(path) if path == "-" || path.is_empty() => {
            let mut buf = Vec::new();
            io::stdin()
                .read_to_end(&mut buf)
                .map_err(|e| format!("Cannot read stdin: {e}"))?;
            buf
        }
        Some(path) => fs::read(path).map_err(|e| format!("Cannot read file {path}: {e}"))?,
        None => {
            if io::stdin().is_terminal() {
                return Err("No input provided. Pass an HTML file path, `-` for stdin, or pipe HTML to stdin.".to_string());
            }
            let mut buf = Vec::new();
            io::stdin()
                .read_to_end(&mut buf)
                .map_err(|e| format!("Cannot read stdin: {e}"))?;
            buf
        }
    };

    if is_single_file_cli_archive(&bytes) {
        return read_single_file_cli_archive(&bytes);
    }
    if is_onefile_archive(&bytes) {
        if let Some((_, output)) = sidecar_paths {
            if output.is_symlink() {
                return Err("Onefile output cannot be a symbolic link".to_string());
            }
            if let Some(source) = input_source.as_deref().filter(|path| !path.is_empty() && *path != "-")
                && sidecar::same_destination(Path::new(source), output)
            {
                return Err("Cannot replace the Onefile input archive with its output".to_string());
            }
        }
        return read_onefile_archive(&bytes, sidecar_paths);
    }

    let source_html =
        String::from_utf8(bytes).map_err(|e| format!("Input is not valid UTF-8: {e}"))?;
    Ok(CliInput {
        source_html,
        page_url: None,
        local_images: None,
    })
}

fn is_onefile_archive(bytes: &[u8]) -> bool {
    let marker = b"onefile-metadata";
    bytes.windows(marker.len()).any(|window| window == marker)
        && (bytes.windows(4).any(|window| window == b"PK\x03\x04")
            || bytes.windows(4).any(|window| window == b"PK\x05\x06"))
}

fn read_onefile_archive(bytes: &[u8], sidecar_paths: Option<(&Path, &Path)>) -> Result<CliInput, String> {
    let archive = rawzip::ZipArchive::from_slice(bytes)
        .map_err(|e| format!("Cannot read Onefile archive: {e}"))?;
    let (wayfinder, method) = find_archive_entry(&archive, "metadata.json")
        .map_err(|e| format!("Cannot read Onefile archive: {e}"))?
        .ok_or("Onefile archive does not contain metadata.json")?;
    let contents = read_archive_entry(&archive, wayfinder, method)
        .map_err(|e| format!("Cannot read Onefile metadata.json: {e}"))?;
    let text = String::from_utf8(contents)
        .map_err(|e| format!("Onefile metadata.json is not valid UTF-8: {e}"))?;
    let value = deser_json::from_str::<deser_value::Value>(&text)
        .map_err(|e| format!("Onefile metadata.json is invalid: {e}"))?;
    let object = value
        .as_map()
        .ok_or("Onefile metadata.json is not an object")?;
    let prefix_length = object
        .get("prefixLength")
        .and_then(|value| value.as_u64())
        .ok_or("Onefile metadata.json has no prefixLength")? as usize;
    if prefix_length > bytes.len() {
        return Err("Onefile prefixLength exceeds archive size".to_string());
    }
    let page_url = object
        .get("sourceUrl")
        .and_then(|value| value.as_str())
        .filter(|url| !url.is_empty())
        .map(str::to_string);

    let mut html = &bytes[..prefix_length];
    for wrapper in [
        "<!--",
        "<script type=\"onefile-data\">",
        "<style type=\"onefile-data\">",
        "<noframes>",
        "<noembed>",
        "<iframe>",
    ] {
        if html.ends_with(wrapper.as_bytes()) {
            html = &html[..html.len() - wrapper.len()];
            break;
        }
    }
    let mut source_html =
        String::from_utf8(html.to_vec()).map_err(|e| format!("Input is not valid UTF-8: {e}"))?;
    let local_images = if let Some((images_dir, output)) = sidecar_paths {
        let (rewritten, paths) = sidecar::prepare_onefile_sidecars(&source_html, &archive, object, images_dir, output)?;
        source_html = rewritten;
        Some(paths)
    } else {
        None
    };
    Ok(CliInput {
        source_html,
        page_url,
        local_images,
    })
}

fn is_single_file_cli_archive(bytes: &[u8]) -> bool {
    bytes
        .windows(b"data-sfz".len())
        .any(|window| window == b"data-sfz")
        && bytes
            .windows(b"sfz-extra-data".len())
            .any(|window| window == b"sfz-extra-data")
        && bytes
            .windows(4)
            .any(|window| window == b"PK\x03\x04" || window == b"PK\x05\x06")
}

fn read_single_file_cli_archive(bytes: &[u8]) -> Result<CliInput, String> {
    let archive = rawzip::ZipArchive::from_slice(bytes)
        .map_err(|e| format!("Cannot read SingleFile ZIP archive: {e}"))?;

    let (index_name, archive_url) = {
        let manifest = find_archive_entry(&archive, "manifest.json")
            .ok()
            .flatten()
            .and_then(|(wayfinder, method)| {
                let bytes = read_archive_entry(&archive, wayfinder, method).ok()?;
                let contents = String::from_utf8(bytes).ok()?;
                let value = deser_json::from_str::<deser_value::Value>(&contents).ok()?;
                let object = value.as_map()?;
                let index_name = object
                    .get("indexFilename")
                    .and_then(|value| value.as_str())
                    .map_or_else(|| "index.html".to_string(), str::to_string);
                let archive_url = object
                    .get("originalUrl")
                    .and_then(|value| value.as_str())
                    .filter(|value| !value.is_empty())
                    .map(str::to_string);
                Some((index_name, archive_url))
            });

        manifest.unwrap_or_else(|| ("index.html".to_string(), None))
    };

    let (wayfinder, method) = find_archive_entry(&archive, &index_name)
        .map_err(|e| format!("Cannot read SingleFile ZIP archive: {e}"))?
        .ok_or_else(|| format!("SingleFile archive does not contain {index_name}"))?;
    let html_bytes = read_archive_entry(&archive, wayfinder, method)
        .map_err(|e| format!("Cannot read {index_name} from SingleFile archive: {e}"))?;
    let source_html = String::from_utf8(html_bytes)
        .map_err(|e| format!("SingleFile index is not valid UTF-8: {e}"))?;

    Ok(CliInput {
        source_html,
        page_url: archive_url,
        local_images: None,
    })
}

fn find_archive_entry(
    archive: &rawzip::ZipSliceArchive<&[u8]>,
    name: &str,
) -> Result<Option<(rawzip::ZipArchiveEntryWayfinder, rawzip::CompressionMethod)>, rawzip::Error>
{
    let mut entries = archive.entries();
    while let Some(entry) = entries.next_entry()? {
        if entry.file_path().as_ref() == name.as_bytes() {
            return Ok(Some((entry.wayfinder(), entry.compression_method())));
        }
    }
    Ok(None)
}

const MAX_ARCHIVE_ENTRY_BYTES: u64 = 32 * 1024 * 1024;

fn read_archive_entry(
    archive: &rawzip::ZipSliceArchive<&[u8]>,
    wayfinder: rawzip::ZipArchiveEntryWayfinder,
    method: rawzip::CompressionMethod,
) -> Result<Vec<u8>, String> {
    read_archive_entry_with_limit(archive, wayfinder, method, MAX_ARCHIVE_ENTRY_BYTES)
}

fn read_archive_entry_with_limit(
    archive: &rawzip::ZipSliceArchive<&[u8]>,
    wayfinder: rawzip::ZipArchiveEntryWayfinder,
    method: rawzip::CompressionMethod,
    limit: u64,
) -> Result<Vec<u8>, String> {
    if wayfinder.uncompressed_size_hint() > limit {
        return Err(format!("archive entry exceeds {limit} byte limit"));
    }
    let entry = archive
        .get_entry(wayfinder)
        .map_err(|error| error.to_string())?;
    let data = entry.data();
    let decoder: Box<dyn Read + '_> = if method == rawzip::CompressionMethod::STORE {
        Box::new(data)
    } else if method == rawzip::CompressionMethod::DEFLATE {
        Box::new(flate2::read::DeflateDecoder::new(data))
    } else {
        return Err(format!("unsupported compression method: {method:?}"));
    };
    read_with_limit(entry.verifying_reader(decoder), limit)
}

fn read_with_limit(reader: impl Read, limit: u64) -> Result<Vec<u8>, String> {
    let mut contents = Vec::new();
    reader
        .take(limit + 1)
        .read_to_end(&mut contents)
        .map_err(|error| error.to_string())?;
    if contents.len() as u64 > limit {
        return Err(format!("archive entry exceeds {limit} byte limit"));
    }
    Ok(contents)
}

fn print_help() {
    println!("defuddle - HTML article extraction\n\nUsage: defuddle [OPTIONS] [SOURCE]\n\nSOURCE (optional):\n  HTML file, SingleFile ZIP or Onefile .u.zip.html archive; - reads stdin. If omitted, reads stdin\n  when it is not a terminal. Absolute URLs are not fetched.\n\nOptions:");
    for spec in OPTIONS {
        let mut names = Vec::new();
        if let Some(short) = spec.short {
            names.push(format!("-{short}"));
        }
        names.extend(spec.longs.iter().map(|long| format!("--{long}")));
        let mut label = names.join(", ");
        if let Some(value) = spec.value {
            label.push_str(&format!(" <{value}>"));
        }
        println!("  {label}\n      {}", spec.description);
    }
    println!("\nDefaults: cleaned HTML to stdout; extractor selected automatically.\nEnvironment: DEFUDDLE_PROFILE=1 enables phase timings.\n\nExamples:");
    for example in EXAMPLES {
        println!("  {example}");
    }
    println!("\n{FOOTER}");
}

#[cfg(test)]
mod tests {
    use super::{OPTIONS, read_with_limit};
    use std::io::Cursor;

    #[test]
    fn bounded_read_stops_after_one_extra_byte() {
        let mut source = Cursor::new(b"abcdefghij");
        assert!(read_with_limit(&mut source, 4).is_err());
        assert_eq!(source.position(), 5);
        assert_eq!(read_with_limit(b"abcd".as_slice(), 4).unwrap(), b"abcd");
    }

    #[test]
    fn option_names_are_unique() {
        let mut shorts = Vec::new();
        let mut longs = Vec::new();
        for spec in OPTIONS {
            if let Some(short) = spec.short {
                assert!(!shorts.contains(&short));
                shorts.push(short);
            }
            for long in spec.longs {
                assert!(!longs.contains(&long));
                longs.push(long);
            }
        }
    }
}
