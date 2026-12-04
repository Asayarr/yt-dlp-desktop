//! 解析 `yt-dlp -J` 的输出，整理成前端的清晰度选项。

use crate::error::{AppError, Result};
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct InfoResult {
    pub id: String,
    pub title: String,
    pub uploader: Option<String>,
    pub duration: Option<f64>,
    pub thumbnail: Option<String>,
    pub webpage_url: String,
    pub extractor: Option<String>,
    /// 可用视频高度（去重，降序）
    pub heights: Vec<u32>,
    pub max_height: u32,
    pub has_audio: bool,
    pub is_live: bool,
    /// YouTube 上只有 ≤360p 的可疑情况：多半是 n 挑战没解开
    pub suspicious_n: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlaylistEntry {
    pub id: String,
    pub title: String,
    pub url: String,
    pub duration: Option<f64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PlaylistResult {
    pub title: String,
    pub entries: Vec<PlaylistEntry>,
}

/// 解析 `yt-dlp --flat-playlist -J` 输出（若传入的是单视频 JSON，也会退化为单条目的列表）。
pub fn parse_playlist(json: &str) -> Result<PlaylistResult> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| AppError::new("bad_info", format!("cannot parse playlist output: {e}")))?;
    let s_of = |obj: &serde_json::Value, k: &str| obj.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());
    let title = s_of(&v, "title").unwrap_or_else(|| "Playlist".into());

    let mut entries = Vec::new();
    if let Some(arr) = v.get("entries").and_then(|e| e.as_array()) {
        for item in arr {
            if item.is_null() {
                continue;
            }
            let id = s_of(item, "id").unwrap_or_default();
            let raw_url = s_of(item, "url").or_else(|| s_of(item, "webpage_url"));
            let url = match raw_url {
                Some(u) if u.starts_with("http://") || u.starts_with("https://") => u,
                _ if !id.is_empty() => format!("https://www.youtube.com/watch?v={id}"),
                _ => continue,
            };
            let item_title = s_of(item, "title").unwrap_or_else(|| id.clone());
            // 跳过明显的已删除/私享占位条目
            if item_title == "[Deleted video]" || item_title == "[Private video]" {
                continue;
            }
            entries.push(PlaylistEntry {
                id,
                title: item_title,
                url,
                duration: item.get("duration").and_then(|x| x.as_f64()),
            });
        }
    } else if let Some(u) = s_of(&v, "webpage_url").or_else(|| s_of(&v, "original_url")) {
        entries.push(PlaylistEntry {
            id: s_of(&v, "id").unwrap_or_default(),
            title: title.clone(),
            url: u,
            duration: v.get("duration").and_then(|x| x.as_f64()),
        });
    }

    if entries.is_empty() {
        return Err(AppError::new("empty_playlist", "no playable entries found in playlist"));
    }
    Ok(PlaylistResult { title, entries })
}

pub fn parse_info(json: &str) -> Result<InfoResult> {
    let v: serde_json::Value = serde_json::from_str(json)
        .map_err(|e| AppError::new("bad_info", format!("cannot parse yt-dlp output: {e}")))?;
    let s = |k: &str| v.get(k).and_then(|x| x.as_str()).map(|x| x.to_string());

    let mut heights: Vec<u32> = Vec::new();
    let mut has_audio = false;
    if let Some(fs) = v.get("formats").and_then(|f| f.as_array()) {
        for f in fs {
            let vcodec = f.get("vcodec").and_then(|x| x.as_str()).unwrap_or("none");
            let acodec = f.get("acodec").and_then(|x| x.as_str()).unwrap_or("none");
            if acodec != "none" {
                has_audio = true;
            }
            if vcodec != "none" {
                if let Some(h) = f.get("height").and_then(|x| x.as_u64()) {
                    heights.push(h as u32);
                }
            }
        }
    }
    heights.sort_unstable_by(|a, b| b.cmp(a));
    heights.dedup();
    let max_height = heights.first().copied().unwrap_or(0);
    let extractor = s("extractor_key").or_else(|| s("extractor"));
    let is_youtube = extractor.as_deref().map(|e| e.to_lowercase().starts_with("youtube")).unwrap_or(false);
    let is_live = v.get("is_live").and_then(|x| x.as_bool()).unwrap_or(false);

    Ok(InfoResult {
        id: s("id").unwrap_or_default(),
        title: s("title").unwrap_or_else(|| "(untitled)".into()),
        uploader: s("uploader").or_else(|| s("channel")),
        duration: v.get("duration").and_then(|x| x.as_f64()),
        thumbnail: s("thumbnail"),
        webpage_url: s("webpage_url").or_else(|| s("original_url")).unwrap_or_default(),
        extractor,
        suspicious_n: is_youtube && !is_live && max_height > 0 && max_height <= 360,
        heights,
        max_height,
        has_audio,
        is_live,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(heights: &[u64]) -> String {
        let mut fs: Vec<serde_json::Value> = heights
            .iter()
            .map(|h| serde_json::json!({"vcodec":"avc1","acodec":"none","height":h}))
            .collect();
        fs.push(serde_json::json!({"vcodec":"none","acodec":"opus","height":null}));
        serde_json::json!({
            "id":"abc","title":"测试 视频","uploader":"Up","duration":52.0,
            "thumbnail":"https://i.ytimg.com/x.jpg","webpage_url":"https://www.youtube.com/watch?v=abc",
            "extractor_key":"Youtube","formats":fs
        })
        .to_string()
    }

    #[test]
    fn parses_basic_fields_and_heights() {
        let i = parse_info(&sample(&[360, 1080, 720, 1080, 144])).unwrap();
        assert_eq!(i.title, "测试 视频");
        assert_eq!(i.heights, vec![1080, 720, 360, 144]);
        assert_eq!(i.max_height, 1080);
        assert!(i.has_audio);
        assert!(!i.suspicious_n);
        assert_eq!(i.duration, Some(52.0));
    }

    #[test]
    fn flags_suspicious_n_challenge_on_youtube() {
        let i = parse_info(&sample(&[360])).unwrap();
        assert!(i.suspicious_n);
    }

    #[test]
    fn low_res_on_other_sites_is_not_suspicious() {
        let j = sample(&[240]).replace("Youtube", "Vimeo");
        assert!(!parse_info(&j).unwrap().suspicious_n);
    }

    #[test]
    fn audio_only_has_zero_height() {
        let j = serde_json::json!({"id":"a","title":"t","extractor_key":"Youtube","formats":[{"vcodec":"none","acodec":"opus"}]}).to_string();
        let i = parse_info(&j).unwrap();
        assert_eq!(i.max_height, 0);
        assert!(!i.suspicious_n);
        assert!(i.has_audio);
    }

    #[test]
    fn rejects_garbage() {
        assert_eq!(parse_info("not json").unwrap_err().code, "bad_info");
    }

    #[test]
    fn parses_flat_playlist_and_filters_deleted() {
        let j = serde_json::json!({
            "title": "My Course",
            "entries": [
                {"id": "v1", "title": "Ep 1", "url": "https://www.youtube.com/watch?v=v1", "duration": 60.0},
                {"id": "v2", "title": "Ep 2", "duration": 95.0},
                {"id": "v3", "title": "[Private video]", "url": "https://www.youtube.com/watch?v=v3"}
            ]
        })
        .to_string();
        let pl = parse_playlist(&j).unwrap();
        assert_eq!(pl.title, "My Course");
        assert_eq!(pl.entries.len(), 2);
        assert_eq!(pl.entries[1].url, "https://www.youtube.com/watch?v=v2");
    }
}
