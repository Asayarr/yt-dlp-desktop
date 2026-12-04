//! 版本解析：从各种索引 / 重定向里取“最新版本号”。均为纯函数，便于测试。

/// `https://github.com/<o>/<r>/releases/tag/v2.9.8` → `v2.9.8`
pub fn parse_location_tag(location: &str) -> Option<String> {
    let idx = location.rfind("/tag/")?;
    let tag = location[idx + 5..].trim().trim_end_matches('/');
    (!tag.is_empty()).then(|| tag.to_string())
}

fn semver_key(v: &str) -> Option<(u64, u64, u64)> {
    let v = v.trim().trim_start_matches('v').trim_end_matches('/');
    let mut it = v.split('.');
    let a = it.next()?.parse().ok()?;
    let b = it.next()?.parse().ok()?;
    let c = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((a, b, c))
}

/// npmmirror 目录列表（`[{"name":"v2.9.8/"}, ...]`）→ 最新的稳定版本 `v2.9.8`。
pub fn parse_deno_listing(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.as_array()?
        .iter()
        .filter_map(|e| e.get("name")?.as_str())
        .filter_map(|n| semver_key(n).map(|k| (k, n.trim_end_matches('/').to_string())))
        .max_by_key(|(k, _)| *k)
        .map(|(_, n)| n)
}

/// nodejs.org/dist/index.json → 最新 LTS 且提供 win-x64 zip 的版本（如 `v22.12.0`）。
pub fn parse_node_index(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.as_array()?
        .iter()
        .find(|e| {
            let lts = e.get("lts").map(|l| l.is_string()).unwrap_or(false);
            let has_zip = e
                .get("files")
                .and_then(|f| f.as_array())
                .map(|f| f.iter().any(|x| x.as_str() == Some("win-x64-zip")))
                .unwrap_or(false);
            lts && has_zip
        })
        .and_then(|e| e.get("version")?.as_str().map(|s| s.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn location_tag() {
        assert_eq!(
            parse_location_tag("https://github.com/denoland/deno/releases/tag/v2.9.8").as_deref(),
            Some("v2.9.8")
        );
        assert_eq!(parse_location_tag("https://github.com/x/y/releases/tag/2026.11.23/").as_deref(), Some("2026.11.23"));
        assert_eq!(parse_location_tag("https://github.com/x/y/releases/latest"), None);
    }

    #[test]
    fn deno_listing_picks_max_stable() {
        let j = r#"[{"name":"v2.9.4/"},{"name":"v2.10.0/"},{"name":"v2.9.8/"},{"name":"v3.0.0-rc.1/"},{"name":"lib.deno.d.ts"}]"#;
        assert_eq!(parse_deno_listing(j).as_deref(), Some("v2.10.0"));
        assert_eq!(parse_deno_listing("[]"), None);
        assert_eq!(parse_deno_listing("garbage"), None);
    }

    #[test]
    fn node_index_picks_first_lts_with_zip() {
        let j = r#"[
          {"version":"v25.0.0","lts":false,"files":["win-x64-zip"]},
          {"version":"v24.16.0","lts":"Krypton","files":["linux-x64","win-x64-zip"]},
          {"version":"v22.1.0","lts":"Jod","files":["win-x64-zip"]}
        ]"#;
        assert_eq!(parse_node_index(j).as_deref(), Some("v24.16.0"));
        let none = r#"[{"version":"v24.16.0","lts":"K","files":["linux-x64"]}]"#;
        assert_eq!(parse_node_index(none), None);
    }
}
