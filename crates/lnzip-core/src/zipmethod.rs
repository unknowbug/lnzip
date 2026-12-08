//! ZIP 压缩方法诊断与救援。
//!
//! 7-Zip 26.02 的 codec 表里**没有 Zstd**（`7z i` 的 Codecs 段可核对），遇到
//! 这类条目会报 `ERROR: Unsupported Method : <文件名>`。这条报错只说"不支持"，
//! 不说是什么方法，也不说怎么办——本模块补上这两件事：
//!
//! * `unsupported()`：读中央目录，把 7-Zip 不认识的条目连同方法号一起列出来；
//! * `rescue()`：对 Zstd(93) / XZ(95) 这类"系统里有对应命令行工具"的方法，
//!   直接读原始压缩流交给 `zstd -d` / `xz -d` 解，绕开 7-Zip。

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const SIG_CD: u32 = 0x0201_4b50;
const SIG_EOCD: u32 = 0x0605_4b50;

/// 7-Zip 26.02 `7z i` Codecs 段能解的方法（ZIP 相关部分）
fn known_by_7z(m: u16) -> bool {
    // 依据 `7z i` 的 Codecs 段（26.02）：Copy/Deflate/Deflate64/BZip2/LZMA/PPMd/AES。
    // Zstd(93) 与 XZ(95) 不在其中 —— 这正是 `Unsupported Method` 的常见来源。
    matches!(m, 0 | 8 | 9 | 12 | 14 | 98 | 99)
}

/// 方法号 → 人话
pub fn method_name(m: u16) -> String {
    let s = match m {
        0 => "存储（无压缩）",
        1 => "Shrink",
        6 => "Implode",
        8 => "Deflate",
        9 => "Deflate64",
        12 => "BZip2",
        14 => "LZMA",
        18 => "IBM TERSE",
        19 => "IBM LZ77",
        93 => "Zstd",
        94 => "MP3",
        95 => "XZ",
        96 => "JPEG",
        97 => "WavPack",
        98 => "PPMd",
        99 => "AES 加密",
        _ => "未知/私有方法",
    };
    format!("{s}（method={m}）")
}

/// 能否用系统命令行工具救回来：声明的方法 → 工具
pub fn rescue_tool(m: u16) -> Option<(&'static str, &'static [&'static str])> {
    match m {
        93 => Some(("zstd", &["-d", "-c", "-q"])),
        95 => Some(("xz", &["-d", "-c"])),
        _ => None,
    }
}

/// 声明的方法未知时，按**数据自身魔数**猜编解码器。
///
/// 伪装包/私有打包器经常谎报方法号（method=200 之类），但载荷本身还是标准流：
/// zstd(28 B5 2F FD) / xz(FD 37 7A 58 5A) / bzip2(BZh) / gzip(1F 8B)。
pub fn sniff_tool(head: &[u8]) -> Option<(&'static str, &'static [&'static str])> {
    let m = |sig: &[u8]| head.len() >= sig.len() && &head[..sig.len()] == sig;
    if m(&[0x28, 0xb5, 0x2f, 0xfd]) {
        return Some(("zstd", &["-d", "-c", "-q"]));
    }
    if m(&[0xfd, b'7', b'z', b'X', b'Z', 0x00]) {
        return Some(("xz", &["-d", "-c"]));
    }
    if m(b"BZh") {
        return Some(("bzip2", &["-d", "-c"]));
    }
    if m(&[0x1f, 0x8b]) {
        return Some(("gzip", &["-d", "-c"]));
    }
    None
}

#[derive(Clone, Debug)]
pub struct RawEntry {
    pub name: String,
    pub method: u16,
    pub flags: u16,
    pub comp_size: u64,
    pub uncomp_size: u64,
    pub data_offset: u64,
}

fn rd_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn rd_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// 读中央目录，返回全部条目（只解析救援需要的字段）
pub fn entries(path: &Path) -> io::Result<Vec<RawEntry>> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    if size < 22 {
        return Ok(Vec::new());
    }
    // 找 EOCD
    let tail = (65557u64).min(size);
    let mut buf = vec![0u8; tail as usize];
    f.seek(SeekFrom::Start(size - tail))?;
    f.read_exact(&mut buf)?;
    let mut eocd = None;
    let mut i = buf.len();
    while i >= 4 {
        i -= 1;
        if i + 22 <= buf.len() && rd_u32(&buf, i) == SIG_EOCD {
            let cmt = rd_u16(&buf, i + 20) as u64;
            if (size - tail) + i as u64 + 22 + cmt == size {
                eocd = Some(i);
                break;
            }
        }
    }
    let Some(i) = eocd else { return Ok(Vec::new()) };
    let n = rd_u16(&buf, i + 10) as usize;
    let cd_size = rd_u32(&buf, i + 12) as u64;
    let mut cd_off = rd_u32(&buf, i + 16) as u64;

    // 伪装包（JPG/PNG/MP4 里塞 ZIP）里，中央目录记录的是**相对 ZIP 负载**的偏移，
    // 直接按记录值去读会读到垃圾 → 必须先问 zipfix 要前缀长度。
    let mut prefix = 0u64;
    if let Ok(Some(crate::zipfix::ZipFix::Prefixed(p))) = crate::zipfix::analyze(path) {
        prefix = p.prefix_len;
        cd_off += prefix;
    }
    if cd_size == 0 || cd_size > size {
        return Ok(Vec::new());
    }
    // 中央目录可能在文件里任意位置（拼接过的档案由 zipfix 处理，这里按记录值读）
    let mut cd = vec![0u8; cd_size as usize];
    f.seek(SeekFrom::Start(cd_off))?;
    if f.read(&mut cd)? < 46 {
        return Ok(Vec::new());
    }
    let mut out = Vec::with_capacity(n);
    let mut pos = 0usize;
    for _ in 0..n {
        if pos + 46 > cd.len() || rd_u32(&cd, pos) != SIG_CD {
            break;
        }
        let flags = rd_u16(&cd, pos + 8);
        let method = rd_u16(&cd, pos + 10);
        let comp = rd_u32(&cd, pos + 20) as u64;
        let uncomp = rd_u32(&cd, pos + 24) as u64;
        let nlen = rd_u16(&cd, pos + 28) as usize;
        let elen = rd_u16(&cd, pos + 30) as usize;
        let clen = rd_u16(&cd, pos + 32) as usize;
        let lho_raw = rd_u32(&cd, pos + 42) as u64;
        let name = String::from_utf8_lossy(&cd[pos + 46..(pos + 46 + nlen).min(cd.len())]).into_owned();
        let lho = lho_raw + prefix;
        out.push(RawEntry {
            name,
            method,
            flags,
            comp_size: comp,
            uncomp_size: uncomp,
            data_offset: 0, // 稍后按本地头计算
        });
        // 用本地头算数据起点（本地头的 name/extra 长度可能与中央目录不同）
        let mut lh = [0u8; 30];
        if f.seek(SeekFrom::Start(lho)).is_ok() && f.read(&mut lh).is_ok() && rd_u32(&lh, 0) == 0x0403_4b50 {
            let lnlen = rd_u16(&lh, 26) as u64;
            let lelen = rd_u16(&lh, 28) as u64;
            if let Some(e) = out.last_mut() {
                e.data_offset = lho + 30 + lnlen + lelen;
            }
        }
        pos += 46 + nlen + elen + clen;
    }
    Ok(out)
}

/// 7-Zip 解不了的条目（方法号不在其 codec 表内）
pub fn unsupported(path: &Path) -> io::Result<Vec<RawEntry>> {
    Ok(entries(path)?
        .into_iter()
        .filter(|e| !known_by_7z(e.method))
        .collect())
}

#[derive(Debug, Default)]
pub struct RescueReport {
    pub ok: usize,
    pub skipped: Vec<(String, String)>,
    pub failed: Vec<(String, String)>,
}

/// 用系统工具把 Zstd / XZ 条目解出来（写到 `dest`，保持目录结构）。
/// `names` 为空表示全部；`only` 可限定要救的条目名。
pub fn rescue(path: &Path, dest: &Path, only: &[String]) -> io::Result<RescueReport> {
    let mut report = RescueReport::default();
    let list = unsupported(path)?;
    for e in list {
        if !only.is_empty() && !only.iter().any(|n| n == &e.name) {
            continue;
        }
        if e.flags & 0x1 != 0 {
            report.skipped.push((e.name.clone(), "条目已加密，救援不支持".into()));
            continue;
        }
        // 先看声明的方法，再看数据魔数（私有打包器常谎报方法号）
        let tool = rescue_tool(e.method).or_else(|| {
            let mut f = File::open(path).ok()?;
            f.seek(SeekFrom::Start(e.data_offset)).ok()?;
            let mut head = [0u8; 6];
            let n = f.read(&mut head).ok()?;
            sniff_tool(&head[..n])
        });
        let Some((tool, args)) = tool else {
            report.skipped.push((
                e.name.clone(),
                format!("{}，且载荷不是已知压缩流", method_name(e.method)),
            ));
            continue;
        };
        match run_tool(path, &e, tool, args, dest) {
            Ok(()) => report.ok += 1,
            Err(err) => report.failed.push((e.name.clone(), err.to_string())),
        }
    }
    Ok(report)
}

fn run_tool(
    archive: &Path,
    e: &RawEntry,
    tool: &str,
    args: &[&str],
    dest: &Path,
) -> io::Result<()> {
    if which(tool).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("系统里没有 {tool} 命令"),
        ));
    }
    let out_path: PathBuf = dest.join(e.name.trim_start_matches('/'));
    if let Some(p) = out_path.parent() {
        std::fs::create_dir_all(p)?;
    }
    let mut src = File::open(archive)?;
    src.seek(SeekFrom::Start(e.data_offset))?;

    let mut child = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::from(File::create(&out_path)?))
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdin = child.stdin.take().expect("piped");
    let mut left = e.comp_size;
    let mut buf = vec![0u8; 1 << 20];
    while left > 0 {
        let want = buf.len().min(left as usize);
        let n = src.read(&mut buf[..want])?;
        if n == 0 {
            break;
        }
        if stdin.write_all(&buf[..n]).is_err() {
            break;
        }
        left -= n as u64;
    }
    drop(stdin);
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let msg = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let _ = std::fs::remove_file(&out_path);
        return Err(io::Error::other(if msg.is_empty() {
            format!("{tool} 退出码 {:?}", out.status.code())
        } else {
            msg
        }));
    }
    Ok(())
}

fn which(cmd: &str) -> Option<PathBuf> {
    let out = Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {cmd}"))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    /// 造一个只含中央目录的单条目 zip（内容随意，只为测解析与方法分类）
    fn fake_zip(method: u16, name: &str) -> Vec<u8> {
        let payload = [0u8; 4];
        let mut out = Vec::new();
        let lho = 0u32;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]); // time/date/crc
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&payload);

        let cd_off = out.len() as u32;
        let cd_start = out.len();
        out.extend_from_slice(&SIG_CD.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0u8; 8]);
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&4u32.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&lho.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        let cd_size = (out.len() - cd_start) as u32;

        out.extend_from_slice(&SIG_EOCD.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_off.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn tmp(n: &str) -> PathBuf {
        std::env::temp_dir().join(format!("lnzip-zm-{}-{n}", std::process::id()))
    }

    #[test]
    fn known_methods_are_not_flagged() {
        for m in [0u16, 8, 9, 12, 14, 98, 99] {
            let p = tmp(&format!("known{m}.zip"));
            std::fs::write(&p, fake_zip(m, "a.txt")).unwrap();
            assert!(unsupported(&p).unwrap().is_empty(), "method {m} 不该判为不支持");
            let _ = std::fs::remove_file(&p);
        }
    }

    #[test]
    fn zstd_and_unknown_are_flagged() {
        for m in [93u16, 95, 200] {
            let p = tmp(&format!("un{m}.zip"));
            std::fs::write(&p, fake_zip(m, "A269.jpg")).unwrap();
            let list = unsupported(&p).unwrap();
            assert_eq!(list.len(), 1, "method {m} 应判为不支持");
            assert_eq!(list[0].name, "A269.jpg");
            assert_eq!(list[0].method, m);
            assert!(list[0].data_offset > 0, "数据起点应已算出");
            let _ = std::fs::remove_file(&p);
        }
        assert!(method_name(93).contains("Zstd"));
        assert!(method_name(200).contains("未知"));
    }

    #[test]
    fn rescue_zstd_entry() {
        if which("zstd").is_none() {
            eprintln!("skip: 没有 zstd 命令");
            return;
        }
        // 用 zstd 命令行生成压缩流，再塞进 zip（method=93）
        let payload = b"hello zstd rescue\n";
        let mut comp = Command::new("zstd")
            .arg("-q")
            .arg("-c")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        comp.stdin.take().unwrap().write_all(payload).unwrap();
        let out = comp.wait_with_output().unwrap();
        let comp_data = out.stdout;

        let name = "dir/hello.txt";
        let mut z = Vec::new();
        z.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        z.extend_from_slice(&63u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&93u16.to_le_bytes());
        z.extend_from_slice(&[0u8; 8]);
        z.extend_from_slice(&(comp_data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(name.as_bytes());
        z.extend_from_slice(&comp_data);
        let cd_off = z.len() as u32;
        let cd_start = z.len();
        z.extend_from_slice(&SIG_CD.to_le_bytes());
        z.extend_from_slice(&63u16.to_le_bytes());
        z.extend_from_slice(&63u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&93u16.to_le_bytes());
        z.extend_from_slice(&[0u8; 8]);
        z.extend_from_slice(&(comp_data.len() as u32).to_le_bytes());
        z.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        z.extend_from_slice(&(name.len() as u16).to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u32.to_le_bytes());
        z.extend_from_slice(&0u32.to_le_bytes());
        z.extend_from_slice(name.as_bytes());
        let cd_size = (z.len() - cd_start) as u32;
        z.extend_from_slice(&SIG_EOCD.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());
        z.extend_from_slice(&1u16.to_le_bytes());
        z.extend_from_slice(&1u16.to_le_bytes());
        z.extend_from_slice(&cd_size.to_le_bytes());
        z.extend_from_slice(&cd_off.to_le_bytes());
        z.extend_from_slice(&0u16.to_le_bytes());

        let arc = tmp("rescue.zip");
        let dest = tmp("rescue-out");
        let _ = std::fs::remove_dir_all(&dest);
        std::fs::create_dir_all(&dest).unwrap();
        std::fs::write(&arc, &z).unwrap();

        let rep = rescue(&arc, &dest, &[]).unwrap();
        assert_eq!(rep.ok, 1, "{rep:?}");
        let got = std::fs::read_to_string(dest.join("dir/hello.txt")).unwrap();
        assert_eq!(got.as_bytes(), payload);
        let _ = std::fs::remove_file(&arc);
        let _ = std::fs::remove_dir_all(&dest);
    }

    #[test]
    fn prefixed_zip_entries_are_found() {
        // JPG 前缀 + ZIP（中央目录偏移相对负载）—— 伪装包的典型形态
        let mut jpg = vec![0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x10];
        jpg.extend_from_slice(b"JFIF\0");
        jpg.extend(std::iter::repeat(b'X').take(3000));
        let mut z = fake_zip(200, "A269.jpg");
        let payload_len = z.len() - 22; // 去掉 EOCD 后的长度不太好算，直接整体前缀化：
        let _ = payload_len;
        // 把中央目录偏移/本地头偏移都改成"相对负载"（前面加前缀后仍然成立）
        let mut out = jpg.clone();
        out.extend_from_slice(&z);
        // fake_zip 里 lho=0、cd_off=本地头长度，天然就是相对负载
        let p = tmp("prefixed.zip");
        std::fs::write(&p, &out).unwrap();
        let list = unsupported(&p).unwrap();
        assert_eq!(list.len(), 1, "应能定位到 A269.jpg: {list:?}");
        assert_eq!(list[0].name, "A269.jpg");
        assert_eq!(list[0].method, 200);
        assert!(list[0].data_offset > jpg.len() as u64, "数据起点应落在前缀之后");
        let _ = std::fs::remove_file(&p);
        z.clear();
    }
}
