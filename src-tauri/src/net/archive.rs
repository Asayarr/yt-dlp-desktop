use crate::error::{AppError, Result};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// 从 zip 中按**文件名**取出指定文件，平铺写入 `dest_dir`。
/// - 含 `..` / 绝对路径 的条目（zip-slip）一律视为恶意，直接报错；
/// - 同名文件出现多次时，优先取路径中含 `bin/` 的那个；
/// - 找不到任何一个所需文件则报错。
pub fn extract_named(zip_path: &Path, dest_dir: &Path, wanted: &[&str]) -> Result<Vec<PathBuf>> {
    let file = fs::File::open(zip_path)?;
    let mut archive = zip::ZipArchive::new(file)?;
    fs::create_dir_all(dest_dir)?;

    // name(lower) -> (index, in_bin)
    let mut chosen: Vec<Option<(usize, bool)>> = vec![None; wanted.len()];

    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let raw = entry.name().to_string();
        if entry.enclosed_name().is_none() {
            return Err(AppError::new("zip_unsafe", format!("unsafe path in archive: {raw}")));
        }
        if entry.is_dir() {
            continue;
        }
        let norm = raw.replace('\\', "/");
        let base = norm.rsplit('/').next().unwrap_or(&norm).to_ascii_lowercase();
        let in_bin = norm.to_ascii_lowercase().contains("/bin/");
        for (slot, w) in wanted.iter().enumerate() {
            if base == w.to_ascii_lowercase() {
                match chosen[slot] {
                    Some((_, true)) => {}
                    Some((_, false)) if !in_bin => {}
                    _ => chosen[slot] = Some((i, in_bin)),
                }
            }
        }
    }

    let mut out = Vec::new();
    for (slot, w) in wanted.iter().enumerate() {
        let (idx, _) = chosen[slot]
            .ok_or_else(|| AppError::new("zip_missing", format!("'{w}' not found in archive")))?;
        let mut entry = archive.by_index(idx)?;
        let target = dest_dir.join(w);
        let tmp = dest_dir.join(format!("{w}.tmp"));
        {
            let mut f = fs::File::create(&tmp)?;
            io::copy(&mut entry, &mut f)?;
        }
        if target.exists() {
            fs::remove_file(&target)?;
        }
        fs::rename(&tmp, &target)?;
        out.push(target);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(path: &Path, entries: &[(&str, &[u8])]) {
        let f = fs::File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, data) in entries {
            w.start_file(*name, opts).unwrap();
            w.write_all(data).unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn extracts_flat_and_prefers_bin() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("a.zip");
        make_zip(
            &z,
            &[
                ("ffmpeg-x/doc/ffmpeg.exe", b"WRONG"),
                ("ffmpeg-x/bin/ffmpeg.exe", b"FFMPEG"),
                ("ffmpeg-x/bin/ffprobe.exe", b"FFPROBE"),
                ("ffmpeg-x/README.txt", b"r"),
            ],
        );
        let out = dir.path().join("out");
        let files = extract_named(&z, &out, &["ffmpeg.exe", "ffprobe.exe"]).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(fs::read(out.join("ffmpeg.exe")).unwrap(), b"FFMPEG");
        assert_eq!(fs::read(out.join("ffprobe.exe")).unwrap(), b"FFPROBE");
        assert!(!out.join("README.txt").exists());
    }

    #[test]
    fn overwrites_existing() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("a.zip");
        make_zip(&z, &[("deno.exe", b"NEW")]);
        let out = dir.path().join("out");
        fs::create_dir_all(&out).unwrap();
        fs::write(out.join("deno.exe"), b"OLD").unwrap();
        extract_named(&z, &out, &["deno.exe"]).unwrap();
        assert_eq!(fs::read(out.join("deno.exe")).unwrap(), b"NEW");
    }

    #[test]
    fn rejects_zip_slip() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("evil.zip");
        make_zip(&z, &[("../evil.exe", b"X"), ("deno.exe", b"D")]);
        let out = dir.path().join("out");
        let err = extract_named(&z, &out, &["deno.exe"]).unwrap_err();
        assert_eq!(err.code, "zip_unsafe");
        assert!(!dir.path().join("evil.exe").exists());
    }

    #[test]
    fn errors_when_file_missing() {
        let dir = tempfile::tempdir().unwrap();
        let z = dir.path().join("a.zip");
        make_zip(&z, &[("other.txt", b"x")]);
        let err = extract_named(&z, &dir.path().join("o"), &["deno.exe"]).unwrap_err();
        assert_eq!(err.code, "zip_missing");
    }
}
