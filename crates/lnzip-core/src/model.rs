//! 归档数据模型与显示格式化。
//!
//! 所有字段均来自 `7z l -slt` 的「Key = Value」行；缺失字段保持空串/0，
//! 不猜测、不补默认值。

use std::fmt;

/// 归档级元信息（`7z l -slt` 输出中 `----------` 之前的块）。
#[derive(Clone, Debug, Default)]
pub struct ArchiveInfo {
    pub path: String,
    pub kind: String,
    pub physical_size: u64,
    pub headers_size: u64,
    pub method: String,
    pub solid: bool,
    pub blocks: u64,
    pub encrypted: bool,
}

/// 单个归档条目（`7z l -slt` 输出中 `----------` 之后的块）。
#[derive(Clone, Debug, Default)]
pub struct Entry {
    pub name: String,
    pub size: u64,
    pub packed: u64,
    pub modified: String,
    pub attributes: String,
    pub crc: String,
    pub encrypted: bool,
    pub method: String,
    pub block: String,
    pub is_dir: bool,
}

impl Entry {
    /// 顶层名（用于解压选中项时传给 7z 的路径实参）。
    pub fn as_path(&self) -> &str {
        &self.name
    }
}

#[derive(Clone, Debug, Default)]
pub struct Listing {
    pub info: ArchiveInfo,
    pub entries: Vec<Entry>,
    pub warnings: String,
}

// ---------------------------------------------------------------------------
// 显示格式化（WinRAR 中文版口径）
// ---------------------------------------------------------------------------

/// 字节数 → 千分位十进制串，例：`200261` → `"200,261"`。
/// WinRAR 的「大小 / 压缩后」两列用的就是这个格式（不带单位）。
pub fn format_bytes_grouped(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// 状态栏用的紧凑格式：按 1024 进位，保留 1 位小数并带单位。
pub fn format_bytes_compact(n: u64) -> String {
    const UNITS: [&str; 6] = ["字节", "KB", "MB", "GB", "TB", "PB"];
    let mut v = n as f64;
    let mut i = 0usize;
    while v >= 1024.0 && i + 1 < UNITS.len() {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{n} {}", UNITS[0])
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// 修改时间：`2026-12-08 15:42:54.9795778` → `2026-12-08 15:42`（WinRAR 默认分钟精度）。
pub fn format_modified(raw: &str) -> String {
    let t = raw.trim();
    if t.is_empty() {
        return String::new();
    }
    // 取 "YYYY-MM-DD HH:MM"
    if t.len() >= 16 {
        t[..16].to_string()
    } else {
        t.to_string()
    }
}

/// DOS 风格属性串（WinRAR「属性」列口径）：`D` `R` `H` `S` `A`，空位补 `.`。
pub fn attrs_dos(is_dir: bool, readonly: bool, hidden: bool, system: bool, archive_bit: bool) -> String {
    let mut s = String::with_capacity(5);
    s.push(if is_dir { 'D' } else { '.' });
    s.push(if readonly { 'R' } else { '.' });
    s.push(if hidden { 'H' } else { '.' });
    s.push(if system { 'S' } else { '.' });
    s.push(if archive_bit { 'A' } else { '.' });
    s
}

/// 从 `7z -slt` 的 `Attributes` 字段（形如 `D drwxrwxr-x`）解出 Unix 权限串。
pub fn unix_mode_of(attributes: &str) -> String {
    let mut it = attributes.split_whitespace();
    let first = it.next().unwrap_or("");
    if first.len() > 1 {
        // 只有 D 标记、没有权限串时退化为目录标记
        return first.to_string();
    }
    it.find(|s| s.len() == 10).unwrap_or("").to_string()
}

/// 「类型」列文案。无桌面 shell 的类型库，按扩展名给出与 WinRAR 同构的措辞。
pub fn kind_label(name: &str, is_dir: bool, _in_archive: bool) -> String {
    if is_dir {
        return "文件夹".to_string();
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let archive_ext = matches!(
        ext.as_str(),
        "7z" | "zip" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz" | "xz" | "txz" | "zst" | "cab" | "iso" | "lzh" | "arj"
    );
    if ext.is_empty() {
        return "文件".into();
    }
    if archive_ext {
        format!("{} 压缩文件", ext.to_ascii_uppercase())
    } else {
        format!("{} 文件", ext.to_ascii_uppercase())
    }
}

/// 归档格式的扩展名（用于「压缩文件名」自动补全）。
pub fn default_ext(format: &str) -> &'static str {
    match format {
        "zip" => ".zip",
        "tar" => ".tar",
        "gz" => ".tar.gz",
        "bz2" => ".tar.bz2",
        "xz" => ".tar.xz",
        _ => ".7z",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Packed,
    Kind,
    Modified,
    Crc,
    Attr,
}

impl SortKey {
    pub fn index(self) -> usize {
        match self {
            SortKey::Name => 0,
            SortKey::Size => 1,
            SortKey::Packed => 2,
            SortKey::Kind => 3,
            SortKey::Modified => 4,
            SortKey::Crc => 5,
            SortKey::Attr => 6,
        }
    }
    pub fn from_index(i: usize) -> SortKey {
        match i {
            1 => SortKey::Size,
            2 => SortKey::Packed,
            3 => SortKey::Kind,
            4 => SortKey::Modified,
            5 => SortKey::Crc,
            6 => SortKey::Attr,
            _ => SortKey::Name,
        }
    }
}

impl fmt::Display for SortKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            SortKey::Name => "名称",
            SortKey::Size => "大小",
            SortKey::Packed => "压缩后",
            SortKey::Kind => "类型",
            SortKey::Modified => "修改时间",
            SortKey::Crc => "CRC32",
            SortKey::Attr => "属性",
        };
        f.write_str(s)
    }
}

/// 列标题（详细信息视图，WinRAR 中文版 7 列，顺序冻结）。
pub const COLUMNS: [&str; 7] = ["名称", "大小", "压缩后", "类型", "修改时间", "CRC32", "属性"];

/// 列默认宽度（px @96DPI）。
pub const COLUMN_WIDTHS: [f32; 7] = [230.0, 78.0, 78.0, 92.0, 120.0, 78.0, 62.0];



/// FILETIME（100ns since 1601-01-01 UTC）→ "YYYY-MM-DD HH:MM"（本地时区）
pub fn format_filetime(filetime: u64) -> String {
    if filetime == 0 {
        return String::new();
    }
    // 1601-01-01 → 1970-01-01 相差 11644473600 秒
    let secs_since_1601 = (filetime / 10_000_000) as i64;
    let unix = secs_since_1601 - 11_644_473_600;
    if unix <= 0 {
        return String::new();
    }
    // 依本地时区偏移修正（读 TZ 太麻烦，用 libc 的 localtime 替代实现：直接算 UTC+本地偏移）
    let offset = local_utc_offset_secs();
    let t = unix + offset;
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60
    )
}

/// 当前本地时间 → "YYYYmmddHHMMSSmmm"（毫秒，用于临时目录名）
///
/// 毫秒部分没有任何额外系统开销：`SystemTime::now()` 本来就取了纳秒精度，
/// 这里只是多格式化 3 位数字，不做额外 syscall。
pub fn local_now_stamp_ms() -> String {
    let Ok(d) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) else {
        return local_now_stamp();
    };
    let millis = d.subsec_millis();
    format!("{}{:03}", local_now_stamp(), millis)
}

/// 当前本地时间 → "YYYYmmddHHMMSS"（用于临时目录名，精确到秒）
pub fn local_now_stamp() -> String {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let t = unix + local_utc_offset_secs();
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}{m:02}{d:02}{:02}{:02}{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

fn local_utc_offset_secs() -> i64 {
    // 用 libc::localtime_r 拿 tm_gmtoff 最稳，但这里避免引入 libc 依赖：
    // 读 /etc/localtime 太复杂，退化为按 TZ 环境变量或系统默认（Asia/Shanghai=+8）
    match std::env::var("TZ").ok().as_deref() {
        Some("UTC") | Some("Etc/UTC") => 0,
        _ => 8 * 3600,
    }
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grouped_bytes() {
        assert_eq!(format_bytes_grouped(0), "0");
        assert_eq!(format_bytes_grouped(999), "999");
        assert_eq!(format_bytes_grouped(1000), "1,000");
        assert_eq!(format_bytes_grouped(200261), "200,261");
        assert_eq!(format_bytes_grouped(1234567890), "1,234,567,890");
    }

    #[test]
    fn compact_bytes() {
        assert_eq!(format_bytes_compact(512), "512 字节");
        assert_eq!(format_bytes_compact(2048), "2.0 KB");
        assert_eq!(format_bytes_compact(200261), "196 KB");
    }

    #[test]
    fn modified_truncation() {
        assert_eq!(format_modified("2026-12-08 15:42:54.9795778"), "2026-12-08 15:42");
        assert_eq!(format_modified(""), "");
    }

    #[test]
    fn sort_key_roundtrip() {
        for i in 0..7 {
            assert_eq!(SortKey::from_index(i).index(), i);
        }
    }

    #[test]
    fn kind_labels() {
        assert_eq!(kind_label("src", true, false), "文件夹");
        assert_eq!(kind_label("a.7z", false, false), "7Z 压缩文件");
        assert_eq!(kind_label("a.txt", false, false), "TXT 文件");
        assert_eq!(kind_label("README", false, true), "文件");
    }
}
