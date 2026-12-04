//! 把 yt-dlp 的失败输出分类成前端可处理（并提供“一键修复”入口）的类别。

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// 需要登录 / 人机验证 / 年龄限制 → 引导使用 Firefox cookie
    LoginRequired,
    /// n 签名挑战 / JS 运行时问题 → 引导修复 JS 运行时
    NChallenge,
    /// ffmpeg 缺失 → 引导安装 ffmpeg
    FfmpegMissing,
    /// 读取 Firefox cookie 失败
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
}

pub fn classify(stderr: &str) -> ErrorKind {
    let s = stderr.to_lowercase();
    let has = |pats: &[&str]| pats.iter().any(|p| s.contains(p));

    // 顺序很重要：更具体的在前
    if has(&["could not copy firefox cookie", "could not find firefox cookies", "failed to read cookies", "cookies database", "database is locked", "could not find firefox profile"]) {
        return ErrorKind::CookieAccess;
    }
    if has(&["ffmpeg not found", "ffprobe and ffmpeg not found", "ffmpeg is not installed", "ffmpeg or avconv"]) {
        return ErrorKind::FfmpegMissing;
    }
    if has(&["n challenge", "challenge solving failed", "signature solving failed", "no supported javascript runtime", "js runtime", "ejs", "only images are available", "requested format is not available"]) {
        // “Requested format is not available” 在 YouTube 上常由 n 挑战失败引起
        return ErrorKind::NChallenge;
    }
    if has(&["sign in to confirm", "confirm you’re not a bot", "confirm you're not a bot", "this video requires login", "login required", "age-restricted", "age restricted", "members-only", "join this channel", "private video", "use --cookies"]) {
        return ErrorKind::LoginRequired;
    }
    if has(&["http error 429", "too many requests", "rate-limit", "rate limit"]) {
        return ErrorKind::RateLimited;
    }
    if has(&["not available in your country", "geo restriction", "geo-restrict", "blocked it in your country", "not made this video available in your country"]) {
        return ErrorKind::Geo;
    }
    if has(&["getaddrinfo failed", "timed out", "connection reset", "connection aborted", "connection refused", "unable to download", "network is unreachable", "remote end closed", "ssl:", "proxyerror", "name or service not known", "transporterror"]) {
        return ErrorKind::Network;
    }
    if has(&["video unavailable", "has been removed", "this video is not available", "does not exist", "been terminated", "unavailable"]) {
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
        assert_eq!(k("ERROR: unable to download video data: HTTP Error 403: Forbidden"), ErrorKind::Network);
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
        assert_eq!(serde_json::to_string(&ErrorKind::NChallenge).unwrap(), "\"n_challenge\"");
        assert_eq!(ErrorKind::NChallenge.as_str(), "n_challenge");
    }
}
