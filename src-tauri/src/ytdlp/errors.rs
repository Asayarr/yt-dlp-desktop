//! 把 yt-dlp 的失败输出分类成前端可处理（并提供“一键修复”或自动刷新 Cookie 自愈）的类别。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// YouTube 账号 Cookie 已轮换作废 / 过期 → 自动用 Firefox 刷新并重试
    CookieExpired,
    /// HTTP 403 Forbidden（常紧随 Cookie 轮换作废出现）→ 启用 Cookie 护航时自动刷新重试
    Forbidden403,
    /// 需要登录 / 人机验证 / 年龄限制 → 启用 Cookie 护航时自动刷新重试，否则引导登录
    LoginRequired,
    /// n 签名挑战 / JS 运行时问题 → 引导修复 JS 运行时
    NChallenge,
    /// ffmpeg 缺失 → 引导安装 ffmpeg
    FfmpegMissing,
    /// 读取 Firefox cookie 失败（数据库被锁等）
    CookieAccess,
    /// 地区限制
    Geo,
    /// 网络问题 → 引导检查代理 / 镜像
    Network,
    RateLimited,
    /// 视频不可用 / 已删除 / 私享
    Unavailable,
    Unknown,
}

impl ErrorKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorKind::CookieExpired => "cookie_expired",
            ErrorKind::Forbidden403 => "forbidden_403",
            ErrorKind::LoginRequired => "login_required",
            ErrorKind::NChallenge => "n_challenge",
            ErrorKind::FfmpegMissing => "ffmpeg_missing",
            ErrorKind::CookieAccess => "cookie_access",
            ErrorKind::Geo => "geo",
            ErrorKind::Network => "network",
            ErrorKind::RateLimited => "rate_limited",
            ErrorKind::Unavailable => "unavailable",
            ErrorKind::Unknown => "unknown",
        }
    }

    /// 根据错误码判断是否应在启用 Cookie 护航时触发一次 Firefox 自动刷新 + 重试。
    pub fn should_refresh_cookies_code(code: &str) -> bool {
        matches!(code, "cookie_expired" | "forbidden_403" | "login_required")
    }
}

pub fn classify(stderr: &str) -> ErrorKind {
    let s = stderr.to_lowercase();
    let has = |pats: &[&str]| pats.iter().any(|p| s.contains(p));

    // 顺序很重要：更具体的在前
    if has(&[
        "could not copy firefox cookie",
        "could not find firefox cookies",
        "failed to read cookies",
        "cookies database",
        "database is locked",
        "could not find firefox profile",
    ]) {
        return ErrorKind::CookieAccess;
    }
    if has(&[
        "cookies are no longer valid",
        "likely been rotated",
        "cookies have expired",
        "provided youtube account cookies",
    ]) {
        return ErrorKind::CookieExpired;
    }
    if has(&["ffmpeg not found", "ffprobe and ffmpeg not found", "ffmpeg is not installed", "ffmpeg or avconv"]) {
        return ErrorKind::FfmpegMissing;
    }
    if has(&[
        "n challenge",
        "challenge solving failed",
        "signature solving failed",
        "no supported javascript runtime",
        "js runtime",
        "ejs",
        "only images are available",
        "requested format is not available",
    ]) {
        return ErrorKind::NChallenge;
    }
    if has(&[
        "sign in to confirm",
        "confirm you’re not a bot",
        "confirm you're not a bot",
        "this video requires login",
        "login required",
        "age-restricted",
        "age restricted",
        "members-only",
        "join this channel",
        "private video",
        "use --cookies",
    ]) {
        return ErrorKind::LoginRequired;
    }
    if has(&["http error 429", "too many requests", "rate-limit", "rate limit"]) {
        return ErrorKind::RateLimited;
    }
    if has(&["http error 403", "status code 403", "403: forbidden"]) {
        return ErrorKind::Forbidden403;
    }
    if has(&[
        "not available in your country",
        "geo restriction",
        "geo-restrict",
        "blocked it in your country",
        "not made this video available in your country",
    ]) {
        return ErrorKind::Geo;
    }
    if has(&[
        "getaddrinfo failed",
        "timed out",
        "connection reset",
        "connection aborted",
        "connection refused",
        "unable to download",
        "network is unreachable",
        "remote end closed",
        "ssl:",
        "proxyerror",
        "name or service not known",
        "transporterror",
    ]) {
        return ErrorKind::Network;
    }
    if has(&[
        "video unavailable",
        "has been removed",
        "this video is not available",
        "does not exist",
        "been terminated",
        "unavailable",
    ]) {
        return ErrorKind::Unavailable;
    }
    ErrorKind::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    fn k(s: &str) -> ErrorKind {
        classify(s)
    }

    #[test]
    fn cookie_expired_and_403() {
        assert_eq!(
            k("WARNING: [youtube] The provided YouTube account cookies are no longer valid. They have likely been rotated in the browser."),
            ErrorKind::CookieExpired
        );
        assert_eq!(k("ERROR: unable to download video data: HTTP Error 403: Forbidden"), ErrorKind::Forbidden403);
        assert!(ErrorKind::should_refresh_cookies_code("cookie_expired"));
        assert!(ErrorKind::should_refresh_cookies_code("forbidden_403"));
        assert!(ErrorKind::should_refresh_cookies_code("login_required"));
        assert!(!ErrorKind::should_refresh_cookies_code("network"));
    }

    #[test]
    fn login_required() {
        assert_eq!(k("ERROR: [youtube] abc: Sign in to confirm you’re not a bot. Use --cookies-from-browser or --cookies for the authentication."), ErrorKind::LoginRequired);
        assert_eq!(k("ERROR: [youtube] x: Sign in to confirm your age. This video may be inappropriate for some users."), ErrorKind::LoginRequired);
        assert_eq!(k("ERROR: [youtube] x: Private video. Sign in if you've been granted access to this video"), ErrorKind::LoginRequired);
    }

    #[test]
    fn n_challenge_and_js_runtime() {
        assert_eq!(k("WARNING: [youtube] abc: n challenge solving failed: Some formats may be missing. Ensure you have a supported JavaScript runtime"), ErrorKind::NChallenge);
        assert_eq!(k("ERROR: [youtube] abc: Requested format is not available. Use --list-formats for a list of available formats"), ErrorKind::NChallenge);
        assert_eq!(k("WARNING: [youtube] No supported JavaScript runtime could be found."), ErrorKind::NChallenge);
    }

    #[test]
    fn ffmpeg_missing() {
        assert_eq!(k("ERROR: You have requested merging of multiple formats but ffmpeg is not installed. Aborting due to --abort-on-error"), ErrorKind::FfmpegMissing);
        assert_eq!(k("ERROR: Postprocessing: ffprobe and ffmpeg not found. Please install or provide the path using --ffmpeg-location"), ErrorKind::FfmpegMissing);
    }

    #[test]
    fn cookie_access_beats_other_matches() {
        assert_eq!(k("ERROR: Could not copy Firefox cookie database. See  https://github.com/yt-dlp/yt-dlp/issues/7271  for more info"), ErrorKind::CookieAccess);
        assert_eq!(k("sqlite3.OperationalError: database is locked"), ErrorKind::CookieAccess);
    }

    #[test]
    fn network_geo_rate_unavailable() {
        assert_eq!(k("ERROR: Unable to download webpage: <urlopen error [Errno 11001] getaddrinfo failed>"), ErrorKind::Network);
        assert_eq!(k("ERROR: HTTP Error 429: Too Many Requests"), ErrorKind::RateLimited);
        assert_eq!(k("ERROR: [youtube] x: The uploader has not made this video available in your country"), ErrorKind::Geo);
        assert_eq!(k("ERROR: [youtube] x: Video unavailable. This video has been removed by the uploader"), ErrorKind::Unavailable);
    }

    #[test]
    fn unknown_fallback() {
        assert_eq!(k("some weird failure"), ErrorKind::Unknown);
        assert_eq!(k(""), ErrorKind::Unknown);
    }

    #[test]
    fn as_str_matches_serde() {
        assert_eq!(serde_json::to_string(&ErrorKind::CookieExpired).unwrap(), "\"cookie_expired\"");
        assert_eq!(ErrorKind::CookieExpired.as_str(), "cookie_expired");
    }
}
