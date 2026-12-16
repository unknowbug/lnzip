//! 7-Zip SDK 解压后端（Rust 侧）。
//!
//! 分工：
//! * `vendor/7zip-build/lib7z.so`（7-Zip 26.06 + 我们的 `seven_shim.cpp`）负责**解析**：
//!   格式识别、解码、解密；它把每个条目的数据通过回调交给我们。
//! * 本模块负责**落盘**：提根（路径改写）、冲突策略、zip-slip 防护、写入文件。
//!
//! 因此解压全程没有暂存目录、没有搬移、没有删除——见 `docs/ARCHITECTURE-RULES.md`。

use crate::safe_fs::Existing;
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};

// ---- lib7z.so 的 C 接口 ---------------------------------------------------
type FnOpen = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, i32, *mut i32) -> *mut c_void;
type FnCount = unsafe extern "C" fn(*mut c_void) -> u32;
type FnItemPath = unsafe extern "C" fn(*mut c_void, u32, *mut c_char, i32) -> i32;
type FnItemIsDir = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type FnItemSize = unsafe extern "C" fn(*mut c_void, u32) -> u64;
type FnItemSymlink = unsafe extern "C" fn(*mut c_void, u32, *mut c_char, i32) -> i32;
type FnItemU64 = unsafe extern "C" fn(*mut c_void, u32) -> u64;
type FnItemU32 = unsafe extern "C" fn(*mut c_void, u32) -> u32;
type FnTestOne = unsafe extern "C" fn(*mut c_void, u32, *const c_char, *mut c_char, i32) -> i32;
type FnItemEnc = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type FnArcEnc = unsafe extern "C" fn(*mut c_void) -> i32;
type PickPath = unsafe extern "C" fn(*mut c_void, u32) -> *mut c_char;
type OnData = unsafe extern "C" fn(*mut c_void, u32, *const c_void, u32) -> u32;
type OnDone = unsafe extern "C" fn(*mut c_void, u32);
type FnExtract = unsafe extern "C" fn(
    *mut c_void,
    PickPath,
    OnData,
    OnDone,
    *mut c_void,
    *const c_char,
    *mut c_char,
    i32,
    *mut u32,
    *mut i32,
    *mut u64,
) -> i32;
type FnClose = unsafe extern "C" fn(*mut c_void);

#[derive(Clone, Copy)]
struct Api {
    open: FnOpen,
    count: FnCount,
    item_path: FnItemPath,
    item_is_dir: FnItemIsDir,
    item_size: FnItemSize,
    item_symlink: FnItemSymlink,
    item_mtime: FnItemU64,
    item_crc: FnItemU32,
    item_packsize: FnItemU64,
    item_attrib: FnItemU32,
    item_posix: FnItemU32,
    test_one: FnTestOne,
    item_encrypted: FnItemEnc,
    archive_encrypted: FnArcEnc,
    extract: FnExtract,
    close: FnClose,
}

extern "C" {
    fn dlopen(filename: *const c_char, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlerror() -> *const c_char;
}

const RTLD_NOW: i32 = 2;

fn lib_candidates() -> Vec<String> {
    let mut v = Vec::new();
    if let Ok(p) = std::env::var("LNZIP_7Z_LIB") {
        if !p.is_empty() {
            v.push(p);
        }
    }
    // 安装位置 → 开发时仓库内 → 系统（可选的"借系统 7-Zip"，ABI 风险自负）
    v.push("/usr/lib/lnzip/lib7z.so".to_string());
    v.push("vendor/7zip-build/lib7z.so".to_string());
    v.push("lib7z.so".to_string());
    v
}

fn api() -> Result<&'static Api, String> {
    use std::sync::OnceLock as OL;
    static API: OL<Result<Api, String>> = OL::new();
    let r = API.get_or_init(|| {
        let mut last_err = String::from("未找到 lib7z.so");
        for path in lib_candidates() {
            let Ok(c) = CString::new(path.clone()) else { continue };
            let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
            if h.is_null() {
                unsafe {
                    let e = dlerror();
                    if !e.is_null() {
                        last_err = format!("{path}: {}", CStr::from_ptr(e).to_string_lossy());
                    }
                }
                continue;
            }
            let sym = |name: &str| -> Option<*mut c_void> {
                let c = CString::new(name).ok()?;
                let p = unsafe { dlsym(h, c.as_ptr()) };
                (!p.is_null()).then_some(p)
            };
            macro_rules! take {
                ($n:literal, $t:ty) => {
                    match sym($n) {
                        Some(p) => unsafe { std::mem::transmute::<*mut c_void, $t>(p) },
                        None => {
                            last_err = format!("{path} 缺少符号 {}", $n);
                            continue;
                        }
                    }
                };
            }
            let api = Api {
                open: take!("lz_open", FnOpen),
                count: take!("lz_count", FnCount),
                item_path: take!("lz_item_path", FnItemPath),
                item_is_dir: take!("lz_item_is_dir", FnItemIsDir),
                item_size: take!("lz_item_size", FnItemSize),
                item_symlink: take!("lz_item_symlink", FnItemSymlink),
                item_mtime: take!("lz_item_mtime", FnItemU64),
                item_crc: take!("lz_item_crc", FnItemU32),
                item_packsize: take!("lz_item_packsize", FnItemU64),
                item_attrib: take!("lz_item_attrib", FnItemU32),
                item_posix: take!("lz_item_posix_attrib", FnItemU32),
                test_one: take!("lz_test_one", FnTestOne),
                item_encrypted: take!("lz_item_encrypted", FnItemEnc),
                archive_encrypted: take!("lz_archive_encrypted", FnArcEnc),
                extract: take!("lz_extract", FnExtract),
                close: take!("lz_close", FnClose),
            };
            return Ok(api);
        }
        Err(last_err)
    });
    match r {
        Ok(a) => Ok(a),
        Err(e) => Err(e.clone()),
    }
}

/// 后端是否可用（缺 .so 时 UI 应给出明确提示，而不是静默失败）
pub fn available() -> bool {
    api().is_ok()
}

pub fn unavailable_reason() -> String {
    api().err().unwrap_or_default()
}

// ---- 条目 ----------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// 非空 = 符号链接，内容是链接目标
    pub symlink: Option<String>,
    /// FILETIME（100ns since 1601），0 表示未知
    pub mtime: u64,
    pub crc: u32,
    pub pack_size: u64,
    pub attrib: u32,
    /// POSIX 权限位（mode & 0o7777），0 表示无
    pub posix_attrib: u32,
    /// 该条目是否加密（7-Zip 的 kpidEncrypted，读头部即可得，不需要解码数据）
    pub encrypted: bool,
}

struct HandleGuard(*mut c_void, FnClose);
impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { (self.1)(self.0) }
        }
    }
}

fn open_archive(archive: &Path, password: Option<&str>) -> Result<(HandleGuard, Api), String> {
    let a = api()?;
    let cp = CString::new(archive.to_string_lossy().as_bytes())
        .map_err(|_| "路径含 NUL".to_string())?;
    let cpw = password
        .filter(|p| !p.is_empty())
        .and_then(|p| CString::new(p).ok());
    let mut err = [0i8; 512];
    let mut pw_needed: i32 = 0;
    let h = unsafe {
        (a.open)(
            cp.as_ptr(),
            cpw.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()),
            err.as_mut_ptr() as *mut c_char,
            err.len() as i32,
            &mut pw_needed,
        )
    };
    if h.is_null() {
        let msg = unsafe { CStr::from_ptr(err.as_ptr() as *const c_char) }
            .to_string_lossy()
            .to_string();
        let need_pw = msg.to_lowercase().contains("password") || msg.contains("加密");
        return Err(if need_pw {
            "需要密码（口令错误或未提供）".to_string()
        } else if msg.trim().is_empty() {
            "无法打开档案（格式不支持或口令错误）".to_string()
        } else {
            msg
        });
    }
    Ok((HandleGuard(h, a.close), *a))
}

/// 列出条目（不解压）
pub fn entries(archive: &Path, password: Option<&str>) -> Result<Vec<Entry>, String> {
    let (h, a) = open_archive(archive, password)?;
    let n = unsafe { (a.count)(h.0) };
    let mut out = Vec::with_capacity(n as usize);
    let mut buf = vec![0u8; 8192];
    for i in 0..n {
        let need = unsafe { (a.item_path)(h.0, i, buf.as_mut_ptr() as *mut c_char, buf.len() as i32) };
        if need < 0 {
            continue;
        }
        if need as usize >= buf.len() {
            buf.resize(need as usize + 1, 0);
            unsafe { (a.item_path)(h.0, i, buf.as_mut_ptr() as *mut c_char, buf.len() as i32) };
        }
        let path = String::from_utf8_lossy(&buf[..need as usize]).to_string();
        let link_need = unsafe {
            (a.item_symlink)(h.0, i, buf.as_mut_ptr() as *mut c_char, buf.len() as i32)
        };
        let symlink = if link_need >= 0 {
            if link_need as usize >= buf.len() {
                buf.resize(link_need as usize + 1, 0);
                unsafe { (a.item_symlink)(h.0, i, buf.as_mut_ptr() as *mut c_char, buf.len() as i32) };
            }
            Some(String::from_utf8_lossy(&buf[..link_need as usize]).to_string())
        } else {
            None
        };
        out.push(Entry {
            path,
            is_dir: unsafe { (a.item_is_dir)(h.0, i) } != 0,
            size: unsafe { (a.item_size)(h.0, i) },
            symlink,
            mtime: unsafe { (a.item_mtime)(h.0, i) },
            crc: unsafe { (a.item_crc)(h.0, i) },
            pack_size: unsafe { (a.item_packsize)(h.0, i) },
            attrib: unsafe { (a.item_attrib)(h.0, i) },
            posix_attrib: unsafe { (a.item_posix)(h.0, i) },
            encrypted: unsafe { (a.item_encrypted)(h.0, i) } != 0,
        });
    }
    Ok(out)
}

// ---- 解压 ----------------------------------------------------------------

pub struct Plan<'a> {
    pub archive: &'a Path,
    /// 空 = 整档
    pub selection: &'a [String],
    pub dest: &'a Path,
    pub password: Option<&'a str>,
    pub existing: Existing,
    /// 还原档案内的时间戳与权限（默认 true，与 WinRAR 一致）
    pub restore_meta: bool,
}

#[derive(Debug, Default, Clone)]
pub struct Report {
    pub files: u64,
    pub dirs: u64,
    pub skipped: u64,
    pub bytes: u64,
    pub anchor: String,
}

fn selected(name: &str, selection: &[String]) -> bool {
    if selection.is_empty() {
        return true;
    }
    let n = name.trim_end_matches('/');
    selection.iter().any(|s| {
        let s = s.trim_end_matches('/');
        n == s || n.starts_with(&format!("{s}/"))
    })
}

/// 防 zip-slip
fn safe_rel(rel: &str) -> Option<&str> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\0') {
        return None;
    }
    if rel.split('/').any(|c| c == ".." || c == ".") {
        return None;
    }
    Some(rel)
}

fn unique_name(p: &Path) -> PathBuf {
    let parent = p.parent().unwrap_or(Path::new(""));
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().to_string());
    for n in 2..1000 {
        let name = match &ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let cand = parent.join(name);
        // 用 symlink_metadata：悬空符号链接也算「已存在」，不能当成空位
        if std::fs::symlink_metadata(&cand).is_err() {
            return cand;
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    parent.join(format!("{stem} ({stamp})"))
}

/// 目标路径相对解压根的**祖先目录**里不得出现符号链接。
/// 否则 `dest/link/pwn`（link 是归档里刚建好的 symlink）会把数据写到解压目标之外；
/// 同理 `dest/sub` 若是指向别处的 symlink，也不能顺着写进去。
fn symlink_in_ancestors(dest: &Path, target: &Path) -> bool {
    let Ok(rel) = target.strip_prefix(dest) else { return true };
    let comps: Vec<_> = rel.components().collect();
    if comps.len() <= 1 {
        return false;
    }
    let mut cur = dest.to_path_buf();
    for c in &comps[..comps.len() - 1] {
        cur.push(c.as_os_str());
        if let Ok(md) = std::fs::symlink_metadata(&cur) {
            if md.file_type().is_symlink() {
                return true;
            }
        }
    }
    false
}

/// 目标本身已存在且是符号链接（含悬空链接）。
fn target_is_symlink(target: &Path) -> bool {
    std::fs::symlink_metadata(target)
        .map(|md| md.file_type().is_symlink())
        .unwrap_or(false)
}

struct Ctx {
    dest: PathBuf,
    anchor: String,
    existing: Existing,
    restore_meta: bool,
    entries_meta: Vec<(u64, u32)>,
    report: Report,
    current: Option<std::fs::File>,
    pending: Option<PathBuf>,      // 已决定路径但还没创建文件（等第一条数据）
    pending_dirs: Vec<PathBuf>,    // 已掠过、等 kOK 再建的目录
    last_target: Option<PathBuf>,  // 当前文件条目最终落盘路径
    /// 当前正在落盘的**文件**条目索引；目录/跳过/symlink 时为 None。
    /// done_cb 只在索引匹配时处理，避免目录的 mtime/权限被套到上一个文件上。
    active_file_index: Option<u32>,
    /// tar 等归档把符号链接存成「S_IFLNK + 数据即链接目标」：先收数据，
    /// kOK 时再建链接（口令错/CRC 错时不落任何东西）。
    pending_link: Option<(u32, PathBuf, Vec<u8>)>,
    current_target: Vec<u8>, // CString 缓冲（含结尾 NUL）
    progress: Option<Box<dyn FnMut(u64)>>,
    error: Option<String>,
    entries: Option<Vec<Entry>>,
    selection: Vec<String>,
    picked_files: u64,
    picked_dirs: u64,
}

impl Ctx {
    fn pick(&mut self, index: u32) -> Option<(PathBuf, bool)> {
        // 路径由条目名 + 提根 + 冲突策略决定：纯字符串操作
        let entries = self.entries.as_ref()?;
        let e = entries.get(index as usize)?;
        if !selected(&e.path, self.selection.as_slice()) {
            self.report.skipped += 1;
            return None;
        }
        let rel = crate::selection::strip(&e.path, &self.anchor).to_string();
        let rel = safe_rel(&rel)?.to_string();
        let target = self.dest.join(&rel);
        // 路径穿越/写穿防护：祖先里出现符号链接就跳过这个条目
        if symlink_in_ancestors(&self.dest, &target) {
            self.report.skipped += 1;
            return None;
        }
        let target_present = std::fs::symlink_metadata(&target).is_ok();
        if e.is_dir {
            // 目录位置是符号链接时不去顺着创建/合并
            if target_is_symlink(&target) {
                self.report.skipped += 1;
                return None;
            }
            self.picked_dirs += 1;
            return Some((target, true));
        }
        if let Some(link) = &e.symlink {
            // 符号链接条目：优先原样建链接；建不出来就退回普通文件，别把条目丢掉
            if !target_present {
                // 父目录可能是延迟创建的目录条目（尚未 flush），先补建，
                // 否则深层 symlink 的 create_symlink 必然 ENOENT → 退化成普通文件。
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let t = std::path::PathBuf::from(link);
                if crate::safe_fs::create_symlink(&t, &target).is_ok() {
                    self.picked_files += 1;
                    return None;
                }
            } else {
                self.picked_files += 1;
                return None;
            }
        }
        self.picked_files += 1;
        if target_is_symlink(&target) {
            // 已存在的符号链接绝不跟随（File::create 会写穿到链接目标）
            self.report.skipped += 1;
            return None;
        }
        if target_present {
            match self.existing {
                Existing::Replace => {}
                Existing::Skip => {
                    self.report.skipped += 1;
                    return None;
                }
                Existing::Rename => return Some((unique_name(&target), false)),
            }
        }
        Some((target, false))
    }
}

/// 把等着的目录真正建出来（只在确认口令可用、或整体成功后调用）
fn flush_pending_dirs(ctx: &mut Ctx) {
    for d in ctx.pending_dirs.drain(..) {
        // 延迟创建期间路径上可能已经被后面的 symlink 条目占位：再查一次，绝不顺着链接建目录
        if symlink_in_ancestors(&ctx.dest, &d) || target_is_symlink(&d) {
            ctx.report.skipped += 1;
            continue;
        }
        let _ = std::fs::create_dir_all(&d);
    }
}

/// 还原时间戳与权限（只在条目成功解出后调用）
fn apply_meta(path: &Path, filetime: u64, mode: u32) {
    if mode != 0 {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode & 0o7777));
        }
    }
    if filetime > 0 {
        // FILETIME(1601) → UNIX 纪元秒
        let secs = filetime as i64 / 10_000_000 - 11_644_473_600;
        if secs > 0 {
            let when = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64);
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(path) {
                let times = std::fs::FileTimes::new().set_modified(when);
                let _ = f.set_times(times);
            }
        }
    }
}

/// 真正解压。`progress` 收到累计字节。
///
/// 实现要点：C 侧回调里不能借用 Rust 的借用检查，所以用 `Ctx` 放状态、
/// 通过裸指针传过去，并在整个调用期间保证它的生命周期。
pub fn extract(plan: &Plan, progress: impl FnMut(u64) + 'static) -> Result<Report, String> {
    let (h, a) = open_archive(plan.archive, plan.password)?;
    let entries = entries(plan.archive, plan.password)?;
    let anchor = crate::selection::anchor(plan.selection);
    let entries_meta: Vec<(u64, u32)> = entries.iter().map(|e| (e.mtime, e.posix_attrib)).collect();
    let mut ctx = Ctx {
        entries_meta,
        restore_meta: plan.restore_meta,
        dest: plan.dest.to_path_buf(),
        anchor: anchor.clone(),
        existing: plan.existing,
        report: Report {
            anchor,
            ..Default::default()
        },
        current: None,
        pending: None,
        pending_dirs: Vec::new(),
        last_target: None,
        active_file_index: None,
        pending_link: None,
        current_target: Vec::new(),
        progress: Some(Box::new(progress)),
        error: None,
        entries: Some(entries),
        selection: plan.selection.to_vec(),
        picked_files: 0,
        picked_dirs: 0,
    };
    let _ = std::fs::create_dir_all(&ctx.dest);

    unsafe extern "C" fn pick_cb(user: *mut c_void, index: u32) -> *mut c_char {
        let ctx = &mut *(user as *mut Ctx);
        match ctx.pick(index) {
            Some((target, is_dir)) => {
                if is_dir {
                    // 目录条目：**不立刻建**。档案先出现目录、后出现文件，
                    // 若口令错了，立刻建目录就会在目标盘留下空壳（用户实测）。
                    // 记下来，等该条目 7-Zip 报 kOK（done_cb）再建。
                    ctx.current = None;
                    ctx.pending = None;
                    ctx.active_file_index = None;
                    ctx.pending_link = None;
                    ctx.pending_dirs.push(target.clone());
                } else {
                    // tar/Posix 式 symlink：属性里是 S_IFLNK，链接目标作为数据流给出
                    let posix_link = ctx
                        .entries
                        .as_ref()
                        .and_then(|es| es.get(index as usize))
                        .map(|e| e.symlink.is_none() && (e.posix_attrib & 0o170000) == 0o120000)
                        .unwrap_or(false);
                    if posix_link {
                        ctx.current = None;
                        ctx.pending = None;
                        ctx.active_file_index = None;
                        ctx.pending_link = Some((index, target.clone(), Vec::new()));
                        let s = CString::new(target.to_string_lossy().as_bytes()).unwrap_or_default();
                        ctx.current_target = s.into_bytes_with_nul();
                        return ctx.current_target.as_mut_ptr() as *mut c_char;
                    }
                    // 文件：父目录也不在这里建，等第一份数据到达时再建（见 data_cb）
                    // 惰性创建：等第一条数据到达才建文件。
                    // 这样"解密失败/CRC 错误"的条目不会在磁盘上留下 0 字节残骸
                    // （用户实测过：解压失败却留下一个 0 字节的同名文件）。
                    ctx.current = None;
                    ctx.pending = Some(target.clone());
                    ctx.last_target = Some(target.clone());
                    ctx.active_file_index = Some(index);
                    ctx.pending_link = None;
                }
                let s = CString::new(target.to_string_lossy().as_bytes()).unwrap_or_default();
                ctx.current_target = s.into_bytes_with_nul();
                ctx.current_target.as_mut_ptr() as *mut c_char
            }
            None => {
                ctx.current = None;
                ctx.pending = None;
                ctx.active_file_index = None;
                ctx.pending_link = None;
                std::ptr::null_mut()
            }
        }
    }

    unsafe extern "C" fn data_cb(user: *mut c_void, idx: u32, data: *const c_void, len: u32) -> u32 {
        let ctx = &mut *(user as *mut Ctx);
        use std::io::Write;
        if let Some((link_idx, _, buf)) = ctx.pending_link.as_mut() {
            if *link_idx == idx {
                let slice = std::slice::from_raw_parts(data as *const u8, len as usize);
                buf.extend_from_slice(slice);
                return 1;
            }
        }
        if ctx.current.is_none() {
            // 第一份可能的数据到达 → 口令是对的 → 把攒下的目录落地
            flush_pending_dirs(ctx);
            if let Some(p) = ctx.pending.take() {
                if symlink_in_ancestors(&ctx.dest, &p) || target_is_symlink(&p) {
                    ctx.error = Some(format!("拒绝写入符号链接路径：{}", p.display()));
                    return 0;
                }
                if let Some(parent) = p.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                match std::fs::File::create(&p) {
                    Ok(f) => ctx.current = Some(f),
                    Err(e) => {
                        ctx.error = Some(format!("写入 {} 失败：{e}", p.display()));
                        return 0;
                    }
                }
            }
        }
        if let Some(f) = ctx.current.as_mut() {
            let slice = std::slice::from_raw_parts(data as *const u8, len as usize);
            if f.write_all(slice).is_err() {
                return 0;
            }
        }
        ctx.report.bytes += len as u64;
        if let Some(cb) = ctx.progress.as_mut() {
            cb(ctx.report.bytes);
        }
        1
    }

    unsafe extern "C" fn done_cb(user: *mut c_void, index: u32) {
        let ctx = &mut *(user as *mut Ctx);
        ctx.current = None;                      // 关闭该条目的文件句柄
        // 数据即链接目标的 symlink 条目：kOK 时补建父目录并创建链接
        if ctx.pending_link.as_ref().map(|(i, _, _)| *i == index).unwrap_or(false) {
            let (_, target, buf) = ctx.pending_link.take().unwrap();
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let dest = String::from_utf8_lossy(&buf).to_string();
            if crate::safe_fs::create_symlink(Path::new(&dest), &target).is_err() {
                // 建不出来就退回普通文件（内容 = 链接目标文本），别把条目丢掉
                let _ = std::fs::write(&target, &buf);
            }
            return;
        }
        // 目录条目 / 被跳过或由 pick 直接处理的 symlink 也会收到 kOK，
        // 它们的元数据绝不能套到上一个已写出的文件上。
        if ctx.active_file_index != Some(index) {
            return;
        }
        ctx.active_file_index = None;
        // 目录条目不在这里建：口令错时 7-Zip 对目录也会给 kOK（目录没有数据），
        // 一旦在此落地就会留下空壳。见 write_ok / 结尾的 flush。
        let mut path = ctx.pending.take();
        if let Some(p) = &path {
            let _ = std::fs::File::create(p);   // 零字节条目的正常落地
        }
        if path.is_none() {
            // 已经写过数据：路径记在 last_target 里
            path = ctx.last_target.clone();
        }
        if !ctx.restore_meta {
            return;
        }
        if let (Some(p), Some((mtime, mode))) =
            (path, ctx.entries_meta.get(index as usize).copied())
        {
            apply_meta(&p, mtime, mode);
        }
    }

    let user = &mut ctx as *mut Ctx as *mut c_void;
    let cpw = plan
        .password
        .filter(|p| !p.is_empty())
        .and_then(|p| CString::new(p).ok());
    let mut err = [0i8; 512];
    let mut item_errors: u32 = 0;
    let mut first_error: i32 = 0;
    let mut written: u64 = 0;
    let rc = unsafe {
        (a.extract)(
            h.0,
            pick_cb,
            data_cb,
            done_cb,
            user,
            cpw.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()),
            err.as_mut_ptr() as *mut c_char,
            err.len() as i32,
            &mut item_errors,
            &mut first_error,
            &mut written,
        )
    };
    // 统计：文件/目录数由 pick 阶段累计
    ctx.report.files = ctx.picked_files;
    ctx.report.dirs = ctx.picked_dirs;
    if let Some(e) = ctx.error.take() {
        return Err(e);
    }
    // 整体成功 → 把剩下没落地的目录（档案里的空文件夹）补上
    if rc == 0 && item_errors == 0 {
        flush_pending_dirs(&mut ctx);
    }
    // 逐条目错误（7-Zip 用 SetOperationResult 上报，Extract 本身仍可能返回 S_OK）
    if item_errors > 0 {
        // NOperationResult: 0=OK 1=方法不支持 2=数据错误 3=CRC 错误 4=不可用 5=提前结束
        //                   6=尾部多余 7=不是档案 8=头部错误 9=口令错误
        let hint = match first_error {
            9 => "口令错误",
            3 => "CRC 校验失败",
            2 => "数据错误",
            1 => "压缩方法不受支持",
            5 => "档案被截断",
            _ => "条目解压失败",
        };
        let need_pw = first_error == 9
            || (plan.password.is_none() && (first_error == 2 || first_error == 3));
        if need_pw {
            return Err("需要密码（口令错误或未提供）".to_string());
        }
        return Err(format!(
            "{hint}：{item_errors} 个条目未能正确解出（共写入 {written} 字节）"
        ));
    }
    // 期望字节数 vs 实际写入：明显不符也要报，别让用户拿到半截文件还不知道
    if let Some(entries) = ctx.entries.as_ref() {
        let expect: u64 = entries
            .iter()
            .filter(|e| !e.is_dir && e.symlink.is_none())
            .filter(|e| selected(&e.path, ctx.selection.as_slice()))
            .map(|e| e.size)
            .sum();
        let skipped = ctx.report.skipped;
        if expect > 0 && written == 0 && skipped == 0 {
            // 最常见原因就是加密档案没给口令：直接走"需要密码"分支，好让上层弹口令框
            let has_pw = plan.password.map(|p| !p.is_empty()).unwrap_or(false);
            if !has_pw {
                return Err("需要密码（口令错误或未提供）".to_string());
            }
            return Err(format!(
                "解压异常：应当写入 {expect} 字节，实际写入 0 字节"
            ));
        }
    }
    if rc != 0 {
        let msg = unsafe { CStr::from_ptr(err.as_ptr() as *const c_char) }
            .to_string_lossy()
            .to_string();
        // E_ABORT(0x80004004) = 我们的口令回调拒绝了：需要口令
        let need_pw = msg.contains("0x80004004") || msg.to_lowercase().contains("password");
        if need_pw {
            return Err("需要密码（口令错误或未提供）".to_string());
        }
        return Err(if msg.trim().is_empty() {
            "解压失败".to_string()
        } else {
            msg
        });
    }
    Ok(ctx.report)
}

/// 需要口令时的统一错误文本（上层 `looks_like_password_error` 认这个口径）
pub const NEED_PASSWORD: &str = "需要密码（口令错误或未提供）";

/// 档案是否含加密条目 / 头部加密（读头部即可判断，不解码、不落盘、不耗时）。
pub fn needs_password(archive: &Path) -> bool {
    match open_archive(archive, None) {
        Ok((h, a)) => unsafe { (a.archive_encrypted)(h.0) != 0 },
        // 打开失败：只有"头部加密"才算需要口令，其他错误（损坏/格式不支持）不算
        Err(e) => e == NEED_PASSWORD,
    }
}

/// 试解一个条目验证口令（testMode，不写盘）。
///
/// 注意：**这不是判断"要不要密码"的手段**——那由 [`needs_password`] 直接读头部回答。
/// 本函数只用于"给了一个口令，想确认对不对"，且会完整解码一个条目（7-Zip 要判 CRC），
/// 所以只挑最小的条目。绝大多数流程不需要调用它。
///
/// 返回 `Ok(true)` = 口令可用或不需要口令；`Ok(false)` = 需要口令（含口令错误）。
/// 这是"落盘前"的前置校验：加密档案没口令时，**任何目录都不该被创建**。
pub fn verify_password(archive: &Path, password: Option<&str>) -> Result<bool, String> {
    let entries = entries(archive, None)?;
    let (h, a) = open_archive(archive, None)?;
    // 挑**最小的**那个非空文件条目来验口令：
    // testMode 会把该条目完整解码一遍（7-Zip 要做 CRC 校验），
    // 挑第一个动辄几 GB 的条目会让"验口令"比解压本身还慢。
    let Some((idx, _)) = entries
        .iter()
        .enumerate()
        .filter(|(_, e)| !e.is_dir && e.size > 0 && e.symlink.is_none())
        .min_by_key(|(_, e)| e.size)
    else {
        return Ok(true); // 没有可试条目（空档案/纯目录）
    };
    let cpw = password
        .filter(|p| !p.is_empty())
        .and_then(|p| CString::new(p.as_bytes()).ok());
    let mut err = [0i8; 512];
    let rc = unsafe {
        (a.test_one)(
            h.0,
            idx as u32,
            cpw.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()),
            err.as_mut_ptr() as *mut c_char,
            err.len() as i32,
        )
    };
    Ok(rc == 0)
}
