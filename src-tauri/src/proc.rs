use crate::error::{AppError, Result};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

/// Windows: 不弹出控制台窗口。
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

pub struct Captured {
    pub stdout: String,
    pub stderr: String,
    pub code: Option<i32>,
}

/// 运行外部程序并捕获输出，带超时（超时会杀掉子进程）。
pub async fn run_capture(
    exe: &Path,
    args: &[String],
    envs: &[(String, String)],
    timeout: Duration,
) -> Result<Captured> {
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    hide_window(&mut cmd);
    let mut child = cmd
        .spawn()
        .map_err(|e| AppError::new("spawn", format!("failed to start {}: {e}", exe.display())))?;
    let mut out = child.stdout.take().expect("piped");
    let mut err = child.stderr.take().expect("piped");

    let work = async {
        let mut so = Vec::new();
        let mut se = Vec::new();
        let (a, b) = tokio::join!(out.read_to_end(&mut so), err.read_to_end(&mut se));
        a?;
        b?;
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((so, se, status.code()))
    };
    match tokio::time::timeout(timeout, work).await {
        Ok(Ok((so, se, code))) => Ok(Captured {
            stdout: String::from_utf8_lossy(&so).into_owned(),
            stderr: String::from_utf8_lossy(&se).into_owned(),
            code,
        }),
        Ok(Err(e)) => Err(e.into()),
        Err(_) => Err(AppError::new("timeout", format!("{} timed out", exe.display()))),
    }
}

/// 在 PATH 中查找可执行文件（Windows：按 PATHEXT 补全扩展名）。
pub fn which(name: &str) -> Option<PathBuf> {
    which_in(name, std::env::var_os("PATH")?.to_string_lossy().as_ref())
}

pub fn which_in(name: &str, path_var: &str) -> Option<PathBuf> {
    let exts: Vec<String> = if Path::new(name).extension().is_some() {
        vec![String::new()]
    } else {
        std::env::var("PATHEXT")
            .unwrap_or_else(|_| ".EXE;.CMD;.BAT".into())
            .split(';')
            .map(|s| s.to_string())
            .chain(std::iter::once(String::new()))
            .collect()
    };
    for dir in path_var.split(';').filter(|d| !d.trim().is_empty()) {
        for ext in &exts {
            let cand = Path::new(dir.trim()).join(format!("{name}{ext}"));
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// 取版本号中第一个形如 `1.2.3` / `2026.11.23` 的片段。
pub fn first_version(s: &str) -> Option<String> {
    let re = regex::Regex::new(r"\d+(?:\.\d+){1,3}").unwrap();
    re.find(s).map(|m| m.as_str().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_version_extracts() {
        assert_eq!(first_version("deno 2.4.1 (stable)").as_deref(), Some("2.4.1"));
        assert_eq!(first_version("2026.11.23").as_deref(), Some("2026.11.23"));
        assert_eq!(first_version("v24.16.0").as_deref(), Some("24.16.0"));
        assert_eq!(first_version("nothing"), None);
    }

    #[test]
    fn which_in_finds_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tool.exe"), b"x").unwrap();
        let found = which_in("tool", &dir.path().to_string_lossy());
        assert!(found.is_some());
        assert!(which_in("absent", &dir.path().to_string_lossy()).is_none());
    }

    #[tokio::test]
    async fn run_capture_runs_and_times_out() {
        let cmd = which("cmd").expect("cmd on windows");
        let r = run_capture(&cmd, &["/C".into(), "echo hello".into()], &[], Duration::from_secs(10))
            .await
            .unwrap();
        assert!(r.stdout.contains("hello"));
        assert_eq!(r.code, Some(0));

        let r = run_capture(
            &cmd,
            &["/C".into(), "ping -n 6 127.0.0.1 >nul".into()],
            &[],
            Duration::from_millis(300),
        )
        .await;
        assert_eq!(r.err().unwrap().code, "timeout");
    }
}
