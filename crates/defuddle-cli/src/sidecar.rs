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

struct DataUri {
    start: usize,
    end: usize,
    mime: String,
    payload: String,
}

fn find_data_uris(html: &str) -> Vec<DataUri> {
    let bytes = html.as_bytes();
    let marker = b"data:image/";
    let base64_marker = b";base64,";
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
        let Some(separator) = bytes[mime_start..]
            .windows(base64_marker.len())
            .position(|window| window == base64_marker)
        else {
            search = mime_start;
            continue;
        };
        let mime = &html[mime_start..mime_start + separator];
        if mime.is_empty() || mime.bytes().any(|byte| byte.is_ascii_whitespace()) {
            search = mime_start;
            continue;
        }
        let payload_start = mime_start + separator + base64_marker.len();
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
            payload: html[payload_start..payload_end].to_string(),
        });
        search = payload_end.max(start + 1);
    }
    found
}

pub(crate) fn prepare_sidecars(
    html: &str,
    images_dir: &Path,
    output_path: &Path,
) -> Result<String, String> {
    fs::create_dir_all(images_dir).map_err(|error| format!("Cannot create image directory: {error}"))?;
    let output_parent = output_path.parent().unwrap_or_else(|| Path::new("."));
    let mut seen: FxHashMap<Vec<u8>, String> = FxHashMap::default();
    let mut output = String::with_capacity(html.len());
    let mut cursor = 0;
    let mut index = 0;
    for uri in find_data_uris(html) {
        let Ok(decoded) = decode_base64(&uri.payload) else {
            continue;
        };
        if decoded.is_empty() {
            continue;
        }
        let replacement = if let Some(existing) = seen.get(&decoded) {
            existing.clone()
        } else {
            index += 1;
            let name = format!("image-{index}.{}", extension_for(&uri.mime));
            let destination = images_dir.join(&name);
            if !destination.exists() {
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&destination)
                    .map_err(|error| format!("Cannot create sidecar image: {error}"))?;
                file.write_all(&decoded)
                    .map_err(|error| format!("Cannot write sidecar image: {error}"))?;
            }
            let relative = relative_path(&destination, output_parent)
                .to_string_lossy()
                .replace('\\', "/");
            seen.insert(decoded, relative.clone());
            relative
        };
        output.push_str(&html[cursor..uri.start]);
        output.push_str(&replacement);
        cursor = uri.end;
    }
    output.push_str(&html[cursor..]);
    Ok(rewrite_img_tags(&output))
}
