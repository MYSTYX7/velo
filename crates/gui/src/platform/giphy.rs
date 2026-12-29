//! Explicit desktop searches only. Never give the provider a chat or account identifier.
use super::picker::Chosen;

pub(crate) struct ResultItem {
    pub title: String,
    pub preview: String,
    pub clip: String,
}

pub(crate) use imp::*;

#[cfg(target_family = "wasm")]
mod imp {
    use super::*;
    pub(crate) fn enabled() -> bool {
        false
    }
    pub(crate) fn search(_: String) -> Option<Vec<ResultItem>> {
        None
    }
    pub(crate) fn preview(_: String) -> Option<Vec<u8>> {
        None
    }
    pub(crate) fn download(_: String) -> Option<Chosen> {
        None
    }
}

#[cfg(not(target_family = "wasm"))]
mod imp {
    use super::*;
    use crate::platform::picker::{self, AttachmentCategory, Picked};
    use std::time::Duration;

    fn key() -> Option<String> {
        std::env::var("VELO_GIPHY_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
    }

    pub(crate) fn enabled() -> bool {
        key().is_some()
    }

    fn agent() -> ureq::Agent {
        ureq::Agent::config_builder()
            .https_only(true)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .new_agent()
    }

    fn allowed(url: &str) -> bool {
        let Some((host, path)) = url.strip_prefix("https://").and_then(|s| s.split_once('/'))
        else {
            return false;
        };
        matches!(
            host,
            "media.giphy.com"
                | "media0.giphy.com"
                | "media1.giphy.com"
                | "media2.giphy.com"
                | "media3.giphy.com"
                | "media4.giphy.com"
        ) && path.starts_with("media/")
            && url.len() <= 2048
            && !url.contains(['#', '\\'])
            && url.bytes().all(|b| b.is_ascii_graphic())
    }

    fn parse(bytes: &[u8]) -> Option<Vec<ResultItem>> {
        let body: serde_json::Value = serde_json::from_slice(bytes).ok()?;
        let data = body["data"].as_array()?;
        data.iter()
            .take(8)
            .map(|item| {
                let preview = item["images"]["fixed_width_small_still"]["url"].as_str()?;
                let clip = item["images"]["fixed_width"]["mp4"].as_str()?;
                if !allowed(preview) || !allowed(clip) {
                    return None;
                }
                Some(ResultItem {
                    title: item["title"]
                        .as_str()
                        .unwrap_or("GIF")
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(70)
                        .collect(),
                    preview: preview.into(),
                    clip: clip.into(),
                })
            })
            .collect()
    }

    pub(crate) fn search(query: String) -> Option<Vec<ResultItem>> {
        if query.trim().is_empty() || query.chars().count() > 50 {
            return None;
        }
        let mut response = agent()
            .get("https://api.giphy.com/v1/gifs/search")
            .query("api_key", key()?)
            .query("q", query)
            .query("rating", "pg")
            .query("limit", "8")
            .call()
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        parse(
            &response
                .body_mut()
                .with_config()
                .limit(1024 * 1024)
                .read_to_vec()
                .ok()?,
        )
    }

    fn media(url: String, limit: u64) -> Option<Vec<u8>> {
        if !allowed(&url) {
            return None;
        }
        let mut response = agent().get(url).call().ok()?;
        if !response.status().is_success() {
            return None;
        }
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .ok()
    }

    pub(crate) fn preview(url: String) -> Option<Vec<u8>> {
        let bytes = media(url, 256 * 1024)?;
        let header = bytes.get(..10)?;
        if !matches!(&header[..6], b"GIF87a" | b"GIF89a") {
            return None;
        }
        let width = u16::from_le_bytes([header[6], header[7]]);
        let height = u16::from_le_bytes([header[8], header[9]]);
        ((1..=256).contains(&width) && (1..=512).contains(&height)).then_some(bytes)
    }

    pub(crate) fn download(url: String) -> Option<Chosen> {
        chosen(media(url, 8 * 1024 * 1024)?)
    }

    fn chosen(bytes: Vec<u8>) -> Option<Chosen> {
        if bytes.get(4..8)? != b"ftyp" {
            return None;
        }
        let file_name = "GIPHY.mp4".to_string();
        let (kind, mime_type) = picker::selected_kind_and_mime(
            &file_name,
            "video/mp4",
            &bytes,
            Some(AttachmentCategory::Gif),
        )
        .ok()?;
        Some(Chosen {
            files: vec![Picked {
                document: None,
                file_name,
                kind,
                mime_type,
                bytes,
            }],
            ..Default::default()
        })
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        #[test]
        #[ignore = "requires an explicitly configured GIPHY key and network access"]
        fn giphy_live_preview_and_attachment() {
            let item = search("wave".into())
                .expect("search")
                .into_iter()
                .next()
                .expect("result");
            assert!(preview(item.preview).is_some());
            let files = download(item.clip).expect("clip").files;
            assert_eq!(files.len(), 1);
            assert_eq!(files[0].kind, velo_core::OutgoingMedia::Gif);
        }

        #[test]
        fn giphy_rejects_foreign_hosts_and_non_clips() {
            for host in [
                "media.giphy.com.evil.test",
                "media.giphy.com@evil.test",
                "localhost",
                "media0.giphy.com:1234",
            ] {
                assert!(!allowed(&format!("https://{host}/media/a.gif")));
            }
            assert!(!allowed("http://media.giphy.com/media/a.gif"));
            assert!(chosen(b"<html>not a clip".to_vec()).is_none());
        }

        #[test]
        fn giphy_clips_use_the_gif_confirmation_path() {
            let file = chosen(b"\x00\x00\x00\x18ftypisom\x00\x00\x00\x00isomiso2".to_vec())
                .unwrap()
                .files
                .pop()
                .unwrap();
            assert_eq!(file.kind, velo_core::OutgoingMedia::Gif);
            assert_eq!(file.mime_type, "video/mp4");
            assert!(chosen(b"\x00\x00\x00\x18ftypavif".to_vec()).is_none());
        }

        #[test]
        fn giphy_reads_official_renditions_and_distinguishes_empty_results() {
            assert!(parse(br#"{"data":[]}"#).unwrap().is_empty());
            assert!(parse(br#"{"data":[{}]}"#).is_none());
            let rows = parse(br#"{"data":[{"title":"Wave","images":{"fixed_width_small_still":{"url":"https://media0.giphy.com/media/a.gif"},"fixed_width":{"mp4":"https://media.giphy.com/media/a.mp4?cid=x"}}}]}"#).unwrap();
            assert_eq!(rows[0].title, "Wave");
            assert!(rows[0].clip.ends_with("?cid=x"));
        }
    }
}
