use crate::config::JsRuntimePref;
use crate::env::ComponentStatus;
use crate::paths;
use crate::proc::{first_version, run_capture, which};
use serde::Serialize;
use std::path::PathBuf;
use std::time::Duration;

pub const ID: &str = "jsruntime";

/// yt-dlp 的 EJS 解题对运行时有最低版本要求。阈值放在常量里；
/// 最终是否真的可用以“环境自检”（实际解析并确认 >360p 格式）为准。
pub const DENO_MIN: (u64, u64, u64) = (2, 0, 0);
pub const NODE_MIN: (u64, u64, u64) = (20, 0, 0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JsKind {
    Deno,
    Node,
}

impl JsKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            JsKind::Deno => "deno",
            JsKind::Node => "node",
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct JsRuntime {
    pub kind: JsKind,
    pub path: PathBuf,
    pub version: String,
    /// "managed" | "system"
    pub origin: String,
    /// 满足最低版本
    pub supported: bool,
}

pub fn parse_triplet(v: &str) -> Option<(u64, u64, u64)> {
    let v = first_version(v)?;
    let mut it = v.split('.').map(|p| p.parse::<u64>().ok());
    Some((it.next()??, it.next().flatten().unwrap_or(0), it.next().flatten().unwrap_or(0)))
}

pub fn is_supported(kind: JsKind, version: &str) -> bool {
    let Some(t) = parse_triplet(version) else { return false };
    t >= match kind {
        JsKind::Deno => DENO_MIN,
        JsKind::Node => NODE_MIN,
    }
}

async fn probe(kind: JsKind, exe: PathBuf, origin: &str) -> Option<JsRuntime> {
    let out = run_capture(&exe, &["--version".into()], &[], Duration::from_secs(15)).await.ok()?;
    if out.code != Some(0) {
        return None;
    }
    // deno: "deno 2.9.8 (stable, release, x86_64-pc-windows-msvc)\nv8 ..." ; node: "v24.16.0"
    let version = first_version(&out.stdout)?;
    Some(JsRuntime {
        kind,
        supported: is_supported(kind, &version),
        path: exe,
        version,
        origin: origin.into(),
    })
}

/// 找出所有可用的运行时（受管 + PATH）。
pub async fn detect_all() -> Vec<JsRuntime> {
    let mut v = Vec::new();
    let managed_deno = paths::deno_dir().join("deno.exe");
    if managed_deno.is_file() {
        v.extend(probe(JsKind::Deno, managed_deno, "managed").await);
    }
    if let Some(p) = which("deno") {
        v.extend(probe(JsKind::Deno, p, "system").await);
    }
    let managed_node = paths::node_dir().join("node.exe");
    if managed_node.is_file() {
        v.extend(probe(JsKind::Node, managed_node, "managed").await);
    }
    if let Some(p) = which("node") {
        v.extend(probe(JsKind::Node, p, "system").await);
    }
    v
}

/// 选择策略：
/// - Auto：受管 Deno > PATH Deno > 受管 Node > PATH Node（均需满足最低版本）
/// - Deno / Node：只在对应种类里选
pub fn choose(pref: JsRuntimePref, found: &[JsRuntime]) -> Option<&JsRuntime> {
    let order: &[(JsKind, &str)] = match pref {
        JsRuntimePref::Auto => &[
            (JsKind::Deno, "managed"),
            (JsKind::Deno, "system"),
            (JsKind::Node, "managed"),
            (JsKind::Node, "system"),
        ],
        JsRuntimePref::Deno => &[(JsKind::Deno, "managed"), (JsKind::Deno, "system")],
        JsRuntimePref::Node => &[(JsKind::Node, "managed"), (JsKind::Node, "system")],
    };
    for (k, o) in order {
        if let Some(r) = found.iter().find(|r| r.kind == *k && r.origin == *o && r.supported) {
            return Some(r);
        }
    }
    None
}

/// yt-dlp 的 `--js-runtimes` 参数值：`deno:C:\path\deno.exe`。
pub fn js_runtimes_arg(rt: &JsRuntime) -> String {
    format!("{}:{}", rt.kind.as_str(), rt.path.display())
}

pub async fn detect(pref: JsRuntimePref) -> (ComponentStatus, Vec<JsRuntime>) {
    let found = detect_all().await;
    let status = match choose(pref, &found) {
        Some(r) => ComponentStatus {
            id: ID.into(),
            installed: true,
            version: Some(format!("{} {}", r.kind.as_str(), r.version)),
            path: Some(r.path.to_string_lossy().into_owned()),
            origin: Some(r.origin.clone()),
            detail: None,
        },
        None => {
            let mut st = ComponentStatus::missing(ID);
            if found.iter().any(|r| !r.supported) {
                st.detail = Some("version_too_old".into());
            }
            st
        }
    };
    (status, found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(kind: JsKind, origin: &str, ver: &str) -> JsRuntime {
        JsRuntime {
            kind,
            path: PathBuf::from(format!("C:\\x\\{}\\{}.exe", origin, kind.as_str())),
            version: ver.into(),
            origin: origin.into(),
            supported: is_supported(kind, ver),
        }
    }

    #[test]
    fn version_thresholds() {
        assert!(is_supported(JsKind::Deno, "2.9.8"));
        assert!(is_supported(JsKind::Deno, "2.0.0"));
        assert!(!is_supported(JsKind::Deno, "1.46.3"));
        assert!(is_supported(JsKind::Node, "24.16.0"));
        assert!(is_supported(JsKind::Node, "20.0.0"));
        assert!(!is_supported(JsKind::Node, "18.20.4"));
        assert!(!is_supported(JsKind::Node, "garbage"));
    }

    #[test]
    fn auto_prefers_managed_deno_then_system_deno_then_node() {
        let all = vec![
            rt(JsKind::Node, "system", "24.16.0"),
            rt(JsKind::Deno, "system", "2.4.0"),
            rt(JsKind::Deno, "managed", "2.9.8"),
        ];
        let c = choose(JsRuntimePref::Auto, &all).unwrap();
        assert_eq!((c.kind, c.origin.as_str()), (JsKind::Deno, "managed"));

        let no_managed = &all[..2];
        let c = choose(JsRuntimePref::Auto, no_managed).unwrap();
        assert_eq!((c.kind, c.origin.as_str()), (JsKind::Deno, "system"));

        let only_node = &all[..1];
        let c = choose(JsRuntimePref::Auto, only_node).unwrap();
        assert_eq!(c.kind, JsKind::Node);
    }

    #[test]
    fn skips_unsupported_versions() {
        let all = vec![rt(JsKind::Node, "system", "18.0.0"), rt(JsKind::Deno, "system", "1.40.0")];
        assert!(choose(JsRuntimePref::Auto, &all).is_none());
    }

    #[test]
    fn explicit_pref_limits_kind() {
        let all = vec![rt(JsKind::Node, "system", "24.16.0")];
        assert!(choose(JsRuntimePref::Deno, &all).is_none());
        assert!(choose(JsRuntimePref::Node, &all).is_some());
    }

    #[test]
    fn arg_format() {
        let r = rt(JsKind::Deno, "managed", "2.9.8");
        assert_eq!(js_runtimes_arg(&r), "deno:C:\\x\\managed\\deno.exe");
    }
}
