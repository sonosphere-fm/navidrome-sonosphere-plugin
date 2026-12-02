use extism_pdk::warn;
use nd_pdk::host::kvstore;
use nd_pdk::metadata::ImageInfo;
use serde::{de::DeserializeOwned, Serialize};
use url::form_urlencoded;

use crate::config::SITE_HOST;
use crate::model::ImageRef;

pub fn kv_get<T: DeserializeOwned>(key: &str) -> Option<T> {
    serde_json::from_slice(&kv_get_bytes(key)?).ok()
}

pub fn kv_get_bytes(key: &str) -> Option<Vec<u8>> {
    match kvstore::get(key) {
        Ok(bytes) => bytes,
        Err(err) => {
            warn!("KV read failed: {err}");
            None
        }
    }
}

pub fn kv_set<T: Serialize>(key: &str, value: &T, ttl: i64) {
    if let Ok(bytes) = serde_json::to_vec(value) {
        kv_set_bytes(key, bytes, ttl);
    }
}

pub fn kv_set_bytes(key: &str, bytes: Vec<u8>, ttl: i64) {
    if let Err(err) = kvstore::set_with_ttl(key, bytes, ttl) {
        warn!("KV write failed: {err}");
    }
}

pub fn image_size(name: &str) -> i32 {
    match name.to_ascii_lowercase().as_str() {
        "small" => 64,
        "medium" => 128,
        "large" => 300,
        "extralarge" => 600,
        _ => 300,
    }
}

pub fn images(refs: &[ImageRef]) -> Vec<ImageInfo> {
    let mut result: Vec<ImageInfo> = Vec::new();
    for image in refs {
        let Some(url) = image_url(&image.text) else {
            continue;
        };
        if !result.iter().any(|image| image.url == url) {
            result.push(ImageInfo {
                url,
                size: image_size(&image.size),
            });
        }
    }
    result
}

pub fn plain_text(value: &str) -> String {
    let mut stripped = String::with_capacity(value.len());
    let mut in_tag = false;
    for ch in value.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                stripped.push(' ');
            }
            _ if !in_tag => stripped.push(ch),
            _ => {}
        }
    }
    decode_entities(&stripped.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn decode_entities(value: &str) -> String {
    value
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn web_url(raw: &str) -> Option<url::Url> {
    let url = url::Url::parse(raw).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none())
    .then_some(url)
}

fn is_sonosphere_host(url: &url::Url) -> bool {
    url.host_str()
        .is_some_and(|host| host == SITE_HOST || host.ends_with(".sonosphere.fm"))
}

fn image_url(raw: &str) -> Option<String> {
    let mut url = web_url(raw)?;
    if is_sonosphere_host(&url) {
        url.set_scheme("https").ok()?;
    }
    Some(url.into())
}

pub fn sonosphere_url(raw: &str, name: &str) -> String {
    if let Some(mut parsed) = web_url(raw) {
        if is_sonosphere_host(&parsed) {
            let _ = parsed.set_scheme("https");
            let _ = parsed.set_host(Some(SITE_HOST));
            let _ = parsed.set_port(None);
            return parsed.to_string();
        }
    }
    if name.trim().is_empty() {
        return String::new();
    }
    let escaped = form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>();
    format!("https://{SITE_HOST}/music/{}", escaped.replace("%20", "+"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_map_sizes_and_drop_duplicate_urls() {
        let refs = vec![
            ImageRef {
                text: "https://img/1".to_string(),
                size: "small".to_string(),
            },
            ImageRef {
                text: "https://img/1".to_string(),
                size: "medium".to_string(),
            },
            ImageRef {
                text: "https://img/2".to_string(),
                size: "extralarge".to_string(),
            },
            ImageRef {
                text: String::new(),
                size: "large".to_string(),
            },
        ];
        let result = images(&refs);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].size, 64);
        assert_eq!(result[1].size, 600);
    }

    #[test]
    fn sonosphere_images_are_upgraded_to_https() {
        let refs = vec![ImageRef {
            text: "http://sonosphere.fm/api/image/abc?s=small".to_string(),
            size: "small".to_string(),
        }];
        assert_eq!(
            images(&refs)[0].url,
            "https://sonosphere.fm/api/image/abc?s=small"
        );
    }

    #[test]
    fn image_urls_reject_unsupported_schemes_and_dedupe_after_normalization() {
        assert!(image_url("data:image/png;base64,abc").is_none());
        assert!(image_url("https://user:password@sonosphere.fm/a").is_none());
        assert_eq!(
            image_url("http://sonosphere.fm.example/a").as_deref(),
            Some("http://sonosphere.fm.example/a")
        );
        let refs = ["http://sonosphere.fm/a", "https://sonosphere.fm/a"].map(|url| ImageRef {
            text: url.to_string(),
            size: "small".to_string(),
        });
        assert_eq!(images(&refs).len(), 1);
    }

    #[test]
    fn links_only_accept_sonosphere_hosts() {
        assert_eq!(
            sonosphere_url("http://sonosphere.fm.example/wrong", "Correct"),
            "https://sonosphere.fm/music/Correct"
        );
        assert_eq!(
            sonosphere_url("http://www.sonosphere.fm:8080/music/Correct", ""),
            "https://sonosphere.fm/music/Correct"
        );
    }

    #[test]
    fn plain_text_strips_tags_and_decodes_entities() {
        assert_eq!(
            plain_text("<p>Hello &amp; <i>world</i></p>"),
            "Hello & world"
        );
    }

    #[test]
    fn url_is_forced_to_https() {
        assert_eq!(
            sonosphere_url("http://sonosphere.fm/music/Radiohead", "Radiohead"),
            "https://sonosphere.fm/music/Radiohead"
        );
    }

    #[test]
    fn missing_url_is_built_from_name() {
        assert_eq!(
            sonosphere_url("", "Glass Harbor"),
            "https://sonosphere.fm/music/Glass+Harbor"
        );
    }
}
