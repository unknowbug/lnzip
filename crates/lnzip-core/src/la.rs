//! 进程内解压的底层：libarchive 的最小安全包装。
//!
//! 为什么不用 `7z` 子进程：7z 只能在命令行上"选中条目 / 控制覆盖"，
//! **不能改写条目路径**（没有 `tar --strip-components` 那种开关）。
//! 于是"选中的目录成为解压根"只能靠"解到别处再搬"，搬移又带出暂存目录、
//! 跨盘 rename、空父目录、覆盖策略不一致等一串问题（历史上还真删过用户数据）。
//!
//! 这里改成自己解：libarchive 负责解析（zip/7z/tar/rar4…），
//! **条目路径由我们改写**，落盘用 `std::fs` 直接写——
//! 于是提根只是字符串操作，冲突处理逐条目决定，全程不创建暂存、不删除任何东西。
//!
//! 动态加载（dlopen `libarchive.so.13`）：不需要 `libarchive-dev`，
//! 只要系统装了 libarchive 运行时（Debian 系多数发行版默认带）。

use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};

const ARCHIVE_OK: c_int = 0;
const ARCHIVE_EOF: c_int = 1;
const ARCHIVE_WARN: c_int = -20;

const AE_IFMT: u32 = 0o170000;
const AE_IFDIR: u32 = 0o040000;
const AE_IFLNK: u32 = 0o120000;

type P = *mut c_void;

struct Api {
    read_new: unsafe extern "C" fn() -> P,
    support_filter_all: unsafe extern "C" fn(P) -> c_int,
    support_format_all: unsafe extern "C" fn(P) -> c_int,
    add_passphrase: Option<unsafe extern "C" fn(P, *const c_char) -> c_int>,
    open_filename: unsafe extern "C" fn(P, *const c_char, usize) -> c_int,
    next_header: unsafe extern "C" fn(P, *mut P) -> c_int,
    read_data_block: unsafe extern "C" fn(P, *mut *const c_void, *mut usize, *mut i64) -> c_int,
    read_free: unsafe extern "C" fn(P) -> c_int,
    error_string: unsafe extern "C" fn(P) -> *const c_char,
    entry_pathname: unsafe extern "C" fn(P) -> *const c_char,
    entry_size: Option<unsafe extern "C" fn(P) -> i64>,
    entry_pathname_utf8: Option<unsafe extern "C" fn(P) -> *const c_char>,
    set_options: Option<unsafe extern "C" fn(P, *const c_char) -> c_int>,
    entry_filetype: unsafe extern "C" fn(P) -> u32,
    entry_symlink: unsafe extern "C" fn(P) -> *const c_char,
}

extern "C" {
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
    fn dlopen(filename: *const c_char, flag: c_int) -> P;
    fn dlsym(handle: P, symbol: *const c_char) -> P;
    fn dlerror() -> *const c_char;
}

const RTLD_NOW: c_int = 2;

fn load_lib() -> Result<P, String> {
    for name in ["libarchive.so.13", "libarchive.so.19", "libarchive.so"] {
        let Ok(c) = CString::new(name) else { continue };
        let h = unsafe { dlopen(c.as_ptr(), RTLD_NOW) };
        if !h.is_null() {
            return Ok(h);
        }
    }
    let msg = unsafe {
        let e = dlerror();
        if e.is_null() {
            "未找到 libarchive".to_string()
        } else {
            CStr::from_ptr(e).to_string_lossy().to_string()
        }
    };
    Err(msg)
}

macro_rules! sym {
    ($h:expr, $name:literal, $ty:ty) => {{
        let c = CString::new($name).unwrap();
        let p = unsafe { dlsym($h, c.as_ptr()) };
        if p.is_null() {
            return Err(format!("libarchive 缺少符号 {}", $name));
        }
        unsafe { std::mem::transmute::<P, $ty>(p) }
    }};
}

fn api() -> Result<&'static Api, String> {
    use std::sync::OnceLock;
    static API: OnceLock<Result<Api, String>> = OnceLock::new();
    static LOCALE: OnceLock<()> = OnceLock::new();
    // libarchive 按当前 locale 转换文件名；C/POSIX 下日文名会转换失败（名字变空）。
    // 进程内固定成 C.UTF-8，保证非 ASCII 名字可用。
    LOCALE.get_or_init(|| unsafe {
        let c = CString::new("C.UTF-8").unwrap();
        setlocale(6 /* LC_ALL */, c.as_ptr());
    });
    let r = API.get_or_init(|| {
        let h = load_lib()?;
        let sym_opt = |name: &str| -> Option<P> {
            let c = CString::new(name).ok()?;
            let p = unsafe { dlsym(h, c.as_ptr()) };
            (!p.is_null()).then_some(p)
        };
        Ok(Api {
            read_new: sym!(h, "archive_read_new", unsafe extern "C" fn() -> P),
            support_filter_all: sym!(
                h,
                "archive_read_support_filter_all",
                unsafe extern "C" fn(P) -> c_int
            ),
            support_format_all: sym!(
                h,
                "archive_read_support_format_all",
                unsafe extern "C" fn(P) -> c_int
            ),
            add_passphrase: sym_opt("archive_read_add_passphrase")
                .map(|p| unsafe { std::mem::transmute::<P, unsafe extern "C" fn(P, *const c_char) -> c_int>(p) }),
            open_filename: sym!(
                h,
                "archive_read_open_filename",
                unsafe extern "C" fn(P, *const c_char, usize) -> c_int
            ),
            next_header: sym!(
                h,
                "archive_read_next_header",
                unsafe extern "C" fn(P, *mut P) -> c_int
            ),
            read_data_block: sym!(
                h,
                "archive_read_data_block",
                unsafe extern "C" fn(P, *mut *const c_void, *mut usize, *mut i64) -> c_int
            ),
            read_free: sym!(h, "archive_read_free", unsafe extern "C" fn(P) -> c_int),
            error_string: sym!(h, "archive_error_string", unsafe extern "C" fn(P) -> *const c_char),
            entry_pathname: sym!(h, "archive_entry_pathname", unsafe extern "C" fn(P) -> *const c_char),
            entry_size: sym_opt("archive_entry_size")
                .map(|p| unsafe { std::mem::transmute::<P, unsafe extern "C" fn(P) -> i64>(p) }),
            entry_pathname_utf8: sym_opt("archive_entry_pathname_utf8")
                .map(|p| unsafe { std::mem::transmute::<P, unsafe extern "C" fn(P) -> *const c_char>(p) }),
            set_options: sym_opt("archive_read_set_options")
                .map(|p| unsafe { std::mem::transmute::<P, unsafe extern "C" fn(P, *const c_char) -> c_int>(p) }),
            entry_filetype: sym!(h, "archive_entry_filetype", unsafe extern "C" fn(P) -> u32),
            entry_symlink: sym!(h, "archive_entry_symlink", unsafe extern "C" fn(P) -> *const c_char),
        })
    });
    match r {
        Ok(a) => Ok(a),
        Err(e) => Err(e.clone()),
    }
}

/// 流式读取一个档案：逐个条目把名字/类型/数据交给回调。
/// 回调返回 `false` 表示后续条目全部跳过（例如"跳过已存在的文件"后不必再解）。
pub struct ExtractedEntry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

/// 遍历档案条目（不解压），用于冲突预判。
pub fn list(archive: &Path) -> Result<Vec<ExtractedEntry>, String> {
    let a = api()?;
    let cf = CString::new(archive.as_os_str().to_string_lossy().as_bytes())
        .map_err(|_| "路径含 NUL".to_string())?;
    unsafe {
        let ar = (a.read_new)();
        if ar.is_null() {
            return Err("libarchive 初始化失败".into());
        }
        (a.support_filter_all)(ar);
        (a.support_format_all)(ar);
        if let Some(set) = a.set_options {
            if let Ok(opt) = CString::new("hdrcharset=UTF-8") {
                set(ar, opt.as_ptr());
            }
        }
        if (a.open_filename)(ar, cf.as_ptr(), 65536) != ARCHIVE_OK {
            let msg = err(a, ar);
            (a.read_free)(ar);
            return Err(msg);
        }
        let mut out = Vec::new();
        loop {
            let mut ep: P = std::ptr::null_mut();
            let rc = (a.next_header)(ar, &mut ep);
            if rc == ARCHIVE_EOF {
                break;
            }
            if ep.is_null() || rc < ARCHIVE_WARN {
                let msg = err(a, ar);
                (a.read_free)(ar);
                return Err(msg);
            }
            let name = entry_name(a, ep);
            let ft = (a.entry_filetype)(ep) & AE_IFMT;
            let size = a
                .entry_size
                .map(|f| f(ep))
                .filter(|v| *v > 0)
                .unwrap_or(0) as u64;
            out.push(ExtractedEntry {
                path: name,
                is_dir: ft == AE_IFDIR,
                size,
            });
        }
        (a.read_free)(ar);
        Ok(out)
    }
}

unsafe fn err(a: &Api, ar: P) -> String {
    let p = (a.error_string)(ar);
    if p.is_null() {
        "libarchive 错误（无详情）".to_string()
    } else {
        CStr::from_ptr(p).to_string_lossy().to_string()
    }
}

unsafe fn entry_name(a: &Api, ep: P) -> String {
    // 优先 UTF-8 接口：非 ASCII（日文/中文）名字在 C locale 下用 pathname 会失败
    let p = match a.entry_pathname_utf8 {
        Some(f) => {
            let q = f(ep);
            if q.is_null() { (a.entry_pathname)(ep) } else { q }
        }
        None => (a.entry_pathname)(ep),
    };
    if p.is_null() {
        String::new()
    } else {
        CStr::from_ptr(p).to_string_lossy().to_string()
    }
}

/// 单个条目的解压结果（用于统计与提示）
#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    pub files: u64,
    pub dirs: u64,
    pub skipped: u64,
    pub bytes: u64,
}

/// 解压时的逐条目决策。调用方决定"这一条写不写、写到哪、冲突怎么办"。
pub enum Action {
    /// 写入这个相对路径（已由调用方算好，含提根后的路径）
    Write(PathBuf),
    /// 跳过这个条目
    Skip,
}

/// 解压：`plan` 收到条目名/是否目录/大小，返回该条目的落盘决定。
///
/// 全程只用 `std::fs` 写我们自己算出来的路径：没有暂存目录、没有搬移、
/// 没有任何删除——冲突怎么处理完全由调用方在 `plan` 里决定。
pub fn extract(
    archive: &Path,
    password: Option<&str>,
    mut plan: impl FnMut(&str, bool) -> Action,
    mut on_bytes: impl FnMut(u64),
) -> Result<Stats, String> {
    let a = api()?;
    let cf = CString::new(archive.as_os_str().to_string_lossy().as_bytes())
        .map_err(|_| "路径含 NUL".to_string())?;
    unsafe {
        let ar = (a.read_new)();
        if ar.is_null() {
            return Err("libarchive 初始化失败".into());
        }
        (a.support_filter_all)(ar);
        (a.support_format_all)(ar);
        if let (Some(add), Some(pw)) = (a.add_passphrase, password) {
            if let Ok(c) = CString::new(pw) {
                add(ar, c.as_ptr());
            }
        }
        if (a.open_filename)(ar, cf.as_ptr(), 65536) != ARCHIVE_OK {
            let msg = err(a, ar);
            (a.read_free)(ar);
            return Err(msg);
        }

        let mut st = Stats::default();
        loop {
            let mut ep: P = std::ptr::null_mut();
            let rc = (a.next_header)(ar, &mut ep);
            if rc == ARCHIVE_EOF {
                break;
            }
            if ep.is_null() || rc < ARCHIVE_WARN {
                let msg = err(a, ar);
                (a.read_free)(ar);
                return Err(msg);
            }
            let name = entry_name(a, ep);
            let ft = (a.entry_filetype)(ep) & AE_IFMT;
            let is_dir = ft == AE_IFDIR;
            match plan(&name, is_dir) {
                Action::Skip => {
                    st.skipped += 1;
                    continue;
                }
                Action::Write(dst) => {
                    if is_dir {
                        let _ = std::fs::create_dir_all(&dst);
                        st.dirs += 1;
                        continue;
                    }
                    if let Some(parent) = dst.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    if ft == AE_IFLNK {
                        let lp = (a.entry_symlink)(ep);
                        if !lp.is_null() {
                            let target = CStr::from_ptr(lp).to_string_lossy().to_string();
                            // 不覆盖已存在的同名项（本产品不做删除）：存在就跳过
                            if !dst.exists() {
                                #[cfg(unix)]
                                {
                                    let _ = std::os::unix::fs::symlink(target, &dst);
                                }
                            }
                            st.files += 1;
                        }
                        continue;
                    }
                    // 普通文件：直接流式写盘（自己控制路径，无需 libarchive 的写盘层）
                    let mut file = std::fs::File::create(&dst)
                        .map_err(|e| format!("写入 {} 失败：{e}", dst.display()))?;
                    let mut buf: *const c_void = std::ptr::null();
                    let mut len: usize = 0;
                    let mut off: i64 = 0;
                    loop {
                        let r = (a.read_data_block)(ar, &mut buf, &mut len, &mut off);
                        if r == ARCHIVE_EOF {
                            break;
                        }
                        if r < ARCHIVE_OK {
                            let msg = err(a, ar);
                            (a.read_free)(ar);
                            return Err(msg);
                        }
                        if len > 0 {
                            use std::io::Write;
                            let slice = std::slice::from_raw_parts(buf as *const u8, len);
                            file.write_all(slice)
                                .map_err(|e| format!("写入 {} 失败：{e}", dst.display()))?;
                            st.bytes += len as u64;
                            on_bytes(len as u64);
                        }
                    }
                    st.files += 1;
                }
            }
        }
        (a.read_free)(ar);
        Ok(st)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn have_lib() -> bool {
        api().is_ok()
    }

    #[test]
    fn lists_a_zip() {
        if !have_lib() {
            eprintln!("跳过：系统没有 libarchive");
            return;
        }
        let dir = std::env::temp_dir().join(format!(
            "lnzip-la-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("a.txt");
        std::fs::write(&src, b"hello").unwrap();
        let zip = dir.join("a.zip");
        let st = std::process::Command::new("7z")
            .args(["a", "-tzip"])
            .arg(&zip)
            .arg(&src)
            .output();
        if st.map(|o| !o.status.success()).unwrap_or(true) {
            eprintln!("跳过：没有 7z");
            return;
        }
        let entries = list(&zip).unwrap();
        assert!(entries.iter().any(|e| e.path.ends_with("a.txt")));
    }
}
