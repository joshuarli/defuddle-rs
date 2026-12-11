use std::env;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use rustc_hash::FxHashMap;

const BASE64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

const LAZY_ATTRIBUTES: [&str; 7] = [
    "data-src",
    "data-original",
    "data-lazy-src",
    "data-original-src",
    "data-srcset",
    "data-lazy-srcset",
    "data-image-loader",
];

fn decode_base64(payload: &str) -> Result<Vec<u8>, String> {
    let mut values = Vec::with_capacity(payload.len());
    for byte in payload.bytes() {
        if byte == b'=' {
            values.push(64u32);
        } else if byte.is_ascii_whitespace() {
            continue;
        } else if let Some(value) = BASE64_ALPHABET.iter().position(|&candidate| candidate == byte) {
            values.push(value as u32);
        } else {
            return Err("invalid base64 payload".to_string());
        }
    }
    while values.len() % 4 != 0 {
        values.push(64u32);
    }
    let mut decoded = Vec::with_capacity(values.len() / 4 * 3);
    for chunk in values.chunks(4) {
        let first = chunk[0];
        let second = chunk[1];
        let third = chunk[2];
        let fourth = chunk[3];
        if first == 64 || second == 64 {
            return Err("invalid base64 padding".to_string());
        }
        let combined = (first << 18) | (second << 12) | (third << 6) | fourth;
        decoded.push((combined >> 16) as u8);
        if third != 64 {
            decoded.push((combined >> 8) as u8);
        }
        if fourth != 64 {
            if third == 64 {
                return Err("invalid base64 padding".to_string());
            }
            decoded.push(combined as u8);
        }
    }
    Ok(decoded)
}

fn extension_for(mime: &str) -> &str {
    match mime.to_ascii_lowercase().as_str() {
        "jpeg" | "jpg" => "jpg",
        "png" => "png",
        "webp" => "webp",
        "avif" => "avif",
        "gif" => "gif",
        "x-icon" => "ico",
        "svg+xml" => "svg",
        _ => "bin",
    }
}

fn absolutize(path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|error| format!("Cannot resolve working directory: {error}"))
            .unwrap_or_default()
            .join(path)
    }
}

fn relative_path(target: &Path, base: &Path) -> PathBuf {
    let target = absolutize(target);
    let base = absolutize(base);
    let target_components: Vec<_> = target.components().collect();
    let base_components: Vec<_> = base.components().collect();
    let common = target_components
        .iter()
        .zip(base_components.iter())
        .take_while(|(left, right)| left == right)
        .count();
    let mut result = PathBuf::new();
    for component in &base_components[common..] {
        if matches!(component, Component::Normal(_)) {
            result.push("..");
        }
    }
    for component in &target_components[common..] {
        result.push(component.as_os_str());
    }
    result
}

fn neutralize_lazy_attributes(tag: &str) -> String {
    let mut result = tag.to_string();
    for attribute in LAZY_ATTRIBUTES {
        let renamed = format!("x-defuddle-{attribute}");
        result = result.replace(attribute, &renamed);
        let upper = attribute.to_ascii_uppercase();
        let renamed_upper = renamed.to_ascii_uppercase();
        result = result.replace(&upper, &renamed_upper);
    }
    result
}

fn rewrite_img_tags(html: &str) -> String {
    let bytes = html.as_bytes();
    let mut result = String::with_capacity(html.len());
    let mut cursor = 0;
    let mut search = 0;
    while search + 3 < bytes.len() {
        let window = &bytes[search..search + 4];
        if !window.eq_ignore_ascii_case(b"<img") {
            search += 1;
            continue;
        }
        let end = bytes[search..]
            .iter()
            .position(|&byte| byte == b'>')
            .map(|offset| search + offset + 1)
            .unwrap_or(bytes.len());
        result.push_str(&html[cursor..search]);
        result.push_str(&neutralize_lazy_attributes(&html[search..end]));
        cursor = end;
        search = end;
    }
    result.push_str(&html[cursor..]);
    result
}

enum DataUriPayload {
    Base64(String),
    Bytes(Vec<u8>),
}

struct DataUri {
    start: usize,
    end: usize,
    mime: String,
    payload: DataUriPayload,
}

fn percent_decode(payload: &str) -> Vec<u8> {
    let bytes = payload.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let high = (bytes[index + 1] as char).to_digit(16);
            let low = (bytes[index + 2] as char).to_digit(16);
            if let (Some(high), Some(low)) = (high, low) {
                decoded.push((high * 16 + low) as u8);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    decoded
}

fn find_svg_payload(html: &str, start: usize) -> Option<(usize, Vec<u8>)> {
    let rest = &html[start..];
    let mut limit = rest.len().min(4096);
    while !rest.is_char_boundary(limit) {
        limit -= 1;
    }
    let window = &rest[..limit];
    if let Some(tail) = window.strip_prefix('<') {
        if tail.contains('\\') {
            return None;
        }
        let lowered = window.to_ascii_lowercase();
        let close = lowered.find("</svg")?;
        let end = window[close..].find('>')? + close + 1;
        return Some((start + end, window.as_bytes()[..end].to_vec()));
    }
    let end = window
        .find(|character: char| {
            character.is_whitespace() || matches!(character, '"' | '\'' | ')' | '>' | '<')
        })
        .unwrap_or(window.len());
    let decoded = percent_decode(&window[..end]);
    if decoded.contains(&b'\\') {
        return None;
    }
    let text = String::from_utf8_lossy(&decoded).trim().to_ascii_lowercase();
    if !text.starts_with("<svg") || !text.ends_with('>') {
        return None;
    }
    Some((start + end, decoded))
}

fn find_data_uris(html: &str) -> Vec<DataUri> {
    let bytes = html.as_bytes();
    let marker = b"data:image/";
    let mut found = Vec::new();
    let mut search = 0;
    while search + marker.len() <= bytes.len() {
        let Some(offset) = bytes[search..]
            .windows(marker.len())
            .position(|window| window.eq_ignore_ascii_case(marker))
        else {
            break;
        };
        let start = search + offset;
        let mime_start = start + marker.len();
        let window_end = bytes.len().min(mime_start + 128);
        let Some(comma_offset) = bytes[mime_start..window_end]
            .iter()
            .position(|&byte| byte == b',')
        else {
            search = mime_start;
            continue;
        };
        let comma = mime_start + comma_offset;
        let header = &html[mime_start..comma];
        if header.is_empty()
            || header
                .bytes()
                .any(|byte| byte.is_ascii_whitespace() || matches!(byte, b'"' | b'\'' | b'<'))
        {
            search = mime_start;
            continue;
        }
        let (mime, parameters) = header.split_once(';').unwrap_or((header, ""));
        let payload_start = comma + 1;
        if parameters.eq_ignore_ascii_case("base64") {
            let mut payload_end = payload_start;
            while payload_end < bytes.len()
                && (bytes[payload_end].is_ascii_alphanumeric()
                    || bytes[payload_end] == b'+'
                    || bytes[payload_end] == b'/'
                    || bytes[payload_end] == b'=')
            {
                payload_end += 1;
            }
            found.push(DataUri {
                start,
                end: payload_end,
                mime: mime.to_string(),
                payload: DataUriPayload::Base64(html[payload_start..payload_end].to_string()),
            });
            search = payload_end.max(start + 1);
            continue;
        }
        if mime.to_ascii_lowercase().ends_with("svg+xml")
            && let Some((end, payload)) = find_svg_payload(html, payload_start)
        {
            found.push(DataUri {
                start,
                end,
                mime: mime.to_string(),
                payload: DataUriPayload::Bytes(payload),
            });
            search = end.max(start + 1);
            continue;
        }
        search = mime_start;
    }
    found
}

struct SidecarFiles<'a> {
    directory: &'a Path,
    output_parent: &'a Path,
    seen: FxHashMap<Vec<u8>, String>,
    verify_existing: bool,
}

impl<'a> SidecarFiles<'a> {
    fn new(directory: &'a Path, output: &'a Path, verify_existing: bool) -> Result<Self, String> {
        fs::create_dir_all(directory).map_err(|error| format!("Cannot create image directory: {error}"))?;
        Ok(Self {
            directory,
            output_parent: output.parent().unwrap_or_else(|| Path::new(".")),
            seen: FxHashMap::default(),
            verify_existing,
        })
    }

    fn save(&mut self, bytes: Vec<u8>, extension: &str) -> Result<String, String> {
        if let Some(path) = self.seen.get(&bytes) {
            return Ok(path.clone());
        }
        let name = format!("image-{}.{extension}", self.seen.len() + 1);
        let destination = self.directory.join(name);
        if self.verify_existing || !destination.exists() {
            match OpenOptions::new().write(true).create_new(true).open(&destination) {
                Ok(mut file) => file.write_all(&bytes)
                    .map_err(|error| format!("Cannot write sidecar image: {error}"))?,
                Err(error) if self.verify_existing && error.kind() == std::io::ErrorKind::AlreadyExists => {
                    let matches = fs::symlink_metadata(&destination).is_ok_and(|info| {
                        info.is_file() && info.len() == bytes.len() as u64
                            && fs::read(&destination).is_ok_and(|existing| existing == bytes)
                    });
                    if !matches {
                        return Err(format!("Sidecar image already exists with different contents: {}", destination.display()));
                    }
                }
                Err(error) => return Err(format!("Cannot create sidecar image: {error}")),
            }
        }
        let relative = relative_path(&destination, self.output_parent)
            .to_string_lossy()
            .replace('\\', "/");
        let relative = if self.verify_existing { encode_local_url(&relative) } else { relative };
        self.seen.insert(bytes, relative.clone());
        Ok(relative)
    }

    fn inline(&mut self, html: &str) -> Result<String, String> {
        let mut output = String::with_capacity(html.len());
        let mut cursor = 0;
        for uri in find_data_uris(html) {
            let bytes = match &uri.payload {
                DataUriPayload::Base64(payload) => match decode_base64(payload) {
                    Ok(decoded) => decoded,
                    Err(_) => continue,
                },
                DataUriPayload::Bytes(payload) => payload.clone(),
            };
            if bytes.is_empty() {
                continue;
            }
            let path = self.save(bytes, extension_for(&uri.mime))?;
            output.push_str(&html[cursor..uri.start]);
            output.push_str(&path);
            cursor = uri.end;
        }
        output.push_str(&html[cursor..]);
        Ok(rewrite_img_tags(&output))
    }
}

fn encode_local_url(path: &str) -> String {
    use std::fmt::Write as _;
    let mut url = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'-' | b'_' | b'.' | b'~') {
            url.push(char::from(byte));
        } else {
            let _ = write!(url, "%{byte:02X}");
        }
    }
    url
}

pub(crate) fn prepare_sidecars(
    html: &str,
    images_dir: &Path,
    output_path: &Path,
) -> Result<String, String> {
    SidecarFiles::new(images_dir, output_path, false)?.inline(html)
}

pub(crate) fn prepare_onefile_sidecars(
    html: &str,
    archive: &rawzip::ZipSliceArchive<&[u8]>,
    metadata: &deser_value::Map,
    images_dir: &Path,
    output_path: &Path,
) -> Result<(String, FxHashMap<String, String>), String> {
    const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;
    let mut files = SidecarFiles::new(images_dir, output_path, true)?;
    let html = files.inline(html)?;
    let mut paths: FxHashMap<_, _> = files.seen.values().map(|path| (path.clone(), path.clone())).collect();
    let declared: FxHashMap<_, _> = metadata.get("entries").and_then(|value| value.as_seq())
        .into_iter().flatten()
        .filter_map(|item| {
            let item = item.as_map()?;
            let name = item.get("name")?.as_str()?;
            let (index, suffix) = name.strip_prefix("resources/")?.split_once('.')?;
            if index.is_empty() || index.len() > 10 || !index.bytes().all(|b| b.is_ascii_digit())
                || suffix.is_empty() || suffix.len() > 8 || !suffix.bytes().all(|b| b.is_ascii_alphanumeric())
            {
                return None;
            }
            let extension = match item.get("mime")?.as_str()? {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/gif" => "gif",
                "image/webp" => "webp",
                "image/avif" => "avif",
                "image/x-icon" => "ico",
                "image/bmp" => "bmp",
                _ => return None,
            };
            Some((name.as_bytes(), (name, extension)))
        })
        .collect();
    let mut remaining = MAX_IMAGE_BYTES;
    let mut entries = archive.entries();
    while let Some(entry) = entries.next_entry().map_err(|error| format!("Cannot read Onefile archive: {error}"))? {
        let Some(&(name, extension)) = declared.get(entry.file_path().as_ref()) else { continue };
        if paths.contains_key(name) {
            return Err(format!("Duplicate Onefile image entry: {name}"));
        }
        if entry.wayfinder().uncompressed_size_hint() > remaining {
            return Err(format!("Onefile images exceed {MAX_IMAGE_BYTES} bytes"));
        }
        let bytes = super::read_archive_entry(archive, entry.wayfinder(), entry.compression_method())
            .map_err(|error| format!("Cannot read Onefile image {name}: {error}"))?;
        remaining = remaining.checked_sub(bytes.len() as u64)
            .ok_or_else(|| format!("Onefile images exceed {MAX_IMAGE_BYTES} bytes"))?;
        if !bytes.is_empty() {
            paths.insert(name.to_string(), files.save(bytes, extension)?);
        }
    }
    Ok((html, paths))
}
