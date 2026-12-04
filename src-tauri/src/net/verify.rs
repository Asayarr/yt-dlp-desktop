use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

pub fn sha256_file(path: &Path) -> std::io::Result<String> {
    let mut f = std::fs::File::open(path)?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

pub fn sha256_bytes(data: &[u8]) -> String {
    hex::encode(Sha256::digest(data))
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// 从校验和文本中取出 `file_name` 对应的 SHA-256。
/// 支持：`<hash>  <name>`、`<hash> *<name>`（多行，如 SHA2-256SUMS / checksums.sha256 / SHASUMS256.txt），
/// 以及整个文件只有一个 `<hash>`（可带文件名）的单文件校验。
pub fn parse_sha_sums(text: &str, file_name: &str) -> Option<String> {
    let text = text.trim_start_matches('\u{feff}');
    if let Some(h) = parse_get_filehash(text, file_name) {
        return Some(h);
    }
    let mut lone: Option<String> = None;
    let mut lines = 0;
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        lines += 1;
        let mut it = line.splitn(2, char::is_whitespace);
        let hash = it.next().unwrap_or("");
        if !is_sha256_hex(hash) {
            continue;
        }
        let rest = it.next().map(|s| s.trim().trim_start_matches('*')).unwrap_or("");
        // 兼容 `./name` 与路径前缀
        let base = rest.rsplit(['/', '\\']).next().unwrap_or(rest);
        if rest.is_empty() {
            lone = Some(hash.to_ascii_lowercase());
        } else if base.eq_ignore_ascii_case(file_name) {
            return Some(hash.to_ascii_lowercase());
        }
    }
    if lines == 1 {
        return lone;
    }
    None
}

/// PowerShell `Get-FileHash | Format-List` 的输出（Deno 的 .sha256sum 就是这种格式）：
/// `Algorithm : SHA256` / `Hash      : XXXX` / `Path      : C:\...\name.zip`
fn parse_get_filehash(text: &str, file_name: &str) -> Option<String> {
    let mut hash = None;
    let mut path = None;
    for line in text.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let v = v.trim();
            match k.trim().to_ascii_lowercase().as_str() {
                "hash" if is_sha256_hex(v) => hash = Some(v.to_ascii_lowercase()),
                "path" => path = Some(v.to_string()),
                _ => {}
            }
        }
    }
    let hash = hash?;
    match path {
        Some(p) => {
            let base = p.rsplit(['/', '\\']).next().unwrap_or(&p);
            base.eq_ignore_ascii_case(file_name).then_some(hash)
        }
        None => Some(hash),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const H2: &str = "BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB";

    #[test]
    fn sha256_of_known_input() {
        assert_eq!(
            sha256_bytes(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn sha256_file_matches_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f.bin");
        std::fs::write(&p, b"abc").unwrap();
        assert_eq!(sha256_file(&p).unwrap(), sha256_bytes(b"abc"));
    }

    #[test]
    fn parses_multi_line_sums() {
        let t = format!("{H1}  yt-dlp\n{H2} *yt-dlp.exe\n{H1}  other.zip\n");
        assert_eq!(parse_sha_sums(&t, "yt-dlp.exe").as_deref(), Some(H2.to_lowercase().as_str()));
        assert_eq!(parse_sha_sums(&t, "yt-dlp").as_deref(), Some(H1));
        assert_eq!(parse_sha_sums(&t, "missing.zip"), None);
    }

    #[test]
    fn parses_single_hash_file() {
        assert_eq!(parse_sha_sums(H1, "anything.zip").as_deref(), Some(H1));
        assert_eq!(parse_sha_sums(&format!("{H1}  deno.zip\n"), "deno.zip").as_deref(), Some(H1));
        // 单行但文件名不同 => 不能当作匹配
        assert_eq!(parse_sha_sums(&format!("{H1}  deno.zip\n"), "other.zip"), None);
    }

    #[test]
    fn handles_path_prefix_and_case() {
        let t = format!("{H1}  ./dist/Node-V1-Win-X64.zip\n{H2}  x.zip\n");
        assert_eq!(parse_sha_sums(&t, "node-v1-win-x64.zip").as_deref(), Some(H1));
    }

    #[test]
    fn parses_powershell_get_filehash_format() {
        let t = "\r\nAlgorithm : SHA256\r\nHash      : CBA84B26E0DF5AE7F74FC66B86A95B866872A86292EBD84FA1E959927EDD93BF\r\nPath      : C:\\a\\deno\\deno\\target\\release\\deno-x86_64-pc-windows-msvc.zip\r\n\r\n";
        assert_eq!(
            parse_sha_sums(t, "deno-x86_64-pc-windows-msvc.zip").as_deref(),
            Some("cba84b26e0df5ae7f74fc66b86a95b866872a86292ebd84fa1e959927edd93bf")
        );
        // 文件名不一致 => 不采信
        assert_eq!(parse_sha_sums(t, "other.zip"), None);
    }

    #[test]
    fn ignores_garbage() {
        assert_eq!(parse_sha_sums("<html>404</html>", "a.zip"), None);
        assert_eq!(parse_sha_sums("", "a.zip"), None);
    }
}
