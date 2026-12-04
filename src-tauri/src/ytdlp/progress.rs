use crate::ytdlp::args::{DL_PREFIX, PP_PREFIX};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Event {
    Download {
        status: String,
        downloaded: u64,
        total: Option<u64>,
        speed_bps: Option<u64>,
        eta_secs: Option<u64>,
    },
    PostProcess {
        processor: String,
        status: String,
        filepath: Option<String>,
    },
    /// 其他普通日志行
    Log(String),
}

fn num(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() || s.eq_ignore_ascii_case("NA") || s.eq_ignore_ascii_case("None") {
        None
    } else {
        s.parse::<f64>().ok()
    }
}

pub fn parse_line(line: &str) -> Event {
    let line = line.trim_end_matches(['\r', '\n']);
    if let Some(rest) = line.strip_prefix(DL_PREFIX) {
        let f: Vec<&str> = rest.split('|').collect();
        if f.len() >= 6 {
            let total = num(f[2]).or_else(|| num(f[3])).map(|v| v as u64);
            return Event::Download {
                status: f[0].trim().to_string(),
                downloaded: num(f[1]).map(|v| v as u64).unwrap_or(0),
                total,
                speed_bps: num(f[4]).map(|v| v as u64),
                eta_secs: num(f[5]).map(|v| v as u64),
            };
        }
    }
    if let Some(rest) = line.strip_prefix(PP_PREFIX) {
        let f: Vec<&str> = rest.splitn(3, '|').collect();
        if f.len() == 3 {
            let fp = f[2].trim();
            return Event::PostProcess {
                processor: f[0].trim().to_string(),
                status: f[1].trim().to_string(),
                filepath: (!fp.is_empty() && !fp.eq_ignore_ascii_case("NA")).then(|| fp.to_string()),
            };
        }
    }
    Event::Log(line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_download_progress() {
        let e = parse_line("ytdd:downloading|1048576|10485760|NA|2097152.5|4\r\n");
        assert_eq!(
            e,
            Event::Download {
                status: "downloading".into(),
                downloaded: 1_048_576,
                total: Some(10_485_760),
                speed_bps: Some(2_097_152),
                eta_secs: Some(4)
            }
        );
    }

    #[test]
    fn falls_back_to_estimate_and_handles_na() {
        let e = parse_line("ytdd:downloading|500|NA|1000|NA|NA");
        assert_eq!(
            e,
            Event::Download { status: "downloading".into(), downloaded: 500, total: Some(1000), speed_bps: None, eta_secs: None }
        );
        let e = parse_line("ytdd:finished|2000|2000|NA|NA|NA");
        assert!(matches!(e, Event::Download { ref status, total: Some(2000), .. } if status == "finished"));
    }

    #[test]
    fn parses_postprocess_with_path_containing_special_chars() {
        let e = parse_line("ytdd-pp:MoveFiles|finished|D:\\Downloads\\a|b [x].mp4");
        assert_eq!(
            e,
            Event::PostProcess {
                processor: "MoveFiles".into(),
                status: "finished".into(),
                filepath: Some("D:\\Downloads\\a|b [x].mp4".into())
            }
        );
        let e = parse_line("ytdd-pp:Merger|started|NA");
        assert!(matches!(e, Event::PostProcess { filepath: None, .. }));
    }

    #[test]
    fn other_lines_are_logs() {
        assert_eq!(parse_line("[youtube] abc: Downloading webpage"), Event::Log("[youtube] abc: Downloading webpage".into()));
        // 前缀对但字段不足 => 当作普通日志，不崩溃
        assert!(matches!(parse_line("ytdd:oops"), Event::Log(_)));
    }
}
