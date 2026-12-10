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
type FnOpen = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, i32) -> *mut c_void;
type FnCount = unsafe extern "C" fn(*mut c_void) -> u32;
type FnItemPath = unsafe extern "C" fn(*mut c_void, u32, *mut c_char, i32) -> i32;
type FnItemIsDir = unsafe extern "C" fn(*mut c_void, u32) -> i32;
type FnItemSize = unsafe extern "C" fn(*mut c_void, u32) -> u64;
type FnItemSymlink = unsafe extern "C" fn(*mut c_void, u32, *mut c_char, i32) -> i32;
type FnItemU64 = unsafe extern "C" fn(*mut c_void, u32) -> u64;
type FnItemU32 = unsafe extern "C" fn(*mut c_void, u32) -> u32;
type PickPath = unsafe extern "C" fn(*mut c_void, u32) -> *mut c_char;
type OnData = unsafe extern "C" fn(*mut c_void, u32, *const c_void, u32) -> u32;
type FnExtract =
    unsafe extern "C" fn(*mut c_void, PickPath, OnData, *mut c_void, *const c_char, *mut c_char, i32) -> i32;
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
    let h = unsafe {
        (a.open)(
            cp.as_ptr(),
            cpw.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()),
            err.as_mut_ptr() as *mut c_char,
            err.len() as i32,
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
        if !cand.exists() {
            return cand;
        }
    }
    parent.join(format!("{stem} (copy)"))
}

struct Ctx {
    dest: PathBuf,
    anchor: String,
    existing: Existing,
    report: Report,
    current: Option<std::fs::File>,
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
        if e.is_dir {
            self.picked_dirs += 1;
            return Some((target, true));
        }
        if let Some(link) = &e.symlink {
            // 符号链接条目：优先原样建链接；建不出来就退回普通文件，别把条目丢掉
            if !target.exists() {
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
        if target.exists() {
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

/// 真正解压。`progress` 收到累计字节。
///
/// 实现要点：C 侧回调里不能借用 Rust 的借用检查，所以用 `Ctx` 放状态、
/// 通过裸指针传过去，并在整个调用期间保证它的生命周期。
pub fn extract(plan: &Plan, progress: impl FnMut(u64) + 'static) -> Result<Report, String> {
    let (h, a) = open_archive(plan.archive, plan.password)?;
    let entries = entries(plan.archive, plan.password)?;
    let anchor = crate::selection::anchor(plan.selection);
    let mut ctx = Ctx {
        dest: plan.dest.to_path_buf(),
        anchor: anchor.clone(),
        existing: plan.existing,
        report: Report {
            anchor,
            ..Default::default()
        },
        current: None,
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
                if let Some(parent) = target.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                if is_dir {
                    // 目录条目：建目录（幂等，天然合并且不删任何东西）
                    let _ = std::fs::create_dir_all(&target);
                    ctx.current = None;
                } else {
                    match std::fs::File::create(&target) {
                        Ok(f) => ctx.current = Some(f),
                        Err(e) => {
                            ctx.error = Some(format!("写入 {} 失败：{e}", target.display()));
                            ctx.current = None;
                            return std::ptr::null_mut();
                        }
                    }
                }
                let s = CString::new(target.to_string_lossy().as_bytes()).unwrap_or_default();
                ctx.current_target = s.into_bytes_with_nul();
                ctx.current_target.as_mut_ptr() as *mut c_char
            }
            None => {
                ctx.current = None;
                std::ptr::null_mut()
            }
        }
    }

    unsafe extern "C" fn data_cb(user: *mut c_void, _idx: u32, data: *const c_void, len: u32) -> u32 {
        let ctx = &mut *(user as *mut Ctx);
        use std::io::Write;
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

    let user = &mut ctx as *mut Ctx as *mut c_void;
    let cpw = plan
        .password
        .filter(|p| !p.is_empty())
        .and_then(|p| CString::new(p).ok());
    let mut err = [0i8; 512];
    let rc = unsafe {
        (a.extract)(
            h.0,
            pick_cb,
            data_cb,
            user,
            cpw.as_ref().map(|c| c.as_ptr()).unwrap_or(std::ptr::null()),
            err.as_mut_ptr() as *mut c_char,
            err.len() as i32,
        )
    };
    // 统计：文件/目录数由 pick 阶段累计
    ctx.report.files = ctx.picked_files;
    ctx.report.dirs = ctx.picked_dirs;
    if let Some(e) = ctx.error.take() {
        return Err(e);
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
