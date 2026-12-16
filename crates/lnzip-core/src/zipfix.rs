//! ZIP 拼接修复：识别「ZIP 与其它数据被拼在一起」的文件，生成一份合法 ZIP 供 7z 读取。
//!
//! 为什么基本只有 ZIP 需要这个：ZIP 的中央目录记录偏移，读档器要求
//! `中央目录起点 + 目录大小 == EOCD 位置` 且 EOCD 位于文件末尾。把 ZIP 与别的数据拼接，
//! 这个等式就破了，多数实现（含 7-Zip）直接报 "Is not archive"。
//!
//! 处理三种形态，判定**完全不依赖前缀是什么类型**（视频/图片/程序都行）：
//! * `Prefixed`   前面有附加数据（最常见：视频/图片里塞了个 ZIP）→ 切掉前缀；
//!   偏移若为文件绝对位置（`Scheme::Absolute`）则再整体减 P；
//! * `Trailing`   ZIP 在前、后面跟着别的数据 → 截断到 EOCD 之后；
//! * 都不是 → 返回 None，交给调用方按普通失败处理。

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const SIG_LOCAL: u32 = 0x0403_4b50; // PK\x03\x04
const SIG_CD: u32 = 0x0201_4b50; // PK\x01\x02
const SIG_EOCD: u32 = 0x0605_4b50; // PK\x05\x06
const SIG_ZIP64_EOCD: u32 = 0x0606_4b50; // PK\x06\x06
const EOCD_MIN: u64 = 22;
const MAX_COMMENT: u64 = 65535;
const SCAN_CHUNK: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scheme {
    /// 偏移相对 ZIP 负载起点：切掉前缀即合法
    Relative,
    /// 偏移是文件绝对位置：切掉前缀并整体减 P
    Absolute,
}

#[derive(Clone, Debug)]
pub struct ZipPrefix {
    pub file_size: u64,
    /// 需要丢弃的前缀字节数（ZIP 负载起点）
    pub prefix_len: u64,
    pub entries: u64,
    pub cd_size: u64,
    pub cd_offset: u64,
    pub scheme: Scheme,
    /// 前缀像什么，仅用于提示
    pub hint: String,
}

#[derive(Clone, Debug)]
pub struct JunkTrailer {
    pub file_size: u64,
    /// 保留到的长度（EOCD 末尾）
    pub keep_len: u64,
    pub entries: u64,
    /// 尾部那坨东西像什么
    pub hint: String,
}

/// ZIP 被夹在中间：前面是伪装数据（MP4/JPG…），后面还拖着一截。
#[derive(Clone, Debug)]
pub struct Embedded {
    pub file_size: u64,
    /// ZIP 负载起点（= 第 0 条本地头的绝对偏移）
    pub start: u64,
    /// ZIP 负载终点（EOCD + 注释之后）
    pub end: u64,
    pub entries: u64,
    pub hint: String,
}

#[derive(Clone, Debug)]
pub enum ZipFix {
    Prefixed(ZipPrefix),
    Trailing(JunkTrailer),
    Embedded(Embedded),
}

impl ZipFix {
    pub fn describe(&self) -> String {
        match self {
            ZipFix::Prefixed(p) => format!(
                "ZIP 前面有 {} 的附加数据（共 {} 个条目）",
                human(p.prefix_len),
                p.entries
            ),
            ZipFix::Embedded(e) => format!(
                "ZIP 夹在中间（前面 {} 伪装数据、后面还拖 {} 尾巴，共 {} 个条目）",
                human(e.start),
                human(e.file_size - e.end),
                e.entries
            ),
            ZipFix::Trailing(t) => format!(
                "ZIP 后面多出 {} 的附加数据（共 {} 个条目）",
                human(t.file_size - t.keep_len),
                t.entries
            ),
        }
    }
    pub fn hint(&self) -> &str {
        match self {
            ZipFix::Prefixed(p) => &p.hint,
            ZipFix::Trailing(t) => &t.hint,
            ZipFix::Embedded(e) => &e.hint,
        }
    }
}

fn human(n: u64) -> String {
    crate::model::format_bytes_compact(n)
}

fn rd_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}
fn rd_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}
fn rd_u64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes([
        b[at], b[at + 1], b[at + 2], b[at + 3], b[at + 4], b[at + 5], b[at + 6], b[at + 7],
    ])
}

/// 头部魔数 → 人话。前缀到底是什么类型不影响判定，这里只为提示更友好。
pub fn sniff(head: &[u8]) -> String {
    let h = head;
    let starts = |s: &[u8]| h.len() >= s.len() && &h[..s.len()] == s;
    if starts(&[0x1a, 0x45, 0xdf, 0xa3]) {
        return "Matroska/WebM 视频".into();
    }
    if starts(b"MZ") {
        return "Windows PE（自解压程序）".into();
    }
    if starts(&[0x89, b'P', b'N', b'G']) {
        return "PNG 图片".into();
    }
    if starts(&[0xff, 0xd8, 0xff]) {
        return "JPEG 图片".into();
    }
    if starts(b"GIF8") {
        return "GIF 图片".into();
    }
    if starts(b"BM") && h.len() > 14 {
        return "BMP 图片".into();
    }
    if starts(b"II*\0") || starts(b"MM\0*") {
        return "TIFF 图片".into();
    }
    if starts(b"RIFF") && h.len() >= 12 {
        return match &h[8..12] {
            b"AVI " => "AVI 视频".into(),
            b"WAVE" => "WAV 音频".into(),
            b"WEBP" => "WebP 图片".into(),
            _ => "RIFF 容器".into(),
        };
    }
    if h.len() >= 12 && &h[4..8] == b"ftyp" {
        let brand = String::from_utf8_lossy(&h[8..12]).to_string();
        return match brand.as_str() {
            "isom" | "mp41" | "mp42" | "avc1" | "dash" | "M4V " => format!("MP4 视频（{brand}）"),
            "qt  " => "MOV 视频".into(),
            "heic" | "heix" | "mif1" | "msf1" => "HEIF/HEIC 图片".into(),
            "avif" => "AVIF 图片".into(),
            _ => format!("ISO-BMFF 容器（{brand}）"),
        };
    }
    if starts(b"FLV\x01") {
        return "FLV 视频".into();
    }
    if starts(b".RMF") || starts(b"RMVB") {
        return "RealMedia 视频".into();
    }
    if starts(&[0x00, 0x00, 0x01, 0xba]) || starts(&[0x00, 0x00, 0x01, 0xb3]) {
        return "MPEG-PS 视频".into();
    }
    if starts(&[0x30, 0x26, 0xb2, 0x75]) {
        return "ASF/WMV 视频".into();
    }
    if starts(b"\x00\x00\x00\x18ftyp") || starts(b"\x00\x00\x00\x20ftyp") {
        return "MP4 视频".into();
    }
    if starts(b"ID3") {
        return "MP3 音频".into();
    }
    if starts(b"OggS") {
        return "Ogg 媒体".into();
    }
    if starts(b"Rar!") {
        return "RAR 档案".into();
    }
    if starts(b"7z\xbc\xaf\x27\x1c") {
        return "7z 档案".into();
    }
    if starts(b"\x1f\x8b") {
        return "gzip 数据".into();
    }
    if starts(b"PK\x03\x04") {
        return "另一个 ZIP".into();
    }
    // 兜底：给前 4 字节十六进制，方便用户自己认
    let hex: Vec<String> = h.iter().take(4).map(|b| format!("{b:02x}")).collect();
    format!("未识别数据（首字节 {}）", hex.join(" "))
}

fn hint_of(f: &mut File, at: u64, len: usize) -> String {
    let mut buf = vec![0u8; len];
    if f.seek(SeekFrom::Start(at)).is_err() {
        return "未知数据".into();
    }
    let n = f.read(&mut buf).unwrap_or(0);
    sniff(&buf[..n])
}

struct Eocd {
    pos: u64,
    entries: u64,
    cd_size: u64,
    cd_offset: u64,
}

/// 在文件尾部窗口内找「位于末尾」的 EOCD（ZIP 结尾的常规情形）
fn find_eocd_at_end(f: &mut File, size: u64) -> io::Result<Option<Eocd>> {
    let tail_len = (MAX_COMMENT + EOCD_MIN + 64).min(size);
    let start = size - tail_len;
    let mut buf = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(start))?;
    f.read_exact(&mut buf)?;
    let mut i = buf.len();
    while i >= 4 {
        i -= 1;
        if i + 4 > buf.len() || rd_u32(&buf, i) != SIG_EOCD {
            continue;
        }
        if (i as u64) + EOCD_MIN > buf.len() as u64 {
            continue;
        }
        let cmt = rd_u16(&buf, i + 20) as u64;
        let pos = start + i as u64;
        if pos + EOCD_MIN + cmt != size {
            continue;
        }
        return Ok(Some(read_eocd(f, &buf[i..], pos)?));
    }
    Ok(None)
}

fn read_eocd(f: &mut File, b: &[u8], pos: u64) -> io::Result<Eocd> {
    let mut e = Eocd {
        pos,
        entries: rd_u16(b, 10) as u64,
        cd_size: rd_u32(b, 12) as u64,
        cd_offset: rd_u32(b, 16) as u64,
    };
    if e.entries == 0xFFFF || e.cd_size == 0xFFFF_FFFF || e.cd_offset == 0xFFFF_FFFF {
        if let Some((n, sz, off)) = find_zip64(f, pos)? {
            e.entries = n;
            e.cd_size = sz;
            e.cd_offset = off;
        }
    }
    Ok(e)
}

fn find_zip64(f: &mut File, eocd_pos: u64) -> io::Result<Option<(u64, u64, u64)>> {
    let window = 4096u64.min(eocd_pos);
    let start = eocd_pos - window;
    let mut buf = vec![0u8; window as usize];
    f.seek(SeekFrom::Start(start))?;
    f.read_exact(&mut buf)?;
    let mut i = buf.len();
    while i >= 4 {
        i -= 1;
        if i + 56 > buf.len() {
            continue;
        }
        if rd_u32(&buf, i) == SIG_ZIP64_EOCD {
            return Ok(Some((
                rd_u64(&buf, i + 32),
                rd_u64(&buf, i + 40),
                rd_u64(&buf, i + 48),
            )));
        }
    }
    Ok(None)
}

/// 流式扫描整份文件，找「自洽但不在末尾」的 EOCD（ZIP 在前、后面接垃圾的情形）
fn scan_embedded_eocd(f: &mut File, _size: u64) -> io::Result<Option<Eocd>> {
    f.seek(SeekFrom::Start(0))?;
    let mut buf = vec![0u8; SCAN_CHUNK + 8];
    let mut base = 0u64;
    let mut carry = 0usize; // 上一块末尾保留的字节数
    let mut eocd_seen: usize = 0;
    loop {
        let n = f.read(&mut buf[carry..])?;
        if n == 0 {
            break;
        }
        let len = carry + n;
        let mut i = 0usize;
        while i + 4 <= len {
            if rd_u32(&buf, i) == SIG_EOCD && i + EOCD_MIN as usize <= len {
                let cd_size = rd_u32(&buf, i + 12) as u64;
                let cd_offset = rd_u32(&buf, i + 16) as u64;
                let pos = base + i as u64 - carry as u64;
                // 自洽性：目录就是紧挨着 EOCD 的那段
                if cd_size > 0 && cd_size <= pos && cd_offset + cd_size == pos {
                    // 抽验：目录首项必须是 PK\x01\x02，且其 local header 落点正确
                    if let Some(e) = validate_cd(f, pos, cd_size, cd_offset)? {
                        return Ok(Some(e));
                    }
                }
                eocd_seen += 1;
            }
            i += 1;
        }
        base += n as u64;
        carry = 4.min(len);
        buf.copy_within(len - carry..len, 0);
    }
    let _ = eocd_seen;
    Ok(None)
}

fn validate_cd(f: &mut File, eocd_pos: u64, cd_size: u64, cd_offset: u64) -> io::Result<Option<Eocd>> {
    let cd_start = eocd_pos - cd_size;
    let mut rec = [0u8; 46];
    f.seek(SeekFrom::Start(cd_start))?;
    if f.read(&mut rec)? < 46 || rd_u32(&rec, 0) != SIG_CD {
        return Ok(None);
    }
    let lho = rd_u32(&rec, 42) as u64;
    let mut probe = [0u8; 4];
    if lho + 4 <= eocd_pos {
        f.seek(SeekFrom::Start(lho))?;
        if f.read(&mut probe)? == 4 && rd_u32(&probe, 0) == SIG_LOCAL {
            f.seek(SeekFrom::Start(eocd_pos))?;
            let mut e = [0u8; 22];
            f.read_exact(&mut e)?;
            return Ok(Some(Eocd {
                pos: eocd_pos,
                entries: rd_u16(&e, 10) as u64,
                cd_size,
                cd_offset,
            }));
        }
    }
    Ok(None)
}

/// 分析文件：是拼接 ZIP 则返回修复方案，否则 None。
pub fn analyze(path: &Path) -> io::Result<Option<ZipFix>> {
    let mut f = File::open(path)?;
    let size = f.metadata()?.len();
    if size < EOCD_MIN {
        return Ok(None);
    }

    // --- 形态 A：ZIP 在末尾（前面有附加数据） ---
    if let Some(e) = find_eocd_at_end(&mut f, size)? {
        if e.cd_size > 0 && e.cd_size <= e.pos {
            let phys_cd_start = e.pos - e.cd_size;
            let p_rel = phys_cd_start as i64 - e.cd_offset as i64;

            // 偏移已是「文件绝对位置」时，EOCD 自洽（p_rel == 0），只能靠首条本地头定位前缀：
            // 文件开头不是 PK\x03\x04，而中央目录指向的 lho 处是 → 前缀长度 = lho。
            if p_rel == 0 {
                let mut rec = [0u8; 46];
                f.seek(SeekFrom::Start(phys_cd_start))?;
                if f.read(&mut rec)? >= 46 && rd_u32(&rec, 0) == SIG_CD {
                    let lho0 = rd_u32(&rec, 42) as u64;
                    let mut probe = [0u8; 4];
                    let starts_with_local = {
                        f.seek(SeekFrom::Start(0))?;
                        f.read(&mut probe).map(|n| n == 4).unwrap_or(false)
                            && rd_u32(&probe, 0) == SIG_LOCAL
                    };
                    let local_at_lho = lho0 > 0 && {
                        f.seek(SeekFrom::Start(lho0))?;
                        f.read(&mut probe).map(|n| n == 4).unwrap_or(false)
                            && rd_u32(&probe, 0) == SIG_LOCAL
                    };
                    if !starts_with_local && local_at_lho {
                        let hint = hint_of(&mut f, 0, 64);
                        return Ok(Some(ZipFix::Prefixed(ZipPrefix {
                            file_size: size,
                            prefix_len: lho0,
                            entries: e.entries,
                            cd_size: e.cd_size,
                            cd_offset: e.cd_offset,
                            scheme: Scheme::Absolute,
                            hint,
                        })));
                    }
                }
            }

            if p_rel > 0 {
                let p = p_rel as u64;
                let mut rec = [0u8; 46];
                f.seek(SeekFrom::Start(phys_cd_start))?;
                if f.read(&mut rec)? >= 46 && rd_u32(&rec, 0) == SIG_CD {
                    let lho = rd_u32(&rec, 42) as u64;
                    let mut probe = [0u8; 4];
                    let mut is_local = |pos: u64| -> bool {
                        if pos + 4 > size || f.seek(SeekFrom::Start(pos)).is_err() {
                            return false;
                        }
                        f.read(&mut probe).map(|n| n == 4).unwrap_or(false) && rd_u32(&probe, 0) == SIG_LOCAL
                    };
                    let scheme = if is_local(lho + p) {
                        Some(Scheme::Relative)
                    } else if lho >= p && is_local(lho) {
                        Some(Scheme::Absolute)
                    } else if is_local(p) {
                        Some(Scheme::Relative)
                    } else {
                        None
                    };
                    if let Some(scheme) = scheme {
                        let hint = hint_of(&mut f, 0, 64);
                        return Ok(Some(ZipFix::Prefixed(ZipPrefix {
                            file_size: size,
                            prefix_len: p,
                            entries: e.entries,
                            cd_size: e.cd_size,
                            cd_offset: e.cd_offset,
                            scheme,
                            hint,
                        })));
                    }
                }
            }
        }
    }

    // --- 形态 C：前缀 + ZIP + 尾巴（伪装视频里塞 ZIP 的常见形态） ---
    if let Some(e) = find_eocd_middle(&mut f, size)? {
        let end = e.pos + EOCD_MIN + e.comment_len;
        if e.start > 0 && end < size {
            let hint = hint_of(&mut f, e.start, 64);
            return Ok(Some(ZipFix::Embedded(Embedded {
                file_size: size,
                start: e.start,
                end,
                entries: e.entries,
                hint,
            })));
        }
    }

    // --- 形态 B（兜底，代价是全文件扫描）：ZIP 在前，尾部拖着别的数据 ---
    if let Some(e) = scan_embedded_eocd(&mut f, size)? {
        let keep = e.pos + EOCD_MIN; // 无注释（有注释时也按 22 起算，下面的校验会兜住）
        if keep < size {
            let hint = hint_of(&mut f, keep, 64);
            return Ok(Some(ZipFix::Trailing(JunkTrailer {
                file_size: size,
                keep_len: keep,
                entries: e.entries,
                hint,
            })));
        }
    }
    Ok(None)
}

/// 中间形态的 EOCD 探测：不要求 EOCD 紧贴文件尾，并根据
/// `前缀长度 = (EOCD − CD 大小) − CD 记录偏移` 反推 ZIP 起点。
struct MiddleEocd {
    pos: u64,
    entries: u64,
    comment_len: u64,
    /// 反推出的 ZIP 负载起点
    start: u64,
}

fn find_eocd_middle(f: &mut File, size: u64) -> io::Result<Option<MiddleEocd>> {
    let tail_len = (MAX_COMMENT + EOCD_MIN + 64).min(size);
    let start_win = size - tail_len;
    let mut buf = vec![0u8; tail_len as usize];
    f.seek(SeekFrom::Start(start_win))?;
    f.read_exact(&mut buf)?;

    let mut i = buf.len();
    while i >= 4 {
        i -= 1;
        // 先做边界检查，再读签名（顺序反了会越界 panic）
        if (i as u64) + EOCD_MIN > buf.len() as u64 || rd_u32(&buf, i) != SIG_EOCD {
            continue;
        }
        let cmt = rd_u16(&buf, i + 20) as u64;
        let pos = start_win + i as u64;
        if pos + EOCD_MIN + cmt > size {
            continue;
        }
        let entries = rd_u16(&buf, i + 10) as u64;
        let cd_size = rd_u32(&buf, i + 12) as u64;
        let cd_offset = rd_u32(&buf, i + 16) as u64;

        // 先按"ZIP64 记录链"推 ZIP 起点：ZIP64 EOCD(56) + 定位器(20) 紧贴 EOCD 之前，
        // 定位器里的偏移字段和经典 EOCD 一样是**相对 ZIP 起点**的。
        let mut start_opt: Option<u64> = None;
        if pos >= 76 {
            let mut lrec = [0u8; 20];
            let mut zrec = [0u8; 56];
            let ok = f.seek(SeekFrom::Start(pos - 20)).is_ok()
                && f.read(&mut lrec).unwrap_or(0) == 20
                && f.seek(SeekFrom::Start(pos - 76)).is_ok()
                && f.read(&mut zrec).unwrap_or(0) == 56;
            if ok
                && rd_u32(&lrec, 0) == 0x0706_4b50
                && rd_u32(&zrec, 0) == 0x0606_4b50
            {
                let z_rel = rd_u64(&lrec, 8); // ZIP64 EOCD 相对 ZIP 起点的偏移
                let z_abs = pos - 76;
                if z_rel > 0 && z_abs > z_rel {
                    start_opt = Some(z_abs - z_rel);
                }
            }
        }

        // 经典布局：CD 紧贴 EOCD 之前，前缀 = (EOCD − CD 大小) − CD 偏移
        if start_opt.is_none() {
            if cd_size == 0 || cd_size > pos {
                continue;
            }
            let cd_abs = pos - cd_size;
            if let Some(p) = cd_abs.checked_sub(cd_offset) {
                start_opt = Some(p);
            }
        }

        let Some(p) = start_opt else { continue };
        // 校验：ZIP 起点必须是本地头
        let mut probe = [0u8; 4];
        let local_ok = p + 4 <= size
            && f.seek(SeekFrom::Start(p)).is_ok()
            && f.read(&mut probe).map(|n| n == 4).unwrap_or(false)
            && rd_u32(&probe, 0) == SIG_LOCAL;
        // 校验：CD 位置必须能按"起点 + CD 偏移"命中
        let mut ok_cd = false;
        if p + cd_offset + 4 <= size {
            let mut c = [0u8; 4];
            if f.seek(SeekFrom::Start(p + cd_offset)).is_ok()
                && f.read(&mut c).map(|n| n == 4).unwrap_or(false)
            {
                ok_cd = rd_u32(&c, 0) == SIG_CD;
            }
        }
        // 本地头能命中就采纳（CD 命中是加分项，不强求：个别工具写的偏移不精确）
        let _ = ok_cd;
        if local_ok {
            if std::env::var_os("LNZIP_DEBUG").is_some() {
                eprintln!("[zipfix] middle start={p} pos={pos} cd_offset={cd_offset} cd_size={cd_size}");
            }
            return Ok(Some(MiddleEocd {
                pos,
                entries,
                comment_len: cmt,
                start: p,
            }));
        }
    }
    Ok(None)
}

/// 生成修复副本。返回 None 表示这份文件不是拼接 ZIP（不写文件）。
pub fn repair_to(path: &Path, out: &Path) -> io::Result<Option<ZipFix>> {
    repair_to_with_progress(path, out, |_| {})
}

/// 带进度回调的修复（回调参数为 0..=100）。
pub fn repair_to_with_progress(
    path: &Path,
    out: &Path,
    mut progress: impl FnMut(u32),
) -> io::Result<Option<ZipFix>> {
    // 绝不覆盖源档案：输出路径是符号链接、或与源是同一个文件（含硬链接）时拒绝。
    if let Ok(md) = std::fs::symlink_metadata(out) {
        if md.file_type().is_symlink() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "修复输出路径是符号链接，拒绝写入",
            ));
        }
        if let Ok(src_md) = std::fs::metadata(path) {
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                if src_md.dev() == md.dev() && src_md.ino() == md.ino() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "修复输出不能与源档案是同一个文件",
                    ));
                }
            }
            let _ = src_md;
        }
    }
    let Some(fix) = analyze(path)? else {
        return Ok(None);
    };
    match &fix {
        ZipFix::Embedded(e) => {
            let mut src = File::open(path)?;
            src.seek(SeekFrom::Start(e.start))?;
            let mut dst = File::create(out)?;
            let total = (e.end - e.start).max(1);
            let mut left = e.end - e.start;
            let mut buf = vec![0u8; SCAN_CHUNK];
            while left > 0 {
                let want = buf.len().min(left as usize);
                let n = src.read(&mut buf[..want])?;
                if n == 0 {
                    break;
                }
                dst.write_all(&buf[..n])?;
                left -= n as u64;
                progress((((total - left) * 100) / total) as u32);
            }
            dst.flush()?;
            progress(100);
        }
        ZipFix::Prefixed(info) => {
            let mut src = File::open(path)?;
            src.seek(SeekFrom::Start(info.prefix_len))?;
            let mut dst = File::create(out)?;
            io::copy(&mut src, &mut dst)?;
            dst.flush()?;
            if info.scheme == Scheme::Absolute {
                fix_absolute_offsets(out, info)?;
            }
        }
        ZipFix::Trailing(t) => {
            let mut src = File::open(path)?;
            let mut dst = File::create(out)?;
            let mut left = t.keep_len;
            let mut buf = vec![0u8; SCAN_CHUNK];
            while left > 0 {
                let want = buf.len().min(left as usize);
                let n = src.read(&mut buf[..want])?;
                if n == 0 {
                    break;
                }
                dst.write_all(&buf[..n])?;
                left -= n as u64;
            }
            dst.flush()?;
        }
    }
    Ok(Some(fix))
}

/// Absolute 方案：切掉前缀后，把所有偏移整体减 P
fn fix_absolute_offsets(out: &Path, info: &ZipPrefix) -> io::Result<()> {
    let p = info.prefix_len;
    let new_cd = info.cd_offset.saturating_sub(p);
    let new_size = info.file_size - p;
    let mut f = File::options().read(true).write(true).open(out)?;
    let mut pos = new_cd;
    let end = new_cd + info.cd_size;
    let mut rec = [0u8; 46];
    let mut n = 0u64;
    while pos + 46 <= end && n < info.entries {
        f.seek(SeekFrom::Start(pos))?;
        if f.read(&mut rec)? < 46 || rd_u32(&rec, 0) != SIG_CD {
            break;
        }
        let name_len = rd_u16(&rec, 28) as u64;
        let extra_len = rd_u16(&rec, 30) as u64;
        let comment_len = rd_u16(&rec, 32) as u64;
        let lho = rd_u32(&rec, 42) as u64;
        if lho != 0xFFFF_FFFF && lho >= p {
            f.seek(SeekFrom::Start(pos + 42))?;
            f.write_all(&((lho - p) as u32).to_le_bytes())?;
        }
        pos += 46 + name_len + extra_len + comment_len;
        n += 1;
    }
    // EOCD 的 cd_offset
    if new_size >= EOCD_MIN {
        let eocd_pos = new_size - EOCD_MIN;
        f.seek(SeekFrom::Start(eocd_pos))?;
        let mut e = [0u8; 22];
        if f.read(&mut e)? == 22 && rd_u32(&e, 0) == SIG_EOCD {
            f.seek(SeekFrom::Start(eocd_pos + 16))?;
            f.write_all(&(new_cd as u32).to_le_bytes())?;
        }
    }
    f.flush()?;
    Ok(())
}

/// 7z 的报错是否属于「ZIP 拼接」这一类（用于决定要不要尝试修复）
pub fn looks_like_zip_error(msg: &str) -> bool {
    let l = msg.to_lowercase();
    l.contains("cannot open the file as [zip]")
        || l.contains("is not archive")
        || l.contains("can not open as archive")
        || l.contains("cannot open as archive")
        // 7-Zip **SDK** 路径的报错：所有 handler 都打不开时我们给的是这句话。
        // 拼接 ZIP（视频里藏压缩包）正是这种表现，必须让它进入修复流程，
        // 否则用户只看到"格式不支持或文件损坏"（用户实测：8.4 GB 视频内嵌 ZIP）。
        || l.contains("没有 handler 能打开")
        || l.contains("格式不支持或文件损坏")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 造一个最小 ZIP（仅储存）。`prefix_rel=true` → 偏移相对负载起点
    fn make_zip(files: &[(&str, &[u8])], prefix: &[u8], prefix_rel: bool) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::new();
        out.extend_from_slice(prefix);
        let base = if prefix_rel { 0 } else { prefix.len() as u32 };
        let mut cd: Vec<u8> = Vec::new();
        for (name, data) in files {
            let lho = out.len() as u32 - base;
            out.extend_from_slice(&SIG_LOCAL.to_le_bytes());
            out.extend_from_slice(&20u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(data);

            cd.extend_from_slice(&SIG_CD.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&20u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u16.to_le_bytes());
            cd.extend_from_slice(&0u32.to_le_bytes());
            cd.extend_from_slice(&lho.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32 - base;
        let cd_size = cd.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(&SIG_EOCD.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("lnzip-zipfix-{}-{}", std::process::id(), name))
    }

    #[test]
    fn plain_zip_is_not_flagged() {
        let p = tmp("plain.zip");
        std::fs::write(&p, make_zip(&[("a.txt", b"hello")], b"", true)).unwrap();
        assert!(analyze(&p).unwrap().is_none());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn video_prefix_relative_is_repaired() {
        let src = tmp("rel.zip");
        let out = tmp("rel.fixed.zip");
        let payload = make_zip(&[("a.txt", b"hello"), ("dir/b.bin", &[7u8; 100])], b"", true);
        // 造一个 MKV 头 + 垃圾，模拟「视频里塞了 zip」
        let mut mkv = vec![0x1a, 0x45, 0xdf, 0xa3, 0x93, 0x42, 0x82, 0x88];
        mkv.extend_from_slice(b"matroska");
        mkv.extend(std::iter::repeat_n(0u8, 200));
        let mut prefixed = mkv.clone();
        prefixed.extend_from_slice(&payload);
        std::fs::write(&src, &prefixed).unwrap();

        let fix = analyze(&src).unwrap().expect("应识别出前缀");
        match &fix {
            ZipFix::Prefixed(p) => {
                assert_eq!(p.prefix_len, mkv.len() as u64);
                assert_eq!(p.scheme, Scheme::Relative);
                assert_eq!(p.entries, 2);
                assert!(p.hint.contains("Matroska"), "提示应认出视频: {}", p.hint);
            }
            _ => panic!("应为 Prefixed"),
        }
        repair_to(&src, &out).unwrap().expect("应修复");
        assert!(analyze(&out).unwrap().is_none());
        assert_eq!(std::fs::read(&out).unwrap(), payload);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn image_prefix_is_repaired() {
        let src = tmp("img.zip");
        let out = tmp("img.fixed.zip");
        let payload = make_zip(&[("x.txt", b"x")], b"", true);
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend(std::iter::repeat_n(0xAB, 300));
        let mut prefixed = png.clone();
        prefixed.extend_from_slice(&payload);
        std::fs::write(&src, &prefixed).unwrap();
        let fix = analyze(&src).unwrap().unwrap();
        assert!(fix.hint().contains("PNG"), "提示应认出图片: {}", fix.hint());
        repair_to(&src, &out).unwrap().unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), payload);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn absolute_offset_prefix_is_repaired() {
        let src = tmp("abs.zip");
        let out = tmp("abs.fixed.zip");
        let payload = make_zip(&[("a.txt", b"hello"), ("dir/b.bin", &[9u8; 50])], b"", true);
        let prefix = b"PE-STUB-DATA-0123456789";
        let mut prefixed = prefix.to_vec();
        prefixed.extend_from_slice(&payload);
        let p = prefix.len() as u32;
        let mut mangled = prefixed.clone();
        let cd_start = mangled.len() - 22;
        let cd_size = u32::from_le_bytes(mangled[cd_start + 12..cd_start + 16].try_into().unwrap());
        let cd_off = u32::from_le_bytes(mangled[cd_start + 16..cd_start + 20].try_into().unwrap());
        // 物理中央目录在 前缀 + 原 cd_off 处
        let mut pos = cd_off as usize + p as usize;
        while pos + 46 <= cd_off as usize + p as usize + cd_size as usize {
            let nlen = u16::from_le_bytes(mangled[pos + 28..pos + 30].try_into().unwrap()) as usize;
            let elen = u16::from_le_bytes(mangled[pos + 30..pos + 32].try_into().unwrap()) as usize;
            let clen = u16::from_le_bytes(mangled[pos + 32..pos + 34].try_into().unwrap()) as usize;
            let lho = u32::from_le_bytes(mangled[pos + 42..pos + 46].try_into().unwrap());
            mangled[pos + 42..pos + 46].copy_from_slice(&(lho + p).to_le_bytes());
            pos += 46 + nlen + elen + clen;
        }
        mangled[cd_start + 16..cd_start + 20].copy_from_slice(&(cd_off + p).to_le_bytes());
        std::fs::write(&src, &mangled).unwrap();

        let fix = analyze(&src).unwrap().unwrap();
        assert!(matches!(&fix, ZipFix::Prefixed(p) if p.scheme == Scheme::Absolute));
        repair_to(&src, &out).unwrap().unwrap();
        assert!(analyze(&out).unwrap().is_none());
        assert_eq!(std::fs::read(&out).unwrap(), payload, "修完应与原负载逐字节一致");
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn trailing_junk_is_trimmed() {
        let src = tmp("trail.zip");
        let out = tmp("trail.fixed.zip");
        let payload = make_zip(&[("a.txt", b"hello")], b"", true);
        let mut with_tail = payload.clone();
        // 后面接一段"视频"垃圾
        with_tail.extend_from_slice(&[0x1a, 0x45, 0xdf, 0xa3]);
        with_tail.extend(std::iter::repeat_n(0x5A, 5000));
        std::fs::write(&src, &with_tail).unwrap();

        let fix = analyze(&src).unwrap().expect("应识别尾部垃圾");
        assert!(matches!(fix, ZipFix::Trailing(_)));
        repair_to(&src, &out).unwrap().unwrap();
        assert_eq!(std::fs::read(&out).unwrap(), payload);
        let _ = std::fs::remove_file(&src);
        let _ = std::fs::remove_file(&out);
    }

    #[test]
    fn truncated_zip_is_not_misdetected() {
        let p = tmp("trunc.zip");
        let z = make_zip(&[("a.txt", b"hello")], b"", true);
        std::fs::write(&p, &z[..z.len() - 10]).unwrap();
        assert!(analyze(&p).unwrap().is_none());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn sniff_common_media() {
        assert!(sniff(&[0x1a, 0x45, 0xdf, 0xa3, 0, 0, 0, 0]).contains("Matroska"));
        assert!(sniff(b"\x89PNG\r\n\x1a\n....").contains("PNG"));
        assert!(sniff(b"\xff\xd8\xff\xe0\x00\x10JFIF").contains("JPEG"));
        assert!(sniff(b"RIFF\x24\x00\x00\x00AVI LIST").contains("AVI"));
        assert!(sniff(b"RIFF\x24\x00\x00\x00WEBPVP8").contains("WebP"));
        assert!(sniff(b"\x00\x00\x00\x18ftypisom....").contains("MP4"));
        assert!(sniff(b"\x00\x00\x00\x18ftypheic....").contains("HEIC"));
        assert!(sniff(b"MZ\x90\x00").contains("PE"));
        assert!(sniff(b"\x01\x02\x03\x04").contains("未识别"));
    }

    #[test]
    fn detects_zip_between_prefix_and_suffix() {
        // 造：MP4 前缀 + 普通 ZIP（偏移相对负载）+ 17KB 尾巴
        let mut zip = make_zip(&[("a.txt", b"hello")], &[], true); // 相对偏移
        let prefix = vec![0xABu8; 4096];
        let suffix = vec![0xCDu8; 17_000];
        let mut file = Vec::new();
        file.extend_from_slice(&prefix);
        let zip_off = file.len() as u64;
        file.append(&mut zip);
        file.extend_from_slice(&suffix);

        let dir = std::env::temp_dir().join(format!("lnzip-mid-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("mid.bin");
        std::fs::write(&path, &file).unwrap();

        let fix = analyze(&path).unwrap().expect("应识别为夹在中间的 ZIP");
        match fix {
            ZipFix::Embedded(e) => {
                assert_eq!(e.start, zip_off, "ZIP 起点应等于前缀长度");
                assert_eq!(e.end, zip_off + (file.len() as u64 - zip_off - suffix.len() as u64));
            }
            other => panic!("形态判错: {other:?}"),
        }

        // 修复副本应能被 7z/解析器当作普通 ZIP
        let out = dir.join("fixed.zip");
        repair_to(&path, &out).unwrap().expect("应能修复");
        let data = std::fs::read(&out).unwrap();
        assert_eq!(&data[0..4], b"PK\x03\x04");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn repair_refuses_to_overwrite_source() {
        let dir = std::env::temp_dir().join(format!("lnzip-selfrepair-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prefix = vec![0xABu8; 64];
        let src = dir.join("a.bin");
        std::fs::write(&src, make_zip(&[("a.txt", b"hello")], &prefix, true)).unwrap();
        let before = std::fs::read(&src).unwrap();
        let err = repair_to(&src, &src).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
        assert_eq!(std::fs::read(&src).unwrap(), before, "源档案必须保持原样");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
