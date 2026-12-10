//! `7z` 子进程封装：argv 组装 / `-slt` 解析 / 进度流解析 / 退出码映射。
//!
//! 设计要点（均已实测确认，见 .artifacts/core-seven/probe.md）：
//! * 必须 `LC_ALL=C`，否则 zh_CN 下 `-slt` 键名会被本地化，解析器失效。
//! * `-bsp1` 的进度写到 **stdout**，分隔符是 `\r` / `\b` / `\n` 三种混用，
//!   因此解码必须在控制字符处切 token，而不是按行读。
//! * 无密码的加密头归档会阻塞在 stdin 读口令；一律 `stdin(Stdio::null())`
//!   并显式传 `-p<pass>`，失败时靠退出码 2 + "Wrong password" 识别。

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;

use crate::model::{ArchiveInfo, Entry, Listing};

#[derive(Debug)]
pub enum SevenError {
    NotFound,
    Io(std::io::Error),
    Failed { code: i32, log: String },
}

impl std::fmt::Display for SevenError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SevenError::NotFound => write!(f, "未找到 7z 可执行文件"),
            SevenError::Io(e) => write!(f, "7z 调用失败: {e}"),
            SevenError::Failed { code, log } => {
                // 保留完整日志：调用方（密码识别、错误框）需要看到 "Wrong password" 等关键字
                let body: Vec<&str> = log
                    .lines()
                    .map(|l| l.trim())
                    .filter(|l| !l.is_empty() && !l.starts_with("7-Zip ") && !l.contains("locale="))
                    .collect();
                write!(f, "7z 退出码 {code}: {}", body.join(" | "))
            }
        }
    }
}

impl std::error::Error for SevenError {}

impl From<std::io::Error> for SevenError {
    fn from(e: std::io::Error) -> Self {
        SevenError::Io(e)
    }
}

/// 进度流事件。
#[derive(Clone, Debug)]
pub enum Event {
    /// 总体百分比 0..=100
    Percent(u32),
    /// `-bb1` 打开时的当前条目名
    Item(String),
    /// 需要展示在进度框里的日志行
    Log(String),
}

#[derive(Clone, Debug)]
pub struct SevenZip {
    pub exe: PathBuf,
    pub version: String,
}

impl SevenZip {
    /// 在 PATH 上依次找 7zz / 7z / 7za。
    pub fn locate() -> Option<SevenZip> {
        let out = Command::new("sh")
            .arg("-c")
            .arg("command -v 7zz 2>/dev/null || command -v 7z 2>/dev/null || command -v 7za 2>/dev/null")
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let path = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if path.is_empty() {
            return None;
        }
        let exe = PathBuf::from(path);
        let version = Command::new(&exe)
            .stdin(Stdio::null())
            .output()
            .map(|o| {
                let text = String::from_utf8_lossy(&o.stdout).to_string();
                text.lines()
                    .find(|l| l.contains("7-Zip") || l.contains("p7zip"))
                    .unwrap_or("7-Zip")
                    .trim()
                    // "7-Zip 26.02 (x64) : Copyright (c) … : 2026-06-25" → 只留前半段
                    .split(" : ")
                    .next()
                    .unwrap_or("7-Zip")
                    .trim()
                    .to_string()
            })
            .unwrap_or_else(|_| "7-Zip".into());
        Some(SevenZip { exe, version })
    }

    /// 官方 SFX 模块路径（不存在则返回 None）。
    pub fn sfx_module(&self) -> Option<PathBuf> {
        for c in ["/usr/lib/7zip/7zCon.sfx", "/usr/lib/p7zip/7zCon.sfx"] {
            let p = PathBuf::from(c);
            if p.exists() {
                return Some(p);
            }
        }
        None
    }

    fn base_cmd(&self, args: &[String]) -> Command {
        let mut cmd = Command::new(&self.exe);
        cmd.args(args)
            .env("LC_ALL", "C")
            .env("LANG", "C")
            .stdin(Stdio::null());
        cmd
    }

    /// 一次性执行、整段收集输出（列举用）。
    pub fn run_capture(&self, args: &[String]) -> Result<(i32, String, String), SevenError> {
        log_argv(&self.exe, args, None);
        let out = self.base_cmd(args).output()?;
        Ok((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }

    /// 流式执行：解析 stdout 上的进度 token，返回退出码。
    pub fn run_stream<F>(
        &self,
        args: &[String],
        cancel: &Arc<AtomicBool>,
        cb: F,
    ) -> Result<i32, SevenError>
    where
        F: FnMut(Event),
    {
        self.run_stream_in(args, None, cancel, cb)
    }

    /// 带工作目录的流式执行（归档内条目名相对于工作目录）
    pub fn run_stream_in<F>(
        &self,
        args: &[String],
        work_dir: Option<&Path>,
        cancel: &Arc<AtomicBool>,
        mut cb: F,
    ) -> Result<i32, SevenError>
    where
        F: FnMut(Event),
    {
        log_argv(&self.exe, args, work_dir);
        let mut cmd = self.base_cmd(args);
        if let Some(d) = work_dir {
            cmd.current_dir(d);
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = cmd.spawn()?;
        let stderr = child.stderr.take().expect("stderr piped");
        let err_handle = thread::spawn(move || {
            let mut s = String::new();
            let _ = BufReader::new(stderr).read_to_string(&mut s);
            s
        });

        let mut stdout = child.stdout.take().expect("stdout piped");
        let mut buf: Vec<u8> = Vec::new();
        let mut chunk = [0u8; 8192];
        let mut killed = false;
        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = child.kill();
                killed = true;
                break;
            }
            match stdout.read(&mut chunk) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&chunk[..n]);
                    drain_tokens(&mut buf, false, &mut cb);
                }
                Err(_) => break,
            }
        }
        let status = child.wait()?;
        drain_tokens(&mut buf, true, &mut cb);
        let log = err_handle.join().unwrap_or_default();
        for line in log.lines() {
            let l = line.trim();
            if l.is_empty() {
                continue;
            }
            if l.contains("ERROR") || l.contains("Error") || l.contains("WARNING") || l.contains("Wrong password") {
                cb(Event::Log(l.to_string()));
            }
        }
        let code = status.code().unwrap_or(if killed { 255 } else { -1 });
        Ok(code)
    }

    // -- 高层操作 ---------------------------------------------------------

    /// `7z l -slt` → Listing
    pub fn list(&self, archive: &Path, password: Option<&str>) -> Result<Listing, SevenError> {
        let mut args = vec!["l".to_string(), "-slt".to_string(), pw_arg(password), "--".to_string()];
        args.push(path_arg(archive));
        let (code, stdout, stderr) = self.run_capture(&args)?;
        let parsed = parse_slt(&stdout);
        if code != 0 {
            // stdout 与 stderr 合并，避免丢失 "Cannot open encrypted archive. Wrong password?"
            return Err(SevenError::Failed {
                code,
                log: format!("{stdout}\n{stderr}"),
            });
        }
        Ok(parsed)
    }

    pub fn test(
        &self,
        archive: &Path,
        password: Option<&str>,
        cancel: &Arc<AtomicBool>,
        cb: impl FnMut(Event),
    ) -> Result<i32, SevenError> {
        let args = vec![
            "t".to_string(),
            pw_arg(password),
            "-bsp1".into(),
            "-bb1".into(),
            "-bso1".into(),
            "-bse1".into(),
            "--".into(),
            path_arg(archive),
        ];
        self.run_stream(&args, cancel, cb)
    }

    pub fn extract(
        &self,
        archive: &Path,
        dest: &Path,
        names: &[String],
        opts: &ExtractOptions,
        cancel: &Arc<AtomicBool>,
        cb: impl FnMut(Event),
    ) -> Result<i32, SevenError> {
        let args = extract_args(archive, dest, names, opts);
        self.run_stream(&args, cancel, cb)
    }

    pub fn add(
        &self,
        archive: &Path,
        sources: &[PathBuf],
        opts: &AddOptions,
        cancel: &Arc<AtomicBool>,
        cb: impl FnMut(Event),
    ) -> Result<i32, SevenError> {
        let (args, work) = add_args(archive, sources, opts);
        self.run_stream_in(&args, work.as_deref(), cancel, cb)
    }

    pub fn delete(
        &self,
        archive: &Path,
        names: &[String],
        password: Option<&str>,
        cancel: &Arc<AtomicBool>,
        cb: impl FnMut(Event),
    ) -> Result<i32, SevenError> {
        // 同 `a`：空的 `-p` 会让 7z 转为交互式口令输入，必须省略
        let mut args: Vec<String> = vec!["d".to_string()];
        if let Some(pw) = password {
            if !pw.is_empty() {
                args.push(format!("-p{pw}"));
            }
        }
        args.push("-bsp1".into());
        args.push("-bso0".into());
        args.push("-bse1".into());
        args.push("-y".into());
        args.push("--".into());
        args.push(path_arg(archive));
        args.extend(names.iter().cloned());
        self.run_stream(&args, cancel, cb)
    }

    /// `7z a -so` 不计实际写盘时无法得到压缩率，因此「估计」走临时文件实测。
    pub fn estimate(
        &self,
        sources: &[PathBuf],
        opts: &AddOptions,
        cancel: &Arc<AtomicBool>,
        cb: impl FnMut(Event),
    ) -> Result<(u64, u64), SevenError> {
        let tmp = crate::safe_fs::estimate_temp();
        let _ = crate::safe_fs::remove_own_temp(&tmp);
        let code = self.add(&tmp, sources, opts, cancel, cb)?;
        let packed = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
        let _ = crate::safe_fs::remove_own_temp(&tmp);
        if code > 1 {
            return Err(SevenError::Failed { code, log: "估计失败".into() });
        }
        let mut total = 0u64;
        for s in sources {
            total += dir_size(s);
        }
        Ok((total, packed))
    }
}

// ---------------------------------------------------------------------------
// argv 组装（纯函数，可单测——开关矩阵是踩坑最密集的地方）
// ---------------------------------------------------------------------------

/// 压缩方法 → `-m0` 开关。只有 LZMA/LZMA2 接受 `:d=<字典>`，
/// PPMd/Deflate 带上 `:d=` 会 `E_INVALIDARG`（实测 7z 26.02）。
pub fn method_switch(method: &str, dict: &str) -> Option<String> {
    match method {
        "LZMA2" | "LZMA" => {
            if dict.is_empty() {
                Some(format!("-m0={method}"))
            } else {
                Some(format!("-m0={method}:d={dict}"))
            }
        }
        "PPMd" => Some("-m0=PPMd".to_string()),
        "Deflate" => Some("-m0=Deflate".to_string()),
        _ => None,
    }
}

/// 该格式是否支持 7z 专有开关（`-ms` / `-m0=` / `-mhe`）。
pub fn is_7z_format(fmt: &str) -> bool {
    fmt.eq_ignore_ascii_case("7z")
}

pub fn extract_args(archive: &Path, dest: &Path, names: &[String], opts: &ExtractOptions) -> Vec<String> {
    // 「不保留文件夹结构」用 `e` 命令，而不是 `x -e`（26.02 无此开关）
    let mut args: Vec<String> = vec![if opts.flat { "e" } else { "x" }.to_string()];
    args.push(format!("-o{}", dest.display()));
    args.push("-y".into());
    args.push(pw_arg(opts.password.as_deref()));
    args.push("-bsp1".into());
    args.push("-bb1".into());
    args.push("-bso0".into());
    args.push("-bse1".into());
    if let Some(ao) = opts.overwrite_arg() {
        args.push(ao.to_string());
    }
    args.push("--".into());
    args.push(path_arg(archive));
    args.extend(names.iter().cloned());
    args
}

/// 返回 (argv, 工作目录)。
pub fn add_args(archive: &Path, sources: &[PathBuf], opts: &AddOptions) -> (Vec<String>, Option<PathBuf>) {
    let fmt = opts.format.as_str();
    let mut args: Vec<String> = vec!["a".to_string()];
    args.push(format!("-t{fmt}"));
    args.push(format!("-mx{}", opts.level));
    args.push("-y".into());
    args.push("-bsp1".into());
    args.push("-bb1".into());
    args.push("-bso0".into());
    args.push("-bse1".into());
    // `a` 不允许传空的 `-p`——7z 会切换到交互式口令输入（实测会卡死）
    if let Some(pw) = &opts.password {
        if !pw.is_empty() {
            args.push(format!("-p{pw}"));
            // 文件名加密只有 7z 格式支持
            if opts.encrypt_headers && is_7z_format(fmt) {
                args.push("-mhe=on".into());
            }
        }
    }
    // 7z 专有：固实 / 压缩方法 / 更新方式
    if is_7z_format(fmt) {
        args.push(if opts.solid { "-ms=on".into() } else { "-ms=off".into() });
        // 仅储存（-mx0）时不能再显式给 `-m0=`：显式方法会覆盖 -mx0，档案照样被压缩
        if opts.level > 0 {
            if let Some(m) = method_switch(&opts.method, &opts.dict) {
                args.push(m);
            }
        }
        if opts.update > 0 {
            args.push(UPDATE_SWITCHES[(opts.update as usize).min(UPDATE_SWITCHES.len() - 1)].to_string());
        }
    }
    if let Some(v) = &opts.volume {
        args.push(format!("-v{v}"));
    }
    if let Some(mod_path) = &opts.sfx {
        args.push(format!("-sfx{}", mod_path.display()));
    }
    if opts.store_paths {
        args.push("-spf".into());
    }
    for m in &opts.excludes {
        let m = m.trim();
        if !m.is_empty() {
            args.push(format!("-x!{m}"));
        }
    }
    // 绝不加 `-r`：裸名 + `-r` 会被 7z 当成递归通配，把其它目录下同名子目录一起压进来
    // （实测：源 `want` + `-r` → 连 `sub1/want`、`sub2/deep/want` 都进了档案）。
    // 默认行为已经是「进入被点名的目录并递归」，因此只有「包含子文件夹」关闭时才加 `-r0`。
    if !opts.recurse {
        args.push("-r0".into());
    }
    args.push("--".into());
    args.push(path_arg(archive));

    // 工作目录：显式指定优先，否则取首个源文件父目录。
    // 源 == 工作目录时用 `.`，绝不用绝对路径（7z 会把它当扫描根）。
    let work = opts
        .work_dir
        .clone()
        .or_else(|| sources.first().and_then(|p| p.parent().map(|d| d.to_path_buf())));
    for s in sources {
        args.push(match &work {
            Some(w) if opts.store_paths => path_arg(s),
            Some(w) => relativize(s, w),
            None => path_arg(s),
        });
    }
    (args, work)
}

/// 「更新方式」对应的 7z 更新开关
/// 更新方式：只保留 7z 上语义可验证的两档。
///
/// 实测结论（受控实验，见 `knowledge/discovered/7z-cli.md`）：
/// * WinRAR 的「刷新现有文件」「同步档案内容」无法用 7z 的 `-u…` 忠实实现：
///   目录作实参时 `-uq0` 之类状态位挡不住新增文件入档；
/// * 「添加并更新」必须用 `y2`（更新已改条目），`y1` 只会保留旧条目、文件内容不变。
///
/// 因此只暴露两档真正成立的值。
pub const UPDATE_SWITCHES: [&str; 2] = ["", "-up1q1r2x1y2z1"];

/// 更新方式下拉的文案（与 `UPDATE_SWITCHES` 一一对应）
pub const UPDATE_LABELS: [&str; 2] = ["添加并替换文件", "添加并更新文件"];

/// `LNZIP_DEBUG=1` 时把每次 7z 调用的 argv 与工作目录打到 stderr（动作审计用）。
fn log_argv(exe: &Path, args: &[String], work_dir: Option<&Path>) {
    if std::env::var_os("LNZIP_DEBUG").is_none() {
        return;
    }
    let wd = work_dir.map(|d| d.display().to_string()).unwrap_or_else(|| "-".into());
    eprintln!("[7z] cwd={wd} {} {}", exe.display(), args.join(" "));
}

fn relativize(p: &Path, base: &Path) -> String {
    match p.strip_prefix(base) {
        // 源目录 == 工作目录时用 "."，不能用绝对路径（会被当成扫描根）
        Ok(r) if r.as_os_str().is_empty() => ".".to_string(),
        Ok(r) => {
            let s = r.to_string_lossy().into_owned();
            if s.starts_with('-') {
                format!("./{s}")
            } else {
                s
            }
        }
        // 不在工作目录下：退回绝对路径（调用方应避免）
        _ => path_arg(p),
    }
}

fn dir_size(p: &Path) -> u64 {
    let md = match std::fs::metadata(p) {
        Ok(m) => m,
        Err(_) => return 0,
    };
    if md.is_file() {
        return md.len();
    }
    let mut total = 0;
    if let Ok(rd) = std::fs::read_dir(p) {
        for e in rd.flatten() {
            total += dir_size(&e.path());
        }
    }
    total
}

pub fn path_arg(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn pw_arg(pw: Option<&str>) -> String {
    match pw {
        Some(p) => format!("-p{p}"),
        // 显式空口令：避免 7z 在加密头归档上读 stdin（stdin 已置 null）
        None => "-p".to_string(),
    }
}

#[derive(Clone, Debug)]
pub struct ExtractOptions {
    /// 还原档案内的时间戳与权限（默认 true，与 WinRAR 一致）
    pub restore_meta: bool,
    pub password: Option<String>,
    /// true = 不还原目录结构（7z `-e`）
    pub flat: bool,
    pub overwrite: Overwrite,
    pub open_after: bool,
    pub show_files: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            restore_meta: true,
            password: None,
            flat: false,
            overwrite: Overwrite::Ask,
            open_after: true,
            show_files: true,
        }
    }
}

impl ExtractOptions {
    pub fn overwrite_arg(&self) -> Option<&'static str> {
        match self.overwrite {
            Overwrite::Ask | Overwrite::Overwrite => Some("-aoa"),
            Overwrite::Skip => Some("-aos"),
            Overwrite::Rename => Some("-aou"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Overwrite {
    Ask,
    Overwrite,
    Skip,
    Rename,
}

#[derive(Clone, Debug)]
pub struct AddOptions {
    /// 7z / zip / tar / gz / bz2 / xz
    pub format: String,
    /// 0=仅储存 1=最快 3=较快 5=标准 7=较好 9=最好
    pub level: u32,
    pub method: String,
    pub dict: String,
    pub password: Option<String>,
    pub encrypt_headers: bool,
    pub solid: bool,
    pub volume: Option<String>,
    pub sfx: Option<PathBuf>,
    pub recurse: bool,
    pub store_paths: bool,
    /// 工作目录：源路径按此目录相对化（决定归档内的目录结构）
    pub work_dir: Option<PathBuf>,
    /// 更新方式：0=添加并替换（无开关） 1=添加并更新（`-up1q1r2x1y2z1`）
    /// 其余取值兜底取最后一档（WinRAR 的「刷新/同步」在 7z 上不可忠实实现）
    pub update: u8,
    /// 排除掩码（`-x!<mask>`）
    pub excludes: Vec<String>,
}

impl Default for AddOptions {
    fn default() -> Self {
        Self {
            format: "7z".into(),
            level: 5,
            method: "LZMA2".into(),
            dict: String::new(),
            password: None,
            encrypt_headers: false,
            solid: true,
            volume: None,
            sfx: None,
            recurse: true,
            store_paths: false,
            work_dir: None,
            update: 0,
            excludes: Vec::new(),
        }
    }
}

impl AddOptions {
    pub fn level_label(level: u32) -> &'static str {
        match level {
            0 => "仅储存",
            1 => "最快",
            3 => "较快",
            5 => "标准",
            7 => "较好",
            _ => "最好",
        }
    }
    pub fn level_from_index(i: usize) -> u32 {
        [0, 1, 3, 5, 7, 9][i.min(5)]
    }
    pub fn level_to_index(level: u32) -> usize {
        match level {
            0 => 0,
            1 => 1,
            3 => 2,
            7 => 4,
            9 => 5,
            _ => 3,
        }
    }
}

// ---------------------------------------------------------------------------
// `-slt` 解析
// ---------------------------------------------------------------------------

/// 解析 `7z l -slt` 的完整输出。
pub fn parse_slt(text: &str) -> Listing {
    let mut info = ArchiveInfo::default();
    let mut entries: Vec<Entry> = Vec::new();
    let mut in_entries = false;
    let mut cur: Option<Entry> = None;

    for raw in text.lines() {
        let line = raw.trim_end_matches('\r');
        if line == "----------" {
            in_entries = true;
            continue;
        }
        if line.trim().is_empty() {
            if let Some(e) = cur.take() {
                entries.push(e);
            }
            continue;
        }
        let Some((key, value)) = line.split_once(" = ") else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        if !in_entries {
            match key {
                "Path" => info.path = value.to_string(),
                "Type" => info.kind = value.to_string(),
                "Physical Size" => info.physical_size = value.parse().unwrap_or(0),
                "Headers Size" => info.headers_size = value.parse().unwrap_or(0),
                "Method" => info.method = value.to_string(),
                "Solid" => info.solid = value == "+",
                "Blocks" => info.blocks = value.parse().unwrap_or(0),
                "Encrypted" => info.encrypted = value == "+",
                _ => {}
            }
            continue;
        }
        // 条目块：遇到 Path 视为新条目开始
        if key == "Path" {
            if let Some(e) = cur.take() {
                entries.push(e);
            }
            cur = Some(Entry::default());
        }
        let Some(e) = cur.as_mut() else { continue };
        match key {
            "Path" => e.name = value.to_string(),
            "Size" => e.size = value.parse().unwrap_or(0),
            "Packed Size" => e.packed = value.parse().unwrap_or(0),
            "Modified" => e.modified = value.to_string(),
            "Attributes" => {
                e.attributes = value.to_string();
                e.is_dir = value.starts_with('D') || value.starts_with("16");
            }
            "CRC" => e.crc = value.to_string(),
            "Encrypted" => e.encrypted = value == "+",
            "Method" => e.method = value.to_string(),
            "Block" => e.block = value.to_string(),
            _ => {}
        }
    }
    if let Some(e) = cur.take() {
        entries.push(e);
    }
    Listing { info, entries, warnings: String::new() }
}

// ---------------------------------------------------------------------------
// 进度 token 解析
// ---------------------------------------------------------------------------

/// 从缓冲区里切出以 `\r` `\n` `\b` 分隔的 token 并回调；`flush=true` 时吐出余量。
pub fn drain_tokens<F: FnMut(Event)>(buf: &mut Vec<u8>, flush: bool, cb: &mut F) {
    let mut start = 0usize;
    let mut i = 0usize;
    while i < buf.len() {
        let b = buf[i];
        if b == b'\r' || b == b'\n' || b == 0x08 {
            if i > start {
                emit_token(&buf[start..i], cb);
            }
            start = i + 1;
        }
        i += 1;
    }
    if flush {
        if start < buf.len() {
            emit_token(&buf[start..], cb);
        }
        buf.clear();
    } else if start > 0 {
        buf.drain(..start);
    }
}

fn emit_token<F: FnMut(Event)>(bytes: &[u8], cb: &mut F) {
    let s = String::from_utf8_lossy(bytes);
    let t = s.trim();
    if t.is_empty() {
        return;
    }
    if let Some(p) = parse_percent(t) {
        cb(Event::Percent(p));
        return;
    }
    if let Some(rest) = t.strip_prefix("- ") {
        cb(Event::Item(rest.trim().to_string()));
        return;
    }
    // 口令类错误（"Cannot open encrypted archive. Wrong password?"）会被 `\b` 切成
    // 单独一行、且**落在 stdout**，不带 ERROR 前缀——必须一并收进日志，否则上层
    // 无法把它识别成"需要口令"（实测踩到：解压加密档案只弹一句 ERROR）。
    let low = t.to_lowercase();
    let interesting = low.contains("everything is ok")
        || low.contains("extracting archive")
        || low.contains("creating archive")
        || low.contains("scanning")
        || low.contains("testing archive")
        || low.contains("error")
        || low.contains("warning")
        || low.contains("password")
        || low.contains("encrypted")
        || low.contains("can't open")
        || low.contains("cannot open");
    if interesting {
        cb(Event::Log(t.to_string()));
    }
}

/// 从形如 `  0%`、` 47%`、`0% Scan` 的 token 提取百分比。
pub fn parse_percent(t: &str) -> Option<u32> {
    let idx = t.find('%')?;
    let head = t[..idx].trim();
    if head.is_empty() || head.len() > 3 {
        return None;
    }
    if !head.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    head.parse::<u32>().ok().filter(|v| *v <= 100)
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)] // 测试里逐个字段设值更直观
mod tests {
    use super::*;

    const SAMPLE: &str = "\n7-Zip 26.02 (x64)\n\nListing archive: t.7z\n\n--\nPath = t.7z\nType = 7z\nPhysical Size = 200261\nHeaders Size = 226\nMethod = LZMA2:18\nSolid = +\nBlocks = 1\n\n----------\nPath = src\nSize = 0\nPacked Size = 0\nModified = 2026-12-08 15:42:54.9795778\nAttributes = D drwxrwxr-x\nCRC = \nEncrypted = -\nMethod = \nBlock = \n\nPath = src/a.txt\nSize = 12\nPacked Size = 12\nModified = 2026-12-08 15:42:54.9795778\nAttributes = A -rw-rw-r--\nCRC = 3A7F2B4C\nEncrypted = -\nMethod = LZMA2:18\nBlock = 0\n\n";

    #[test]
    fn slt_parse() {
        let l = parse_slt(SAMPLE);
        assert_eq!(l.info.kind, "7z");
        assert_eq!(l.info.physical_size, 200261);
        assert!(l.info.solid);
        assert_eq!(l.entries.len(), 2);
        assert!(l.entries[0].is_dir);
        assert_eq!(l.entries[1].name, "src/a.txt");
        assert_eq!(l.entries[1].size, 12);
        assert_eq!(l.entries[1].crc, "3A7F2B4C");
    }

    #[test]
    fn percent_parse() {
        assert_eq!(parse_percent("  0%"), Some(0));
        assert_eq!(parse_percent(" 47%"), Some(47));
        assert_eq!(parse_percent("100%"), Some(100));
        assert_eq!(parse_percent("0% Scan"), Some(0));
        assert_eq!(parse_percent("Scan"), None);
        assert_eq!(parse_percent("7-Zip 26.02"), None);
    }

    #[test]
    fn token_split() {
        let mut buf = b"  0% \x08\x08- src/a.txt\r\n 47%".to_vec();
        let mut pcts = Vec::new();
        let mut items = Vec::new();
        drain_tokens(&mut buf, false, &mut |e| match e {
            Event::Percent(p) => pcts.push(p),
            Event::Item(i) => items.push(i),
            Event::Log(_) => {}
        });
        assert_eq!(pcts, vec![0]);
        assert_eq!(items, vec!["src/a.txt".to_string()]);
        assert_eq!(buf, b" 47%");
        drain_tokens(&mut buf, true, &mut |e| {
            if let Event::Percent(p) = e {
                pcts.push(p)
            }
        });
        assert_eq!(pcts, vec![0, 47]);
    }

    // -- argv 组装矩阵（审查发现 4 个阻断项全部落在这张表上） ------------

    fn dashdash_index(args: &[String]) -> usize {
        args.iter().position(|a| a == "--").expect("必须有 -- 分隔符")
    }

    #[test]
    fn argv_switch_order() {
        let mut opts = AddOptions::default();
        opts.work_dir = Some(PathBuf::from("/t/src"));
        let (args, _) = add_args(Path::new("/t/a.7z"), &[PathBuf::from("/t/src")], &opts);
        let i = dashdash_index(&args);
        // `--` 之前只允许开关（以 - 开头），之后只允许档案名与文件实参
        for a in &args[1..i] {
            assert!(a.starts_with('-'), "`--` 之前出现非开关实参: {a} -> {args:?}");
        }
        assert_eq!(args[i + 1], "/t/a.7z");
        assert_eq!(args.last().unwrap(), ".");
    }

    #[test]
    fn argv_zip_has_no_7z_only_switches() {
        let mut opts = AddOptions::default();
        opts.format = "zip".into();
        opts.solid = true;
        opts.dict = "16m".into();
        opts.password = Some("pw".into());
        opts.encrypt_headers = true;
        opts.update = 1;
        let (args, _) = add_args(Path::new("/t/a.zip"), &[PathBuf::from("/t/src")], &opts);
        let joined = args.join(" ");
        for bad in ["-ms=", "-m0=", "-mhe=", "-up"] {
            assert!(!joined.contains(bad), "zip 不该出现 {bad}: {joined}");
        }
        assert!(joined.contains("-ppw"), "缺口令开关: {joined}");
        assert!(joined.contains("-tzip"));
    }

    #[test]
    fn argv_tar_has_no_compression_switches() {
        let mut opts = AddOptions::default();
        opts.format = "tar".into();
        let (args, _) = add_args(Path::new("/t/a.tar"), &[PathBuf::from("/t/src")], &opts);
        let joined = args.join(" ");
        for bad in ["-ms=", "-m0=", "-mhe="] {
            assert!(!joined.contains(bad), "tar 不该出现 {bad}: {joined}");
        }
        assert!(joined.contains("-ttar"));
    }

    #[test]
    fn argv_store_level_has_no_m0() {
        let mut opts = AddOptions::default();
        opts.level = 0; // 仅储存
        let (args, _) = add_args(Path::new("/t/a.7z"), &[PathBuf::from("/t/x")], &opts);
        let joined = args.join(" ");
        assert!(joined.contains("-mx0"), "{joined}");
        assert!(!joined.contains("-m0="), "仅储存不能带 -m0：{joined}");
    }

    #[test]
    fn argv_method_switches() {
        assert_eq!(method_switch("LZMA2", "16m").unwrap(), "-m0=LZMA2:d=16m");
        assert_eq!(method_switch("LZMA", "").unwrap(), "-m0=LZMA");
        assert_eq!(method_switch("PPMd", "16m").unwrap(), "-m0=PPMd");
        assert_eq!(method_switch("Deflate", "64m").unwrap(), "-m0=Deflate");
        assert!(method_switch("Bogus", "1m").is_none());
    }

    #[test]
    fn argv_no_bare_r_switch() {
        // 裸名 + `-r` 会跨目录误收同名子目录；recurse=true 时不加任何 -r
        let opts = AddOptions::default();
        let (args, _) = add_args(Path::new("/t/a.7z"), &[PathBuf::from("/t/want")], &opts);
        assert!(!args.iter().any(|a| a == "-r"), "不该出现 -r: {args:?}");
        assert!(!args.iter().any(|a| a == "-r0"), "默认不该出现 -r0: {args:?}");

        let mut opts2 = AddOptions::default();
        opts2.recurse = false;
        let (args2, _) = add_args(Path::new("/t/a.7z"), &[PathBuf::from("/t/want")], &opts2);
        assert!(args2.iter().any(|a| a == "-r0"), "关闭递归时应加 -r0: {args2:?}");
    }

    #[test]
    fn argv_update_switches_are_legal() {
        // 合法位（实测 7z 26.02）：p,q ∈ {0,1,3}；r ∈ {0,2,3}；x,y,z ∈ {0,1,2,3}
        for sw in UPDATE_SWITCHES.iter().filter(|s| !s.is_empty()) {
            let body: Vec<char> = sw.trim_start_matches("-u").chars().collect();
            assert_eq!(body.len(), 12, "开关形状不对: {sw}");
            for pair in body.chunks(2) {
                let letter = pair[0];
                let state = pair[1].to_digit(10).unwrap_or_else(|| panic!("状态必须是数字: {sw}"));
                let legal = match letter {
                    'p' | 'q' => matches!(state, 0 | 1 | 3),
                    'r' => matches!(state, 0 | 2 | 3),
                    'x' | 'y' | 'z' => state <= 3,
                    _ => panic!("非法字母 {letter}: {sw}"),
                };
                assert!(legal, "非法状态位 {letter}{state}: {sw}");
            }
        }
    }

    #[test]
    fn argv_flat_extract_uses_e_command() {
        let mut opts = ExtractOptions::default();
        opts.flat = true;
        let args = extract_args(Path::new("/t/a.7z"), Path::new("/tmp/out"), &["src/a.txt".into()], &opts);
        assert_eq!(args[0], "e", "扁平化解压必须用 e 命令");
        assert!(!args.iter().any(|a| a == "-e"), "26.02 没有 -e 开关");
        let i = dashdash_index(&args);
        assert!(args[i + 1].ends_with("a.7z"));
        assert_eq!(args[i + 2], "src/a.txt");

        opts.flat = false;
        let args2 = extract_args(Path::new("/t/a.7z"), Path::new("/tmp/out"), &[], &opts);
        assert_eq!(args2[0], "x");
    }

    #[test]
    fn argv_excludes_and_spf() {
        let mut opts = AddOptions::default();
        opts.excludes = vec!["*.tmp".into(), " *.log ".into(), "".into()];
        opts.store_paths = true;
        let (args, _) = add_args(Path::new("/t/a.7z"), &[PathBuf::from("/t/src/a.txt")], &opts);
        let joined = args.join(" ");
        assert!(joined.contains("-x!*.tmp"), "{joined}");
        assert!(joined.contains("-x!*.log"), "{joined}");
        assert!(!joined.contains("-x! "), "空掩码不该出现: {joined}");
        assert!(joined.contains("-spf"), "{joined}");
        // store_paths 时源路径保持绝对
        assert!(args.contains(&"/t/src/a.txt".to_string()), "{joined}");
    }

    /// 行为级回归：必须真的能更新档内已改文件（不只是开关合法）。
    /// 机器上没有 7z 时跳过。
    #[test]
    fn update_mode_really_updates() {
        let Some(seven) = SevenZip::locate() else {
            eprintln!("skip: no 7z");
            return;
        };
        let dir = std::env::temp_dir().join(format!("lnzip-upd-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("want")).unwrap();
        std::fs::write(dir.join("want/a.txt"), "AAA\n").unwrap();
        let archive = dir.join("u.7z");
        let cancel = Arc::new(AtomicBool::new(false));

        let mut opts = AddOptions::default();
        opts.work_dir = Some(dir.clone());
        seven
            .add(&archive, &[dir.join("want")], &opts, &cancel, |_| {})
            .unwrap();

        // 同尺寸改内容 + 新增文件
        std::fs::write(dir.join("want/a.txt"), "BBB\n").unwrap();
        std::fs::write(dir.join("want/c.txt"), "NEW\n").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        opts.update = 1;
        let code = seven
            .add(&archive, &[dir.join("want")], &opts, &cancel, |_| {})
            .unwrap();
        assert_eq!(code, 0);

        let listing = seven.list(&archive, None).unwrap();
        let names: Vec<&str> = listing.entries.iter().map(|e| e.name.as_str()).collect();
        assert!(names.iter().any(|n| n.ends_with("c.txt")), "新文件应入档: {names:?}");

        // 解出来验证内容确实被更新
        let out = dir.join("out");
        // flat=true 走 `e` 命令，直接落到 out/a.txt
        let eopts = ExtractOptions { overwrite: Overwrite::Overwrite, flat: true, ..Default::default() };
        let code = seven
            .extract(&archive, &out, &["want/a.txt".to_string()], &eopts, &cancel, |_| {})
            .unwrap();
        assert_eq!(code, 0);
        let text = std::fs::read_to_string(out.join("a.txt")).unwrap_or_default();
        assert_eq!(text.trim(), "BBB", "「添加并更新」必须更新已改文件内容");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn password_line_is_logged() {
        // 真实输出形态：`\b` 分隔，"ERROR: <档案>" 与 "Cannot open encrypted archive. Wrong password?"
        let mut buf = b"  0M Scan /tmp/a.7z\x08\x08ERROR: /tmp/a.7z\r\nCannot open encrypted archive. Wrong password?\n".to_vec();
        let mut logs: Vec<String> = Vec::new();
        drain_tokens(&mut buf, true, &mut |e| {
            if let Event::Log(l) = e {
                logs.push(l);
            }
        });
        let joined = logs.join(" | ").to_lowercase();
        assert!(joined.contains("wrong password"), "日志里必须有口令行: {logs:?}");
        assert!(looks_like_password(&joined));
    }

    /// 与 app 层同口径的判定（这里只做字符串级校验）
    fn looks_like_password(s: &str) -> bool {
        s.contains("wrong password") || s.contains("cannot open encrypted archive")
    }
}
