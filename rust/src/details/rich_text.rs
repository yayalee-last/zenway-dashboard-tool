use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use ammonia::Builder;
use base64::{Engine, engine::general_purpose::STANDARD};
use futures::{StreamExt, stream};
use regex::{Captures, Regex};
use reqwest::Url;
use serde_json::{Value, json};

use super::{Zentao, files, text, user_name, valid_id};

const MAX_IMAGE_BYTES: usize = 4 * 1024 * 1024;
const MAX_IMAGES: usize = 12;

// Only generated placeholders in the sanitizer's serialized output are expanded.
// Untrusted markup never goes through a regex-based HTML sanitizer.
static IMAGE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"<img(?: src="zt-file-([0-9]+)")?>"#).unwrap());
static FILE_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)/(?:file-read-([0-9]+)(?:\.[a-z0-9]+)?|api\.php/v1/files/([0-9]+))$").unwrap()
});
static TIMESTAMP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}:\d{2},?\s*").unwrap());

fn image_id(url: &Url) -> Option<u64> {
    let id = if let Some(path) = FILE_PATH.captures(url.path()) {
        path.get(1).or_else(|| path.get(2))?.as_str().parse().ok()?
    } else {
        url.query_pairs()
            .find(|(name, _)| name.eq_ignore_ascii_case("fileID"))?
            .1
            .parse()
            .ok()?
    };
    valid_id(id).then_some(id)
}

fn sanitizer(base: &str) -> Builder<'static> {
    let base = Url::parse(&format!("{base}/")).expect("validated ZenTao URL");
    let mut builder = Builder::default();
    builder
        .tags(
            "a b blockquote br code dd del div dl dt em h1 h2 h3 h4 h5 h6 hr i img li ol p pre \
             s span strong sub sup table tbody td tfoot th thead tr u ul"
                .split_ascii_whitespace()
                .collect(),
        )
        .generic_attributes(HashSet::new())
        .tag_attributes(HashMap::from([
            ("a", HashSet::from(["href"])),
            ("img", HashSet::from(["src"])),
        ]))
        .url_schemes(HashSet::from(["http", "https"]))
        .attribute_filter(move |tag, attr, raw| {
            if (tag, attr) == ("a", "rel") {
                return Some(raw.into());
            }
            if raw.trim().is_empty() || raw.chars().any(char::is_control) {
                return None;
            }
            let url = base.join(raw.trim()).ok()?;
            if !matches!(url.scheme(), "http" | "https")
                || !url.username().is_empty()
                || url.password().is_some()
            {
                return None;
            }
            match (tag, attr) {
                ("a", "href") => Some(url.to_string().into()),
                ("img", "src") if url.origin() == base.origin() => {
                    Some(format!("zt-file-{}", image_id(&url)?).into())
                }
                _ => None,
            }
        });
    builder
}

fn image_mime(data: &[u8]) -> Option<&'static str> {
    if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if data.starts_with(b"\xff\xd8\xff") {
        Some("image/jpeg")
    } else if data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if data.starts_with(b"BM") && data.len() >= 14 {
        Some("image/bmp")
    } else {
        None
    }
}

pub(super) async fn image(client: &Zentao, id: u64) -> Option<(&'static str, String)> {
    let mut response = client.file_response(id).await.ok()?;
    if response
        .content_length()
        .is_some_and(|len| len > MAX_IMAGE_BYTES as u64)
    {
        return None;
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if data.len() + chunk.len() > MAX_IMAGE_BYTES {
            return None;
        }
        data.extend_from_slice(&chunk);
    }
    Some((image_mime(&data)?, STANDARD.encode(data)))
}

fn action_text(desc: &str) -> String {
    let plain = html2text::config::plain_no_decorate()
        .link_footnotes(false)
        .string_from_read(desc.as_bytes(), 120)
        .unwrap_or_default();
    TIMESTAMP
        .replace(&plain, "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// Build the image allowlist from sanitized markup, never from user-supplied IDs or plain text.
pub(super) fn mcp_text(base: &str, body: &Value, actions: Vec<&Value>) -> Result<Value, String> {
    let clean = sanitizer(base);
    let mut ids = Vec::new();
    let mut plain = |html: &str, limit: usize| -> Result<_, String> {
        let html = clean.clean(html).to_string();
        let marked = IMAGE.replace_all(&html, |caps: &Captures<'_>| {
            let Some(id) = caps.get(1).and_then(|m| m.as_str().parse::<u64>().ok()) else {
                return "[图片已过滤]".to_owned();
            };
            if !ids.contains(&id) {
                if ids.len() >= MAX_IMAGES {
                    return "[图片数量超过上限]".to_owned();
                }
                ids.push(id);
            }
            format!("[图片 imageId={id}]")
        });
        let value = html2text::config::plain_no_decorate()
            .link_footnotes(false)
            .string_from_read(marked.as_bytes(), 120)
            .map_err(|_| "无法读取禅道富文本")?;
        let mut chars = value.trim().chars();
        let result: String = chars.by_ref().take(limit).collect();
        Ok((result, chars.next().is_some()))
    };
    let (description, truncated) = match body.as_str() {
        Some(html) => {
            let (text, truncated) = plain(html, 8000)?;
            (Some(text), truncated)
        }
        None => (None, false),
    };
    let mut history = Vec::new();
    for action in actions {
        let (comment, cut) = plain(text(&action["comment"]), 2000)?;
        history.push(json!({
            "date": action["date"].as_str(), "action": action["action"].as_str(),
            "comment": comment, "truncated": cut, "files": files::list(action),
        }));
    }
    Ok(json!({
        "description": description, "truncated": truncated, "history": history, "imageIds": ids,
    }))
}

pub(super) async fn render(client: &Zentao, body: &str, actions: Vec<&Value>) -> (String, Value) {
    let clean = sanitizer(client.base_url());
    let fragments: Vec<_> = std::iter::once(body)
        .chain(actions.iter().map(|a| text(&a["comment"])))
        .map(|html| clean.clean(html).to_string())
        .collect();

    // Bound both requests and output size, including repeated images in comments.
    let ids: HashSet<u64> = fragments
        .iter()
        .flat_map(|html| IMAGE.captures_iter(html))
        .filter_map(|caps| caps.get(1)?.as_str().parse().ok())
        .take(MAX_IMAGES)
        .collect();
    let images: HashMap<_, _> = stream::iter(ids)
        .map(|id| async move { (id, image(client, id).await) })
        .buffer_unordered(client.concurrency())
        .collect()
        .await;
    let base = ammonia::clean_text(client.base_url());
    let mut remaining = MAX_IMAGES;
    let mut rendered = fragments.into_iter().map(|fragment| {
        IMAGE
            .replace_all(&fragment, |caps: &Captures<'_>| {
                let Some(id) = caps.get(1).and_then(|id| id.as_str().parse::<u64>().ok()) else {
                    return "[图片已过滤]".to_owned();
                };
                if remaining == 0 {
                    return "[图片数量超过上限]".to_owned();
                }
                remaining -= 1;
                let original = format!("{base}/index.php?m=file&amp;f=read&amp;fileID={id}");
                match images.get(&id) {
                    Some(Some((mime, data))) => {
                        format!(r#"<img data-orig="{original}" src="data:{mime};base64,{data}">"#)
                    }
                    _ => format!(r#"<a href="{original}">在浏览器查看图片 #{id}</a>"#),
                }
            })
            .into_owned()
    });
    let body = rendered.next().unwrap_or_default();
    let history = actions
        .into_iter()
        .zip(rendered)
        .map(|(action, comment)| {
            json!({
                "actor": user_name(&action["actor"]), "date": text(&action["date"]),
                "action": text(&action["action"]), "text": action_text(text(&action["desc"])),
                "comment": comment, "files": files::list(action),
            })
        })
        .collect();
    (body, Value::Array(history))
}
