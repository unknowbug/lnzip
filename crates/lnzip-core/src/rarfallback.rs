//! RAR 回退通路：7-Zip 不支持某些 RAR5 方法（如 RAR 7 的 `v6`），
//! 系统若有 `unrar` 就交给它解。
//!
//! 触发条件（由 app 层判断）：7-Zip 报 `Unsupported Method` 且档案是 RAR。

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use crate::seven::{Event, SevenError};

/// 找可用的 RAR 解压器（目前只用 unrar：它与 WinRAR 同源，RAR7 方法也认）
pub fn locate() -> Option<PathBuf> {
    let out = Command::new("sh")
        .arg("-c")
        .arg("command -v unrar")
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if p.is_empty() {
        None
    } else {
        Some(PathBuf::from(p))
    }
}

/// 这个文件是不是 RAR（按魔数，不看扩展名）
pub fn looks_like_rar(path: &Path) -> bool {
    let mut head = [0u8; 8];
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    if f.read(&mut head).unwrap_or(0) < 7 {
        return false;
    }
    head.starts_with(b"Rar!\x1a\x07")
}

/// unrar 的进度/错误行里，哪些算"需要口令"
pub fn looks_like_password_error(msg: &str) -> bool {
    let l = msg.to_lowercase();
    l.contains("password")
        || l.contains("encrypted")
        || l.contains("checksum error in the encrypted file")
        || l.contains("无法打开加密")
}

/// 用 unrar 解压。参数与 7z 版本保持一致：
/// `names` 为空 = 全部；`dest` 是目标目录；`password` 为空则不带 `-p`。
pub fn extract(
    archive: &Path,
    dest: &Path,
    names: &[String],
    password: Option<&str>,
    cancel: &Arc<AtomicBool>,
    mut cb: impl FnMut(Event),
) -> Result<i32, SevenError> {
    let Some(exe) = locate() else {
        return Err(SevenError::NotFound);
    };
    // 先快速验证口令（unrar l 只读文件头），口令错就别在目标目录留下 0 字节残file
    if let Some(exe0) = locate() {
        let mut chk: Vec<String> = vec!["l".into(), "-idq".into()];
        match password {
            Some(pw) if !pw.is_empty() => chk.push(format!("-p{pw}")),
            _ => chk.push("-p-".into()),
        }
        chk.push(archive.to_string_lossy().into_owned());
        if let Ok(out) = Command::new(&exe0)
            .args(&chk)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .output()
        {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
            if out.status.code() != Some(0) && looks_like_password_error(&text) {
                cb(Event::Log(text.lines().next().unwrap_or("密码不正确").to_string()));
                return Ok(11); // unrar 的「密码错误」退出码
            }
        }
    }

    let mut args: Vec<String> = vec!["x".into(), "-o+".into(), "-y".into(), "-idq".into()];
    if let Some(pw) = password {
        if !pw.is_empty() {
            args.push(format!("-p{pw}"));
        } else {
            // 空口令也要显式给，避免 unrar 停下来等输入
            args.push("-p-".into());
        }
    } else {
        args.push("-p-".into());
    }
    args.push(archive.to_string_lossy().into_owned());
    if !names.is_empty() {
        args.extend(names.iter().cloned());
    }
    // 目标目录必须带结尾分隔符，否则 unrar 会当成文件名
    args.push(format!("{}/", dest.display()));

    let mut child = Command::new(&exe)
        .args(&args)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(SevenError::Io)?;

    let stderr = child.stderr.take().expect("stderr piped");
    let err_handle = thread::spawn(move || {
        let mut s = String::new();
        let _ = BufReader::new(stderr).read_to_string(&mut s);
        s
    });

    let mut stdout = child.stdout.take().expect("stdout piped");
    let mut buf = vec![0u8; 8192];
    let mut line: Vec<u8> = Vec::new();
    let mut last_pct = 0u32;
    loop {
        if cancel.load(Ordering::SeqCst) {
            let _ = child.kill();
            break;
        }
        match stdout.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                for &b in &buf[..n] {
                    if b == b'\r' || b == b'\n' {
                        emit(&line, &mut last_pct, &mut cb);
                        line.clear();
                    } else if b != 0x08 {
                        line.push(b);
                    }
                    if line.len() > 4096 {
                        line.clear();
                    }
                }
            }
            Err(_) => break,
        }
    }
    emit(&line, &mut last_pct, &mut cb);
    let status = child.wait().map_err(SevenError::Io)?;
    let log = err_handle.join().unwrap_or_default();
    for l in log.lines().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        cb(Event::Log(l.to_string()));
    }
    Ok(status.code().unwrap_or(-1))
}

fn emit<F: FnMut(Event)>(line: &[u8], last_pct: &mut u32, cb: &mut F) {
    let t = String::from_utf8_lossy(line);
    let t = t.trim();
    if t.is_empty() {
        return;
    }
    // unrar 的进度形如 "Extracting  A269.jpg   45%"
    if let Some(idx) = t.find('%') {
        let head: String = t[..idx]
            .chars()
            .rev()
            .take_while(|c| c.is_ascii_digit())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        if let Ok(p) = head.trim().parse::<u32>() {
            if p <= 100 && p != *last_pct {
                *last_pct = p;
                cb(Event::Percent(p));
                return;
            }
        }
    }
    if t.starts_with("Extracting") || t.starts_with("...") {
        let name = t.split_whitespace().nth(1).unwrap_or("").to_string();
        if !name.is_empty() {
            cb(Event::Item(name));
        }
        return;
    }
    if t.contains("ERROR") || t.contains("Cannot") || t.contains("Warning") {
        cb(Event::Log(t.to_string()));
    }
}

/// 用 unrar 测试档案完整性（对应 7z 的 `t`）
pub fn test(
    archive: &Path,
    password: Option<&str>,
    cancel: &Arc<AtomicBool>,
    mut cb: impl FnMut(Event),
) -> Result<i32, SevenError> {
    let Some(exe) = locate() else {
        return Err(SevenError::NotFound);
    };
    let mut args: Vec<String> = vec!["t".into(), "-idq".into()];
    match password {
        Some(pw) if !pw.is_empty() => args.push(format!("-p{pw}")),
        _ => args.push("-p-".into()),
    }
    args.push(archive.to_string_lossy().into_owned());
    let out = Command::new(&exe)
        .args(&args)
        .env("LC_ALL", "C")
        .env("LANG", "C")
        .stdin(Stdio::null())
        .output()
        .map_err(SevenError::Io)?;
    if cancel.load(Ordering::SeqCst) {
        return Ok(255);
    }
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        let t = line.trim();
        if !t.is_empty() && (t.contains("ERROR") || t.contains("All OK") || t.contains("Warning")) {
            cb(Event::Log(t.to_string()));
        }
    }
    for line in String::from_utf8_lossy(&out.stderr).lines() {
        let t = line.trim();
        if !t.is_empty() {
            cb(Event::Log(t.to_string()));
        }
    }
    cb(Event::Percent(100));
    Ok(out.status.code().unwrap_or(-1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_parsing() {
        let mut p = 0u32;
        let mut got = Vec::new();
        emit(b"Extracting  A269.jpg  45%", &mut p, &mut |e| {
            if let Event::Percent(v) = e {
                got.push(v)
            }
        });
        assert_eq!(got, vec![45]);
        emit(b"...   A269.jpg   100%", &mut p, &mut |e| {
            if let Event::Percent(v) = e {
                got.push(v)
            }
        });
        assert_eq!(got, vec![45, 100]);
        // 同一百分比不重复上报
        emit(b"Extracting  a.jpg  100%", &mut p, &mut |e| {
            if let Event::Percent(v) = e {
                got.push(v)
            }
        });
        assert_eq!(got, vec![45, 100]);
    }

    #[test]
    fn rar_magic() {
        let p = std::env::temp_dir().join(format!("lnzip-rar-{}", std::process::id()));
        std::fs::write(&p, b"Rar!\x1a\x07\x01\x00rest").unwrap();
        assert!(looks_like_rar(&p));
        std::fs::write(&p, b"PK\x03\x04").unwrap();
        assert!(!looks_like_rar(&p));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn password_error_detection() {
        assert!(looks_like_password_error("ERROR: Enter password (will not be echoed)"));
        assert!(looks_like_password_error("Checksum error in the encrypted file"));
        assert!(!looks_like_password_error("All OK"));
    }
}
