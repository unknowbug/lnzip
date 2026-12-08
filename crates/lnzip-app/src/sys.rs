//! 平台适配：配置路径、目录列举、时间格式化、外部文件对话框、打开文件。

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use lnzip_core::model::{attrs_dos, format_modified, kind_label};
use lnzip_ui::listview::ViewMode;

use crate::state::{Row, Settings};

// ---------------------------------------------------------------------------
// 路径
// ---------------------------------------------------------------------------

pub fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn config_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CONFIG_HOME") {
        let p = PathBuf::from(x);
        if !p.as_os_str().is_empty() {
            return p.join("lnzip");
        }
    }
    home().join(".config/lnzip")
}

/// 这个文件是不是档案——**看内容，不看扩展名**。
///
/// 伪装包（JPG/PNG/MP4 里塞 ZIP）扩展名是图片，WinRAR 也是按内容判定的。
/// 判据：已知档案魔数，或 zipfix 能识别出「前缀 + ZIP」结构。
pub fn is_archive_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    if lnzip_ui::icons::looks_like_archive(&path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()) {
        return true;
    }
    // 魔数
    let mut head = [0u8; 8];
    if let Ok(mut f) = std::fs::File::open(path) {
        use std::io::Read;
        if f.read(&mut head).unwrap_or(0) >= 4 {
            let magic_hit = head.starts_with(b"PK\x03\x04")
                || head.starts_with(b"PK\x05\x06")
                || head.starts_with(b"7z\xbc\xaf\x27\x1c")
                || head.starts_with(b"Rar!")
                || head.starts_with(&[0x1f, 0x8b])
                || head.starts_with(b"BZh")
                || head.starts_with(&[0xfd, b'7', b'z', b'X', b'Z'])
                || head.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]);
            if magic_hit {
                return true;
            }
        }
    }
    // 前缀 + ZIP（伪装包最常见形态）
    matches!(lnzip_core::zipfix::analyze(path), Ok(Some(_)))
}

/// ZIP 修复副本目录（缓存，可随时删）
pub fn zipfix_cache_dir() -> PathBuf {
    if let Some(x) = std::env::var_os("XDG_CACHE_HOME") {
        let p = PathBuf::from(x);
        if !p.as_os_str().is_empty() {
            return p.join("lnzip/fixed");
        }
    }
    home().join(".cache/lnzip/fixed")
}

pub fn config_path() -> PathBuf {
    // 允许用环境变量指定配置目录：测试/多套配置时不去碰真实配置
    if let Some(dir) = std::env::var_os("LNZIP_CONFIG_DIR") {
        return PathBuf::from(dir).join("lnzip.ini");
    }
    config_dir().join("lnzip.ini")
}

pub fn default_start_dir() -> PathBuf {
    home()
}


/// 主显示器几何（x, y, w, h，物理像素）。用于首次启动把窗口放到主显示器正中，
/// 而不是甩到 X 的原点（多屏时原点往往不是主屏）。
pub fn primary_monitor_rect() -> Option<(f32, f32, f32, f32)> {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as _;

    type Conn = (x11rb::rust_connection::RustConnection, usize);
    static CONN: OnceLock<Mutex<Option<Conn>>> = OnceLock::new();
    let cell = CONN.get_or_init(|| {
        Mutex::new(x11rb::connect(None).ok().map(|(c, s)| (c, s)))
    });
    let guard = cell.lock().ok()?;
    let (conn, screen) = guard.as_ref()?;
    let root = conn.setup().roots.get(*screen)?.root;
    // RandR 1.5：直接能拿到 primary 标记
    if let Ok(cookie) = conn.randr_get_monitors(root, false) {
        if let Ok(rep) = cookie.reply() {
            let pick = rep
                .monitors
                .iter()
                .find(|m| m.primary)
                .or_else(|| rep.monitors.first());
            if let Some(m) = pick {
                return Some((
                    m.x as f32,
                    m.y as f32,
                    m.width as f32,
                    m.height as f32,
                ));
            }
        }
    }
    // 退回屏幕尺寸（至少不会跑到负坐标）
    let info = conn.setup().roots.get(*screen)?;
    Some((0.0, 0.0, info.width_in_pixels as f32, info.height_in_pixels as f32))
}

/// 所有显示器几何（x, y, w, h，物理像素），按 RandR 顺序。
pub fn monitor_rects() -> Vec<(f32, f32, f32, f32)> {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as _;

    type Conn = (x11rb::rust_connection::RustConnection, usize);
    static CONN: OnceLock<Mutex<Option<Conn>>> = OnceLock::new();
    let cell = CONN.get_or_init(|| Mutex::new(x11rb::connect(None).ok().map(|(c, s)| (c, s))));
    let Ok(guard) = cell.lock() else { return Vec::new() };
    let Some((conn, screen)) = guard.as_ref() else { return Vec::new() };
    let Ok(root) = conn.setup().roots.get(*screen).map(|r| r.root).ok_or(()) else {
        return Vec::new();
    };
    match conn.randr_get_monitors(root, false).ok().and_then(|c| c.reply().ok()) {
        Some(rep) => rep
            .monitors
            .iter()
            .map(|m| (m.x as f32, m.y as f32, m.width as f32, m.height as f32))
            .collect(),
        None => Vec::new(),
    }
}

/// 指针当前所在显示器的几何；找不到就退回主显示器。
pub fn monitor_under_pointer() -> Option<(f32, f32, f32, f32)> {
    let ptr = pointer_global();
    let mons = monitor_rects();
    if let Some((px, py)) = ptr {
        if let Some(m) = mons.iter().find(|(x, y, w, h)| {
            px >= *x && px < *x + *w && py >= *y && py < *y + *h
        }) {
            return Some(*m);
        }
    }
    mons.iter()
        .find(|_| true)
        .copied()
        .or_else(primary_monitor_rect)
}

/// 屏幕绝对指针位置（物理像素）。
///
/// 拖动窗口必须用这个：egui 的指针坐标是**窗口内**坐标，窗口跟着鼠标走时它几乎不变，
/// 差值会被吃掉（表现为"鼠标走了窗口没走"）。这里直接问 X 服务器要根窗口指针位置，
/// 与窗口位置无关。连接缓存一次，失败则返回 None（调用方降级到窗口内坐标）。
pub fn pointer_global() -> Option<(f32, f32)> {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::ConnectionExt;

    type Conn = (x11rb::rust_connection::RustConnection, usize);
    static CONN: OnceLock<Mutex<Option<Conn>>> = OnceLock::new();

    let cell = CONN.get_or_init(|| {
        let c = x11rb::connect(None)
            .ok()
            .map(|(conn, screen)| (conn, screen));
        Mutex::new(c)
    });
    let guard = cell.lock().ok()?;
    let (conn, screen) = guard.as_ref()?;
    let root = conn.setup().roots.get(*screen)?.root;
    let reply = conn.query_pointer(root).ok()?.reply().ok()?;
    Some((reply.root_x as f32, reply.root_y as f32))
}

/// 写配置前留一份上一版：`<name>.bak`。
///
/// 口令管理器条目和界面设置同在一个文件里，历史上真的被我误删过一次
/// （测试时 rm 掉了 ini，条目全没了），所以每次写都保留上一版。
fn backup_before_write(path: &Path) {
    if !path.exists() {
        return;
    }
    let bak = path.with_extension("ini.bak");
    if std::fs::copy(path, &bak).is_ok() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&bak, std::fs::Permissions::from_mode(0o600));
        }
    }
}

/// 以 0600 权限原子写入（先写 tmp 再 rename），避免崩溃时留下半截配置。
pub fn write_private(path: &Path, contents: &str) {
    use std::io::Write;
    // 写之前留一份上一版（口令条目和设置在同一文件里，误写一次就全没了）
    backup_before_write(path);
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(contents.as_bytes())?;
        f.sync_all()?;
        Ok(())
    };
    if write().is_ok() {
        let _ = std::fs::rename(&tmp, path);
    } else {
        let _ = std::fs::remove_file(&tmp);
    }
}

/// 一次性告警（同一进程内同类告警只打一次 stderr）
pub fn warn_once(msg: &str) {
    use std::sync::Mutex;
    use std::sync::OnceLock;
    static SEEN: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    let seen = SEEN.get_or_init(|| Mutex::new(Vec::new()));
    let mut guard = seen.lock().unwrap_or_else(|e| e.into_inner());
    if guard.iter().any(|m| m == msg) {
        return;
    }
    guard.push(msg.to_string());
    eprintln!("[warn] {msg}");
}

// ---------------------------------------------------------------------------
// 时间
// ---------------------------------------------------------------------------

fn tz_offset() -> i64 {
    static OFF: OnceLock<i64> = OnceLock::new();
    *OFF.get_or_init(|| {
        // 一次性读取本机时区偏移（%z 形如 +0800）
        let out = std::process::Command::new("date").arg("+%z").output();
        let Ok(o) = out else { return 0 };
        let s = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let b = s.as_bytes();
        if b.len() < 5 {
            return 0;
        }
        let sign = if b[0] == b'-' { -1 } else { 1 };
        let h: i64 = s[1..3].parse().unwrap_or(0);
        let m: i64 = s[3..5].parse().unwrap_or(0);
        sign * (h * 3600 + m * 60)
    })
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as i64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// 本地时间 `YYYY-MM-DD HH:MM`（与 7z 列出的时间同一显示口径）
pub fn epoch_to_local(secs: i64) -> String {
    let t = secs + tz_offset();
    let days = t.div_euclid(86400);
    let rem = t.rem_euclid(86400);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", rem / 3600, (rem % 3600) / 60)
}

pub fn mtime_string(md: &std::fs::Metadata) -> String {
    match md.modified() {
        Ok(t) => match t.duration_since(UNIX_EPOCH) {
            Ok(d) => epoch_to_local(d.as_secs() as i64),
            Err(_) => String::new(),
        },
        Err(_) => String::new(),
    }
}

// ---------------------------------------------------------------------------
// 文件系统列举
// ---------------------------------------------------------------------------

/// 读目录 → 行（不含排序）。返回 (行, 错误消息)。
pub fn fs_rows(dir: &Path) -> (Vec<Row>, Option<String>) {
    let rd = match std::fs::read_dir(dir) {
        Ok(r) => r,
        Err(e) => return (Vec::new(), Some(format!("无法读取文件夹：{e}"))),
    };
    let mut rows = Vec::new();
    for ent in rd.flatten() {
        let name = ent.file_name().to_string_lossy().to_string();
        let path = ent.path();
        let md = match std::fs::symlink_metadata(&path) {
            Ok(m) => m,
            Err(_) => continue,
        };
        let is_dir = md.is_dir();
        let is_link = md.file_type().is_symlink();
        let readonly = md.permissions().readonly();
        let hidden = name.starts_with('.');
        rows.push(Row {
            name: name.clone(),
            path: path.clone(),
            entry: String::new(),
            is_dir,
            size: if is_dir { 0 } else { md.len() },
            size_known: !is_dir,
            packed: 0,
            packed_known: false,
            kind: if is_link {
                "快捷方式".to_string()
            } else {
                kind_label(&name, is_dir, false)
            },
            modified: format_modified(&mtime_string(&md)),
            crc: String::new(),
            attrs: attrs_dos(is_dir, readonly, hidden, false, true),
        });
    }
    (rows, None)
}


// ---------------------------------------------------------------------------
// 外部文件对话框（zenity，缺失时返回 None 由调用方降级）
// ---------------------------------------------------------------------------

fn have_zenity() -> bool {
    static HAS: OnceLock<bool> = OnceLock::new();
    *HAS.get_or_init(|| {
        std::process::Command::new("sh")
            .arg("-c")
            .arg("command -v zenity")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    })
}

fn run_zenity(args: &[&str]) -> Option<PathBuf> {
    if !have_zenity() {
        return None;
    }
    let out = std::process::Command::new("zenity")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(PathBuf::from(s))
    }
}

pub fn pick_file(title: &str, start: &Path) -> Option<PathBuf> {
    run_zenity(&[
        "--file-selection",
        "--title",
        title,
        "--filename",
        &format!("{}/", start.display()),
    ])
}

pub fn pick_save_file(title: &str, start: &Path, name: &str) -> Option<PathBuf> {
    run_zenity(&[
        "--file-selection",
        "--save",
        "--confirm-overwrite",
        "--title",
        title,
        "--filename",
        &format!("{}/{name}", start.display()),
    ])
}

pub fn pick_dir(title: &str, start: &Path) -> Option<PathBuf> {
    run_zenity(&[
        "--file-selection",
        "--directory",
        "--title",
        title,
        "--filename",
        &format!("{}/", start.display()),
    ])
}

pub fn open_with_system(path: &Path) {
    let _ = std::process::Command::new("xdg-open")
        .arg(path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

// ---------------------------------------------------------------------------
// 设置持久化（[Settings] 段，其它段原样保留）
// ---------------------------------------------------------------------------

impl Settings {
    pub fn load(path: &Path) -> Self {
        let mut s = Settings::default();
        let Ok(text) = std::fs::read_to_string(path) else { return s };
        let mut in_sec = false;
        for line in text.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                in_sec = l.eq_ignore_ascii_case("[Settings]");
                continue;
            }
            if !in_sec {
                continue;
            }
            let Some((k, v)) = l.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "format" => s.default_format = v.parse().unwrap_or(0),
                "level" => s.default_level = v.parse().unwrap_or(3),
                "view" => {
                    s.view = match v {
                        "list" => ViewMode::List,
                        "icons" => ViewMode::Icons,
                        _ => ViewMode::Details,
                    }
                }
                "toolbar" => s.show_toolbar = v != "0",
                "statusbar" => s.show_statusbar = v != "0",
                "dirs_first" => s.dirs_first = v != "0",
                "group_by_type" => s.group_by_type = v != "0",
                "confirm_delete" => s.confirm_delete = v != "0",
                "auto_try_passwords" => s.auto_try_passwords = v != "0",
                "cols" => {
                    let parts: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if parts.len() == 7 {
                        for (i, p) in parts.iter().enumerate() {
                            s.cols[i] = *p;
                        }
                    }
                }
                "show_password" => s.show_password = v != "0",
                "save_password" => s.save_password = v != "0",
                "extract_open_after" => s.extract_open_after = v != "0",
                "extract_flat" => s.extract_flat = v != "0",
                "extract_overwrite" => s.extract_overwrite = v.parse().unwrap_or(0),
                "pos_set" => s.pos_set = v != "0",
                "pos_compact_set" => s.pos_compact_set = v != "0",
                "pos_compact" => {
                    let mut it = v.split(',');
                    if let (Some(x), Some(y)) = (it.next(), it.next()) {
                        if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                            s.pos_compact = [x, y];
                        }
                    }
                }
                "pos" => {
                    let mut it = v.split(',');
                    if let (Some(x), Some(y)) = (it.next(), it.next()) {
                        if let (Ok(x), Ok(y)) = (x.parse(), y.parse()) {
                            s.pos = [x, y];
                        }
                    }
                }
                "add_format" => s.add_format = v.parse().unwrap_or(0),
                "add_level" => s.add_level = v.parse().unwrap_or(3),
                "add_volume" => s.add_volume = v.parse().unwrap_or(0),
                "add_update" => s.add_update = v.parse().unwrap_or(0),
                "add_method" => s.add_method = v.parse().unwrap_or(0),
                "add_dict" => s.add_dict = v.parse().unwrap_or(2),
                "add_solid" => s.add_solid = v != "0",
                "add_sfx" => s.add_sfx = v != "0",
                "add_delete_after" => s.add_delete_after = v != "0",
                "add_test_after" => s.add_test_after = v != "0",
                "add_recurse" => s.add_recurse = v != "0",
                "add_store_paths" => s.add_store_paths = v != "0",
                "win" => {
                    let parts: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                    if parts.len() == 2 {
                        s.win = [parts[0].max(640.0), parts[1].max(400.0)];
                    }
                }
                _ => {}
            }
        }
        s
    }

    /// 写配置：先留一份上一版（`lnzip.ini.bak`），再原子替换。
    /// 口令管理器条目也在同一个文件里，误写/误删一次就全没了——这个备份是必须的。
    pub fn save(&self, path: &Path) {
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        let mut out = String::new();
        let mut skipping = false;
        for line in existing.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                skipping = t.eq_ignore_ascii_case("[Settings]");
                if !skipping {
                    out.push_str(line);
                    out.push('\n');
                }
                continue;
            }
            if !skipping {
                out.push_str(line);
                out.push('\n');
            }
        }
        out.push_str("[Settings]\n");
        out.push_str(&format!("format={}\n", self.default_format));
        out.push_str(&format!("level={}\n", self.default_level));
        out.push_str(&format!(
            "view={}\n",
            match self.view {
                ViewMode::Details => "details",
                ViewMode::List => "list",
                ViewMode::Icons => "icons",
            }
        ));
        out.push_str(&format!("toolbar={}\n", self.show_toolbar as u8));
        out.push_str(&format!("statusbar={}\n", self.show_statusbar as u8));
        out.push_str(&format!("dirs_first={}\n", self.dirs_first as u8));
        out.push_str(&format!("group_by_type={}\n", self.group_by_type as u8));
        out.push_str(&format!("confirm_delete={}\n", self.confirm_delete as u8));
        out.push_str(&format!("auto_try_passwords={}\n", self.auto_try_passwords as u8));
        out.push_str(&format!(
            "cols={}\n",
            self.cols.iter().map(|c| format!("{c:.0}")).collect::<Vec<_>>().join(",")
        ));
        out.push_str(&format!("win={:.0},{:.0}\n", self.win[0], self.win[1]));
        out.push_str(&format!("show_password={}\n", self.show_password as u8));
        out.push_str(&format!("save_password={}\n", self.save_password as u8));
        out.push_str(&format!("extract_open_after={}\n", self.extract_open_after as u8));
        out.push_str(&format!("extract_flat={}\n", self.extract_flat as u8));
        out.push_str(&format!("extract_overwrite={}\n", self.extract_overwrite));
        out.push_str(&format!("pos={:.0},{:.0}\n", self.pos[0], self.pos[1]));
        out.push_str(&format!("pos_set={}\n", self.pos_set as u8));
        out.push_str(&format!("pos_compact={:.0},{:.0}\n", self.pos_compact[0], self.pos_compact[1]));
        out.push_str(&format!("pos_compact_set={}\n", self.pos_compact_set as u8));
        out.push_str(&format!("add_format={}\n", self.add_format));
        out.push_str(&format!("add_level={}\n", self.add_level));
        out.push_str(&format!("add_volume={}\n", self.add_volume));
        out.push_str(&format!("add_update={}\n", self.add_update));
        out.push_str(&format!("add_method={}\n", self.add_method));
        out.push_str(&format!("add_dict={}\n", self.add_dict));
        out.push_str(&format!("add_solid={}\n", self.add_solid as u8));
        out.push_str(&format!("add_sfx={}\n", self.add_sfx as u8));
        out.push_str(&format!("add_delete_after={}\n", self.add_delete_after as u8));
        out.push_str(&format!("add_test_after={}\n", self.add_test_after as u8));
        out.push_str(&format!("add_recurse={}\n", self.add_recurse as u8));
        out.push_str(&format!("add_store_paths={}\n", self.add_store_paths as u8));
        write_private(path, &out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil() {
        // 1970-01-01
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        // 2000-02-29
        assert_eq!(civil_from_days(11016), (2000, 2, 29));
    }

    #[test]
    fn epoch_string_shape() {
        let s = epoch_to_local(1_767_000_000);
        assert_eq!(s.len(), 16, "{s}");
        assert_eq!(&s[4..5], "-");
        assert_eq!(&s[13..14], ":");
    }
}
#[cfg(test)]
mod config_tests {
    use super::*;

    #[test]
    fn save_keeps_previous_version_as_bak() {
        let dir = std::env::temp_dir().join(format!("lnzip-cfg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("lnzip.ini");

        // 第一版：带一条口令条目
        std::fs::write(&path, "[Passwords]\n0=demo\u{1f}demo\u{1f}deadbeef\n").unwrap();
        let mut st = Settings::default();
        st.show_password = true;
        st.save(&path);

        // 第二版：改了设置
        st.show_password = false;
        st.save(&path);

        let bak = dir.join("lnzip.ini.bak");
        assert!(bak.exists(), "必须留下上一版备份");
        let bak_text = std::fs::read_to_string(&bak).unwrap();
        assert!(
            bak_text.contains("[Passwords]") && bak_text.contains("deadbeef"),
            "备份必须保住口令条目：{bak_text}"
        );
        let now = std::fs::read_to_string(&path).unwrap();
        assert!(now.contains("[Passwords]"), "写入时不能丢掉 [Passwords] 段");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_dir_env_override() {
        std::env::set_var("LNZIP_CONFIG_DIR", "/tmp/lnzip-cfg-override");
        assert_eq!(config_path(), std::path::PathBuf::from("/tmp/lnzip-cfg-override/lnzip.ini"));
        std::env::remove_var("LNZIP_CONFIG_DIR");
    }
}
