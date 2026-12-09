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

/// 失败原因分类：报错要说人话，别把所有失败混成一句。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// 文件名编码（非 UTF-8 / 区域设置不支持）
    Encoding,
    /// 目标里同名条目是目录（或反之）
    NameConflict,
    /// 口令
    Password,
    /// 其它
    Other,
}

/// 从 unrar/7z 的输出里判断失败类型，并挑出可疑的条目名。
pub fn classify_failure(log: &str) -> (FailureKind, Vec<String>) {
    let mut names = Vec::new();
    let mut encoding = false;
    let mut conflict = false;
    let mut password = false;
    for line in log.lines() {
        let l = line.trim();
        if l.is_empty() {
            continue;
        }
        let low = l.to_lowercase();
        if low.contains("incorrect password") || low.contains("wrong password") || low.contains("encrypted") {
            password = true;
        }
        if low.contains("is a directory") || low.contains("already exists") || low.contains("directory not empty") {
            conflict = true;
        }
        // 取路径/名字：unrar 形如 "Cannot create <path> : <原因>"，
        // 7z 形如 "ERROR: Cannot create folder : errno=17 : File exists : <path>"。
        // 优先取已知前缀后的路径，否则退回最后一个 ": " 之后。
        let mut got = None;
        for prefix in ["Cannot create ", "Cannot open ", "Cannot delete ", "ERROR: Cannot create "] {
            if let Some(rest) = l.strip_prefix(prefix) {
                let path = rest.split(" : ").next().unwrap_or(rest).trim();
                if !path.is_empty() {
                    got = Some(path.to_string());
                }
                break;
            }
        }
        if got.is_none() {
            if let Some(idx) = l.rfind(" : ") {
                let tail = l[idx + 3..].trim();
                if !tail.is_empty() {
                    got = Some(tail.to_string());
                }
            }
        }
        if let Some(g) = got {
            names.push(g);
        }
        // 只要这行里出现非 ASCII 字符（日文/乱码名），就算编码问题线索
        if l.contains("No files to extract") || !l.is_ascii() {
            encoding = true;
        }
        if low.contains("invalid") && low.contains("name") {
            encoding = true;
        }
    }
    // 名字里出现非 ASCII（日文/乱码）也判为编码问题
    if names.iter().any(|n| !n.is_ascii()) {
        encoding = true;
    }
    // 优先级：口令 > 编码（含非 ASCII 名字）> 同名冲突 > 其它。
    // 注意顺序：日文名的失败也常伴随 "Is a directory"，必须判成编码问题，
    // 不能误报成路径冲突（用户明确吐槽过这一点）。
    let non_ascii_name = names.iter().any(|n| !n.is_ascii());
    let kind = if password {
        FailureKind::Password
    } else if non_ascii_name || encoding {
        FailureKind::Encoding
    } else if conflict {
        FailureKind::NameConflict
    } else {
        FailureKind::Other
    };
    (kind, names)
}

/// unrar 的本地化：用 UTF-8 的 C 区域。
///
/// 必须是 `C.UTF-8` 而不是 `C`——`C` 区域下 unrar 认不出非 ASCII 文件名
/// （日文名会报 "No files to extract" 或直接漏解），实测某 2 万条目的 RAR
/// 在 `C` 下有 15 个日文名文件解不出来，换 `C.UTF-8` 后全部正常。
/// 同时 `C.UTF-8` 下消息仍是英文，口令/错误关键字解析不受影响。
/// 只验口令，不解压：`unrar l` 读文件头即知对错。
/// 返回 Ok(true)=口令可用，Ok(false)=口令错/缺失，Err=工具缺失等。
pub fn verify_password(archive: &Path, password: Option<&str>) -> std::io::Result<bool> {
    let Some(exe) = locate() else {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, "no unrar"));
    };
    let mut args: Vec<String> = vec!["l".into(), "-idq".into()];
    match password {
        Some(pw) if !pw.is_empty() => args.push(format!("-p{pw}")),
        _ => args.push("-p-".into()),
    }
    args.push(archive.to_string_lossy().into_owned());
    let out = Command::new(&exe)
        .args(&args)
        .env("LC_ALL", "C.UTF-8")
        .stdin(Stdio::null())
        .output()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    if out.status.success() {
        return Ok(true);
    }
    Ok(!looks_like_password_error(&text))
}

/// 从 `unrar l` 的输出里取总解压大小（用于进度估算）
pub fn parse_total_size(listing: &str) -> Option<u64> {
    let mut total = 0u64;
    let mut seen = false;
    for line in listing.lines() {
        // 条目行形如： "*   ..A.... 3224877109  2026-12-05 23:31  A269.jpg"
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() >= 4 {
            let maybe_size = if cols[0] == "*" { cols.get(2) } else { cols.get(1) };
            let maybe_date = if cols[0] == "*" { cols.get(3) } else { cols.get(2) };
            if let (Some(sz), Some(date)) = (maybe_size, maybe_date) {
                if date.len() == 10 && date.as_bytes()[4] == b'-' {
                    if let Ok(v) = sz.parse::<u64>() {
                        total += v;
                        seen = true;
                    }
                }
            }
        }
    }
    if seen {
        Some(total)
    } else {
        None
    }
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
    let mut total_hint: u64 = 0;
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
            .env("LC_ALL", "C.UTF-8")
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
            if out.status.code() == Some(0) {
                total_hint = parse_total_size(&text).unwrap_or(0);
            }
        }
    }

    // 不要加 -idq / -idp：-idq 全静默，-idp 只留 OK，两种都把百分比吃掉。
    // 默认输出里才有 "Extracting  big.bin  13%\b\b\b\b 27%…" 这样的进度。
    let mut args: Vec<String> = vec!["x".into(), "-o+".into(), "-y".into()];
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
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8")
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

    // 监控线程：按目标目录已落地字节数算百分比。
    // unrar 的百分比输出并非所有版本/场景都有，这个兜底保证进度条一定动。
    let _cancel_mon = cancel.clone();
    let dest_mon = dest.to_path_buf();
    let pct_cell = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let pct_cell2 = pct_cell.clone();
    let running = std::sync::Arc::new(AtomicBool::new(true));
    let running2 = running.clone();
    let mon = if total_hint > 0 {
        Some(thread::spawn(move || {
            let mut last = u32::MAX;
            while running2.load(Ordering::SeqCst) {
                let done = dir_size(&dest_mon);
                let p = (done.min(total_hint) * 100)
                    .checked_div(total_hint)
                    .map(|v| v.min(99) as u32)
                    .unwrap_or(0);
                if p != last {
                    pct_cell2.store(p, Ordering::SeqCst);
                    last = p;
                }
                thread::sleep(std::time::Duration::from_millis(250));
            }
        }))
    } else {
        None
    };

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
                    // unrar 用 \b 回退刷新同一行，必须当分隔符处理，否则 token 永远不完整
                    if b == b'\r' || b == b'\n' || b == 0x08 {
                        emit(&line, &mut last_pct, &mut cb);
                        line.clear();
                    } else {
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
    running.store(false, Ordering::SeqCst);
    if let Some(h) = mon {
        let _ = h.join();
    }
    let mon_pct = pct_cell.load(Ordering::SeqCst);
    if mon_pct > last_pct && status.success() {
        cb(Event::Percent(mon_pct.min(99)));
    }
    if status.success() {
        cb(Event::Percent(100));
    }
    let log = err_handle.join().unwrap_or_default();
    for l in log.lines().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        cb(Event::Log(l.to_string()));
    }
    Ok(status.code().unwrap_or(-1))
}

fn dir_size(p: &Path) -> u64 {
    let mut total = 0u64;
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            if let Ok(md) = e.metadata() {
                if md.is_dir() {
                    total += dir_size(&e.path());
                } else {
                    total += md.len();
                }
            }
        }
    }
    total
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
    // "Extracting from /x/y.rar" 是横幅行，不是条目名
    if t.starts_with("Extracting from") {
        return;
    }
    if t.starts_with("Extracting") || t.starts_with("...") {
        let name = t.split_whitespace().nth(1).unwrap_or("").to_string();
        if !name.is_empty() {
            // unrar 打的是目标路径，去掉目录前缀更好看
            let short = name.rsplit('/').next().unwrap_or(&name).to_string();
            cb(Event::Item(short));
        }
        return;
    }
    if t.starts_with("All OK") {
        cb(Event::Percent(100));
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
    let mut args: Vec<String> = vec!["t".into(), "-y".into()];
    match password {
        Some(pw) if !pw.is_empty() => args.push(format!("-p{pw}")),
        _ => args.push("-p-".into()),
    }
    args.push(archive.to_string_lossy().into_owned());
    let out = Command::new(&exe)
        .args(&args)
        .env("LC_ALL", "C.UTF-8")
        .env("LANG", "C.UTF-8")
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
    fn total_size_parsing() {
        let out = "\nUNRAR 7.23 freeware\n\nArchive: /x/A269.zip\nDetails: RAR 5\n\n Attributes       Size     Date    Time   Name\n----------- ----------  ---------- -----  ----\n*   ..A.... 3224877109  2026-12-05 23:31  A269.jpg\n----------- ----------  ---------- -----  ----\n           3224877109                    1\n";
        assert_eq!(parse_total_size(out), Some(3_224_877_109));
        let two = " Attributes       Size     Date    Time   Name\n----------- ----------  ---------- -----  ----\n    ..A.... 30000000  2026-12-09 00:10  big.bin\n    ..A....        2  2026-12-09 00:10  a.txt\n----------- ----------  ---------- -----  ----\n           30000002                    2\n";
        assert_eq!(parse_total_size(two), Some(30_000_002));
        assert_eq!(parse_total_size("no files"), None);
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

    #[test]
    fn classifies_encoding_failures() {
        let log = "Cannot create /x/A269/RGSS3_バトラー表示拡張.rb : Is a directory";
        let (k, names) = classify_failure(log);
        assert_eq!(k, FailureKind::Encoding, "日文名应判为编码问题: {names:?}");
    }

    #[test]
    fn classifies_conflicts_and_password() {
        let (k, _) = classify_failure("ERROR: Cannot create file : Is a directory : /x/Tower");
        assert_eq!(k, FailureKind::NameConflict);
        let (k2, _) = classify_failure("ERROR: Incorrect password for a.txt");
        assert_eq!(k2, FailureKind::Password);
        let (k3, _) = classify_failure("ERROR: something odd");
        assert_eq!(k3, FailureKind::Other);
    }
}
