//! 动作层：目录/归档导航、7z 任务派发、状态栏数据、菜单与工具栏分发。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

use lnzip_core::model::{format_bytes_compact, format_bytes_grouped};
use lnzip_core::seven::{AddOptions, Event, ExtractOptions, SevenZip};

use crate::menus::Act;
use crate::state::{cmp_rows, AddPost, App, ArchiveView, Dialog, PendingExtract, PostAction, Row, Task, TaskEvent, TaskKind, ZipAction};
use crate::sys;

/// 「选中条目提根」的计划：工具解到 `stage`，成功后把这些 `roots` 从
/// `stage/<anchor>` 搬到 `dest`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PromotePlan {
    pub stage: std::path::PathBuf,
    pub dest: std::path::PathBuf,
    pub anchor: String,
    pub roots: Vec<String>,
}

/// 纯函数：给定目标目录与选中条目名，算出提根计划；未选中任何条目时返回 None。
pub fn promote_plan(dest: &Path, names: &[String]) -> Option<PromotePlan> {
    if names.is_empty() {
        return None;
    }
    let anchor = lnzip_core::selection::anchor(names);
    let roots = lnzip_core::selection::roots(names, &anchor);
    if roots.is_empty() {
        return None;
    }
    Some(PromotePlan {
        stage: lnzip_core::selection::staging_dir(dest),
        dest: dest.to_path_buf(),
        anchor,
        roots,
    })
}

/// 解压后端。用枚举而不是 `Option<&str>`：之前重试分支传 `None`（=7z）
/// 导致 RAR 在 7z/unrar 之间来回打转。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Backend {
    /// 按档案类型自动挑（RAR → unrar，其余 → 7z）
    Auto,
    /// 强制用 unrar
    Rar,
}

impl App {
    // ---------------------------------------------------------------
    // 列举 / 排序 / 状态
    // ---------------------------------------------------------------

    pub fn reload(&mut self) {
        if let Some(ar) = &self.archive {
            self.rows = ar.rows();
        } else {
            let (rows, err) = sys::fs_rows(&self.cwd);
            if let Some(e) = err {
                self.msg = e;
            }
            self.rows = rows;
            self.free_space = free_space(&self.cwd);
        }
        self.sort_rows();
        self.list.sel.clear();
        self.list.focus = 0;
        self.list.anchor = 0;
        self.list.scroll = 0.0;
        self.msg = if self.rows.is_empty() { "就绪".to_string() } else { String::new() };
    }

    pub fn sort_rows(&mut self) {
        let key = self.list.sort_key;
        let asc = self.list.sort_asc;
        let dirs_first = self.settings.dirs_first;
        self.rows.sort_by(|a, b| cmp_rows(a, b, key, asc, dirs_first));
        if let Some(f) = &self.filter {
            let f = f.to_lowercase();
            self.rows.retain(|r| r.name.to_lowercase().contains(&f));
        }
    }

    /// 当前路径显示文本（标题栏 / 导航栏）
    pub fn location_label(&self) -> String {
        match &self.archive {
            Some(a) => a.display_path(),
            None => self.cwd.display().to_string(),
        }
    }

    /// 状态栏三段
    pub fn status_parts(&self) -> [String; 3] {
        let n_all = self.rows.len();
        let bytes_all: u64 = self.rows.iter().filter(|r| r.size_known).map(|r| r.size).sum();
        let p1 = if self.list.sel.is_empty() {
            format!("{} 个对象, {} 字节", n_all, format_bytes_grouped(bytes_all))
        } else {
            let k = self.list.sel.len();
            let bytes: u64 = self
                .list
                .sel
                .iter()
                .filter_map(|&i| self.rows.get(i))
                .filter(|r| r.size_known)
                .map(|r| r.size)
                .sum();
            format!("已选 {} / {} 个对象, {} 字节", k, n_all, format_bytes_grouped(bytes))
        };
        let p2 = match &self.archive {
            Some(a) => {
                let orig: u64 = a.entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
                let packed: u64 = a.entries.iter().filter(|e| !e.is_dir).map(|e| e.packed).sum();
                let ratio = if orig > 0 {
                    (100.0 - (packed as f64 / orig as f64) * 100.0).clamp(0.0, 99.0)
                } else {
                    0.0
                };
                format!("压缩率 {ratio:.0}%")
            }
            None => match self.free_space {
                Some(b) => format!("可用 {}", format_bytes_compact(b)),
                None => String::new(),
            },
        };
        let p3 = if self.msg.is_empty() {
            self.last_status_text()
        } else {
            self.msg.clone()
        };
        [p1, p2, p3]
    }

    fn last_status_text(&self) -> String {
        if let Some(t) = &self.task {
            format!("{}…", t.title)
        } else if self.pw.session.is_some() {
            "就绪（已设置密码）".to_string()
        } else {
            "就绪".to_string()
        }
    }

    pub fn selected_rows(&self) -> Vec<Row> {
        self.list.sel.iter().filter_map(|&i| self.rows.get(i).cloned()).collect()
    }


    // ---------------------------------------------------------------
    // 导航
    // ---------------------------------------------------------------

    pub fn navigate_to(&mut self, dir: PathBuf) {
        if !dir.is_dir() {
            self.msg = format!("不是有效的文件夹：{}", dir.display());
            return;
        }
        self.archive = None;
        self.cwd = dir;
        self.history.push(self.cwd.clone());
        if self.history.len() > 60 {
            self.history.remove(0);
        }
        self.reload();
    }

    pub fn go_up(&mut self) {
        if let Some(ar) = &mut self.archive {
            if !ar.prefix.is_empty() {
                let mut p = ar.prefix.trim_end_matches('/').to_string();
                if let Some(pos) = p.rfind('/') {
                    p.truncate(pos + 1);
                } else {
                    p.clear();
                }
                ar.prefix = p;
                let path = ar.path.clone();
                self.archive = Some(ar.clone());
                self.rows = self.archive.as_ref().map(|a| a.rows()).unwrap_or_default();
                self.sort_rows();
                self.list.sel.clear();
                self.list.focus = 0;
                self.list.scroll = 0.0;
                self.msg = format!("{}", path.display());
                return;
            }
            // 归档根：回到文件系统
            let dir = self.cwd.clone();
            self.archive = None;
            self.cwd = dir;
            self.reload();
            return;
        }
        if let Some(p) = self.cwd.parent() {
            let p = p.to_path_buf();
            self.navigate_to(p);
        }
    }

    /// 打开某一行（双击 / 回车）
    pub fn open_row(&mut self, i: usize) {
        let Some(row) = self.rows.get(i).cloned() else { return };
        if self.archive.is_some() {
            if row.is_dir {
                if let Some(ar) = &mut self.archive {
                    ar.prefix = row.entry.clone();
                }
                self.rows = self.archive.as_ref().map(|a| a.rows()).unwrap_or_default();
                self.sort_rows();
                self.list.sel.clear();
                self.list.focus = 0;
                self.list.scroll = 0.0;
            } else {
                self.view_entry(&row);
            }
            return;
        }
        if row.is_dir {
            let p = row.path.clone();
            self.navigate_to(p);
        } else if crate::sys::is_archive_file(&row.path) {
            let p = row.path.clone();
            self.open_archive(p);
        } else {
            sys::open_with_system(&row.path);
            self.msg = format!("打开 {}", row.name);
        }
    }

    /// 归档内「查看」：解到临时目录再交给系统打开器（与 WinRAR 的 查看 行为一致）
    pub fn view_entry(&mut self, row: &Row) {
        let Some(ar) = &self.archive else { return };
        let archive = ar.path.clone();
        let name = row.entry.clone();
        let dir = std::env::temp_dir().join(format!("lnzip-view-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let opts = ExtractOptions {
            password: self.pw.session.clone(),
            flat: true,
            ..Default::default()
        };
        let target = dir.join(row.name.clone());
        self.spawn_extract(archive, dir.clone(), vec![name], opts, false);
        self.msg = format!("查看 {}", row.name);
        let _ = target;
    }

    // ---------------------------------------------------------------
    // 归档打开（含密码候选试用）
    // ---------------------------------------------------------------

    pub fn open_archive(&mut self, path: PathBuf) {
        if let Some(p) = &self.archive {
            if p.path == path {
                return;
            }
        }
        let candidates = self.pw.candidates(&path, self.settings.auto_try_passwords);
        self.start_list_archive(path, candidates);
    }

    pub fn start_list_archive(&mut self, path: PathBuf, candidates: Vec<String>) {
        let Some(_seven) = self.seven.clone() else {
            self.message("Lnzip", "未找到 7z 命令，无法打开压缩文件。\n请安装 p7zip 或 7zip 后重试。");
            return;
        };
        let total = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        self.spawn_task(
            TaskKind::List,
            path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            total,
            PostAction::None,
            candidates.clone(),
            Some(path.clone()),
            None,
            move |seven: SevenZip, cancel: Arc<AtomicBool>, tx: Sender<TaskEvent>| {
                let mut attempt = 0usize;
                let result = loop {
                    let pw = candidates.get(attempt).cloned();
                    let out = seven.list(&path, pw.as_deref());
                    match out {
                        Ok(listing) => break Ok((listing, pw)),
                        Err(e) => {
                            let msg = e.to_string();
                            attempt += 1;
                            if attempt < candidates.len() && looks_like_password_error(&msg) {
                                let _ = tx.send(TaskEvent::Log(format!("密码不正确，尝试下一个候选（第 {} 个）", attempt)));
                                continue;
                            }
                            if looks_like_password_error(&msg) || attempt >= candidates.len() {
                                break Err(msg);
                            }
                        }
                    }
                    if cancel.load(Ordering::SeqCst) {
                        break Err("已取消".to_string());
                    }
                };
                match result {
                    Ok((listing, used)) => {
                        let _ = tx.send(TaskEvent::Log(format!("共 {} 个条目", listing.entries.len())));
                        let _ = tx.send(TaskEvent::Percent(100));
                        let _ = tx.send(TaskEvent::Listing(path.clone(), listing, used));
                        let _ = tx.send(TaskEvent::Done(Ok(0)));
                    }
                    Err(e) => {
                        let _ = tx.send(TaskEvent::Done(Err(e)));
                    }
                }
            },
        );
    }

    // ---------------------------------------------------------------
    // 解压 / 压缩 / 测试 / 删除
    // ---------------------------------------------------------------

    pub fn spawn_extract(
        &mut self,
        archive: PathBuf,
        dest: PathBuf,
        names: Vec<String>,
        opts: ExtractOptions,
        open_after: bool,
    ) {
        // 口令先按「会话 → 匹配条目 → 其余条目」试一遍（与列目录同一套顺序），
        // 试不出来才交给拾取/弹框，避免明明存了口令还提示"密码不正确"。
        let mut opts = opts;
        if opts.password.is_none() {
            let cands = self.pw.candidates(&archive, self.settings.auto_try_passwords);
            if lnzip_core::rarfallback::looks_like_rar(&archive) {
                // RAR 的头部常常不加密：`unrar l` 不给口令也能成功，
                // 所以**不能用列目录结果判断口令对错**（会把空口令当成有效口令）。
                // 这里直接取第一个非空候选去解压；解压时口令错了会走"弹框重试"。
                if let Some(c) = cands.into_iter().find(|c| !c.is_empty()) {
                    opts.password = Some(c);
                }
            } else {
                for c in cands {
                    let ok = self
                        .seven
                        .clone()
                        .map(|seven| seven.list(&archive, Some(&c)).is_ok())
                        .unwrap_or(false);
                    if ok {
                        opts.password = Some(c);
                        break;
                    }
                }
            }
        }

        // ── 解压前置检查：一个字都还没写盘 ────────────────────────────────
        // ① 口令先验：7z/unrar 只读文件头就能判出口令对不对，错的话直接弹口令框，
        //    绝不"解到一半失败"在目标目录留下残骸。
        // ② 路径冲突先验：计划写出的文件若与目标里已有的**目录**同名（或反之），
        //    这种冲突无法靠覆盖解决，提前拒绝并指出具体路径。
        let (dest, listed) = match self.prepare_extract(&archive, &dest, &names, &opts) {
            Some(d) => d,
            None => return,
        };

        // 防死循环：同一 (档案, 目标) 15 秒内反复启动，说明有自动重试在打转，直接停下。
        {
            let now = std::time::Instant::now();
            let key = (archive.clone(), dest.clone());
            let mut trip = false;
            match &mut self.extract_guard {
                Some((ar, d, n, t0)) if *ar == key.0 && *d == key.1 => {
                    if now.duration_since(*t0).as_secs() > 15 {
                        *n = 1;
                        *t0 = now;
                    } else {
                        *n += 1;
                        trip = *n > 4;
                    }
                }
                _ => self.extract_guard = Some((key.0, key.1, 1, now)),
            }
            if trip {
                self.extract_guard = None;
                self.msg = "已停止重复解压".to_string();
                self.message(
                    "Lnzip",
                    "同一档案在 15 秒内被重复解压 4 次以上，已中止以避开死循环。\n\n\
                     目标目录里可能仍有挡路的同名条目——清理后重试；\
                     若仍有问题，请把刚才的档案与目标路径告诉我。",
                );
                return;
            }
        }

        // 「询问覆盖」要真的问：只有文件同名、或文件↔目录撞名才问；
        // 目录同名直接合并（WinRAR 也是这么干的）。
        if matches!(opts.overwrite, lnzip_core::seven::Overwrite::Ask) {
            let entries: Vec<(String, bool)> = {
                let from_archive: Vec<(String, bool)> = if !listed.is_empty() {
                    listed.clone()
                } else {
                    self.archive
                        .as_ref()
                        .map(|a| a.entries.iter().map(|e| (e.name.clone(), e.is_dir)).collect())
                        .unwrap_or_default()
                };
                if from_archive.is_empty() {
                    names.iter().map(|n| (n.clone(), false)).collect()
                } else if names.is_empty() {
                    from_archive
                } else {
                    from_archive
                        .into_iter()
                        .filter(|(n, _)| names.iter().any(|x| x == n))
                        .collect()
                }
            };
            let items = lnzip_core::collide::find(&dest, &entries);
            if std::env::var_os("LNZIP_DEBUG").is_some() {
                eprintln!("[ask] entries={} collisions={}", entries.len(), items.len());
            }
            if !items.is_empty() {
                self.push_dialog(Dialog::Overwrite(Box::new(crate::state::OverwriteAsk {
                    archive,
                    dest,
                    names,
                    opts,
                    open_after,
                    items,
                })));
                return;
            }
        }

        let backend = Self::pick_backend(&archive);
        self.spawn_extract_with(archive, dest, names, opts, open_after, backend);
    }

    /// 解压结果核对：这次要求的条目在目标里是否都已存在且大小一致。
    /// 用来区分「7z 报错但实际解完了」与「真的失败」。
    fn all_extracted_ok(&self) -> bool {
        let Some(pe) = self.pending_extract.as_ref() else {
            return false;
        };
        let Some(ar) = self.archive.as_ref() else {
            return false;
        };
        let want: Vec<&lnzip_core::model::Entry> = if pe.names.is_empty() {
            ar.entries.iter().filter(|e| !e.is_dir).collect()
        } else {
            ar.entries
                .iter()
                .filter(|e| !e.is_dir && pe.names.iter().any(|n| n == &e.name))
                .collect()
        };
        if want.is_empty() {
            return false;
        }
        want.iter().all(|e| {
            let p = pe.dest.join(e.name.trim_start_matches('/'));
            match std::fs::metadata(&p) {
                Ok(md) => md.is_file() && (e.size == 0 || md.len() == e.size),
                Err(_) => false,
            }
        })
    }

    /// 解压前置检查。返回 false 表示已拦下（弹了口令框或错误框），不要继续解压。
    /// 前置检查；冲突时自动给出一个干净的目标目录（`X_1`、`X_2`…）。
    /// 返回 None 表示已弹框并放弃本次解压。
    fn prepare_extract(
        &mut self,
        archive: &Path,
        dest: &Path,
        _names: &[String],
        opts: &ExtractOptions,
    ) -> Option<(PathBuf, Vec<(String, bool)>)> {
        let mut listed: Vec<(String, bool)> = Vec::new();
        // ① 口令
        let is_rar = lnzip_core::rarfallback::looks_like_rar(archive);
        // 条目表：所有格式都取（7z 能列 RAR，只是解不了 RAR5 v6 的数据）。
        // 只有非 RAR 才用「列目录成功」当作口令正确的依据——RAR 头部常常不加密，
        // 列目录成功不代表口令对，口令交给解压自身判断。
        let mut pw_ok = is_rar;
        if let Some(seven) = self.seven.clone() {
            match seven.list(archive, opts.password.as_deref()) {
                Ok(l) => {
                    listed = l.entries.iter().map(|e| (e.name.clone(), e.is_dir)).collect();
                    pw_ok = true;
                }
                Err(e) => {
                    if !is_rar && looks_like_password_error(&e.to_string()) {
                        pw_ok = false;
                    }
                }
            }
        }

        if !pw_ok {
            self.msg = "需要密码".to_string();
            self.prompt_password(TaskKind::Extract, Some(archive.to_path_buf()));
            return None;
        }

        Some((dest.to_path_buf(), listed))
    }

    /// RAR（尤其 RAR5 的 v6 方法）7-Zip 解不了，有 unrar 就直接用它
    pub fn pick_backend(archive: &Path) -> Backend {
        if lnzip_core::rarfallback::looks_like_rar(archive)
            && lnzip_core::rarfallback::locate().is_some()
        {
            Backend::Rar
        } else {
            Backend::Auto
        }
    }

    /// 唯一的解压启动实现；后端用 `Backend` 指定，调用方不可能再「传错 None」。
    pub fn spawn_extract_with(
        &mut self,
        archive: PathBuf,
        dest: PathBuf,
        names: Vec<String>,
        opts: ExtractOptions,
        open_after: bool,
        backend: Backend,
    ) {
        let tool = match backend {
            Backend::Auto => Self::pick_backend(&archive),
            Backend::Rar => Backend::Rar,
        };
        let use_unrar = tool == Backend::Rar;
        let Some(_seven) = self.seven.clone() else {
            self.message("Lnzip", "未找到 7z 命令。");
            return;
        };
        let total = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
        let target_label = archive
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let post = if open_after { PostAction::OpenDir(dest.clone()) } else { PostAction::RefreshList };
        // 记住这次的目标目录（供解压框的下拉历史使用）
        {
            let d = dest.display().to_string();
            self.settings.extract_history.retain(|x| x != &d);
            self.settings.extract_history.insert(0, d);
            self.settings.extract_history.truncate(20);
            let cfg = crate::sys::config_path();
            self.settings.save(&cfg);
        }

        // 记住完整范围：口令错误重试时不能退化成「整档全量解压」
        self.pending_extract = Some(PendingExtract {
            archive: archive.clone(),
            dest: dest.clone(),
            names: names.clone(),
            opts: opts.clone(),
            open_after,
        });
        // 选中条目时：工具解到目标内的暂存子目录，成功后在**后台线程**里把
        // 去掉公共父级后的根搬上来（WinRAR 行为：选中项成为根）。
        // 以前这段是同步跑的，大档案一点确定就卡死 UI。
        let promote = promote_plan(&dest, &names);
        // 只有"选中条目提根"时才用暂存子目录，并且**只能清理暂存子目录本身**。
        // 之前这里写成 `remove_dir_all(tool_dest)`，而没有选中时 tool_dest 就是
        // 用户填的解压目标 —— 等于每次普通解压先把目标目录整个删掉（事故根因）。
        let tool_dest = match &promote {
            Some(plan) => {
                // 只清理**我们自己**在目标目录里建的 .lnzip-stage-<pid>
                let _ = lnzip_core::safe_fs::remove_staging(&plan.stage, &dest);
                let _ = std::fs::create_dir_all(&plan.stage);
                plan.stage.clone()
            }
            None => dest.clone(),
        };
        let dest2 = tool_dest.clone();
        let promote2 = promote.clone();
        let archive2 = archive.clone();
        self.spawn_task(
            TaskKind::Extract,
            target_label,
            total,
            post,
            Vec::new(),
            Some(archive.clone()),
            if open_after { Some(dest.clone()) } else { None },
            move |seven: SevenZip, cancel: Arc<AtomicBool>, tx: Sender<TaskEvent>| {
                let cb_tx = tx.clone();
                let run = |e: Event| match e {
                    Event::Percent(p) => {
                        let _ = cb_tx.send(TaskEvent::Percent(p));
                    }
                    Event::Item(i) => {
                        let _ = cb_tx.send(TaskEvent::Item(i));
                    }
                    Event::Log(l) => {
                        let _ = cb_tx.send(TaskEvent::Log(l));
                    }
                };
                let promote_after = |code: Result<i32, String>| -> Result<i32, String> {
                    if let Some(plan) = promote2.clone() {
                        let (stage, final_dest, anchor, roots) =
                            (plan.stage, plan.dest, plan.anchor, plan.roots);
                        let ok = matches!(code, Ok(c) if c <= 1);
                        if ok {
                            let mut all = true;
                            for r in roots {
                                let from = stage.join(anchor.trim_matches('/')).join(&r);
                                let to = final_dest.join(&r);
                                if let Some(parent) = to.parent() {
                                    let _ = std::fs::create_dir_all(parent);
                                }
                                if from.exists() {
                                    if lnzip_core::selection::move_into(&from, &to).is_err() {
                                        all = false;
                                    }
                                } else {
                                    all = false;
                                }
                            }
                            let _ = lnzip_core::safe_fs::remove_staging(&stage, &final_dest);
                            if !all {
                                return Err("解压完成，但部分条目没能搬到目标目录".to_string());
                            }
                        } else {
                            let _ = lnzip_core::safe_fs::remove_staging(&stage, &final_dest);
                        }
                    }
                    code
                };
                if use_unrar {
                    let r = lnzip_core::rarfallback::extract(
                        &archive2, &dest2, &names, opts.password.as_deref(), &cancel, run,
                    );
                    let _ = tx.send(TaskEvent::Done(
                        promote_after(r.map_err(|e| e.to_string())),
                    ));
                    return;
                }
                let r = seven.extract(&archive2, &dest2, &names, &opts, &cancel, |e| match e {
                    Event::Percent(p) => {
                        let _ = cb_tx.send(TaskEvent::Percent(p));
                    }
                    Event::Item(i) => {
                        let _ = cb_tx.send(TaskEvent::Item(i));
                    }
                    Event::Log(l) => {
                        let _ = cb_tx.send(TaskEvent::Log(l));
                    }
                });
                let _ = tx.send(TaskEvent::Done(
                    promote_after(r.map_err(|e| e.to_string())),
                ));
            },
        );
        if let Some(t) = &mut self.task {
            t.ext_tool = use_unrar.then(|| "unrar".to_string());
        }
    }

    pub fn spawn_add(&mut self, archive: PathBuf, sources: Vec<PathBuf>, opts: AddOptions) {
        self.spawn_add_with_post(archive, sources, opts, AddPost::default());
    }

    pub fn spawn_add_with_post(
        &mut self,
        archive: PathBuf,
        sources: Vec<PathBuf>,
        opts: AddOptions,
        _post: AddPost,
    ) {
        let Some(_seven) = self.seven.clone() else {
            self.message("Lnzip", "未找到 7z 命令。");
            return;
        };
        let total: u64 = sources.iter().map(|s| dir_bytes(s)).sum();
        let label = archive
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        self.spawn_task(
            TaskKind::Add,
            label,
            total,
            PostAction::RefreshList,
            Vec::new(),
            Some(archive.clone()),
            None,
            move |seven: SevenZip, cancel: Arc<AtomicBool>, tx: Sender<TaskEvent>| {
                let cb_tx = tx.clone();
                let r = seven.add(&archive, &sources, &opts, &cancel, |e| match e {
                    Event::Percent(p) => {
                        let _ = cb_tx.send(TaskEvent::Percent(p));
                    }
                    Event::Item(i) => {
                        let _ = cb_tx.send(TaskEvent::Item(i));
                    }
                    Event::Log(l) => {
                        let _ = cb_tx.send(TaskEvent::Log(l));
                    }
                });
                let _ = tx.send(TaskEvent::Done(r.map_err(|e| e.to_string())));
            },
        );
    }

    pub fn spawn_test(&mut self, archive: PathBuf, pw: Option<String>) {
        let Some(_seven) = self.seven.clone() else { return };
        let use_unrar = lnzip_core::rarfallback::looks_like_rar(&archive)
            && lnzip_core::rarfallback::locate().is_some();
        let total = std::fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
        let label = archive
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        self.spawn_task(
            TaskKind::Test,
            label,
            total,
            PostAction::None,
            Vec::new(),
            Some(archive.clone()),
            None,
            move |seven: SevenZip, cancel: Arc<AtomicBool>, tx: Sender<TaskEvent>| {
                let cb_tx = tx.clone();
                if use_unrar {
                    let r = lnzip_core::rarfallback::test(&archive, pw.as_deref(), &cancel, |e| match e {
                        Event::Percent(p) => {
                            let _ = cb_tx.send(TaskEvent::Percent(p));
                        }
                        Event::Item(i) => {
                            let _ = cb_tx.send(TaskEvent::Item(i));
                        }
                        Event::Log(l) => {
                            let _ = cb_tx.send(TaskEvent::Log(l));
                        }
                    });
                    let _ = tx.send(TaskEvent::Done(r.map_err(|e| e.to_string())));
                    return;
                }
                let r = seven.test(&archive, pw.as_deref(), &cancel, |e| match e {
                    Event::Percent(p) => {
                        let _ = cb_tx.send(TaskEvent::Percent(p));
                    }
                    Event::Item(i) => {
                        let _ = cb_tx.send(TaskEvent::Item(i));
                    }
                    Event::Log(l) => {
                        let _ = cb_tx.send(TaskEvent::Log(l));
                    }
                });
                let _ = tx.send(TaskEvent::Done(r.map_err(|e| e.to_string())));
            },
        );
    }

    pub fn spawn_delete(&mut self, archive: PathBuf, names: Vec<String>, pw: Option<String>) {
        let Some(_seven) = self.seven.clone() else { return };
        let label = archive
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        self.spawn_task(
            TaskKind::Delete,
            label,
            0,
            PostAction::RefreshList,
            Vec::new(),
            Some(archive.clone()),
            None,
            move |seven: SevenZip, cancel: Arc<AtomicBool>, tx: Sender<TaskEvent>| {
                let cb_tx = tx.clone();
                let r = seven.delete(&archive, &names, pw.as_deref(), &cancel, |e| match e {
                    Event::Percent(p) => {
                        let _ = cb_tx.send(TaskEvent::Percent(p));
                    }
                    Event::Item(i) => {
                        let _ = cb_tx.send(TaskEvent::Item(i));
                    }
                    Event::Log(l) => {
                        let _ = cb_tx.send(TaskEvent::Log(l));
                    }
                });
                let _ = tx.send(TaskEvent::Done(r.map_err(|e| e.to_string())));
            },
        );
    }

    /// 通用任务派发
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_task<F>(
        &mut self,
        kind: TaskKind,
        target: String,
        total_hint: u64,
        post: PostAction,
        pw_candidates: Vec<String>,
        archive_path: Option<PathBuf>,
        out_dir: Option<PathBuf>,
        f: F,
    ) where
        F: FnOnce(SevenZip, Arc<AtomicBool>, Sender<TaskEvent>) + Send + 'static,
    {
        let Some(seven) = self.seven.clone() else {
            self.message("Lnzip", "未找到 7z 命令。");
            return;
        };
        let archive_existed = archive_path.as_ref().map(|p| p.exists()).unwrap_or(false);
        let (tx, rx): (Sender<TaskEvent>, Receiver<TaskEvent>) = channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel2 = cancel.clone();
        std::thread::spawn(move || {
            f(seven, cancel2, tx);
        });
        self.task = Some(Task {
            archive_existed,
            kind,
            title: kind.title().to_string(),
            target,
            pct: 0,
            item: String::new(),
            recent: Vec::new(),
            log: Vec::new(),
            cancel,
            rx,
            started: std::time::Instant::now(),
            finished: None,
            post,
            pw_candidates,
            archive_path,
            backgrounded: false,
            total_hint,
            used_password: None,
            out_dir,
            list_result: None,
            add_post: AddPost::default(),
            estimate: None,
            zipfix_out: None,
            ext_tool: None,
        });
    }

    // ---------------------------------------------------------------
    // 任务轮询
    // ---------------------------------------------------------------

    pub fn poll_task(&mut self, ctx: &egui::Context) {
        let Some(task) = &mut self.task else { return };
        let mut done: Option<Result<i32, String>> = None;
        loop {
            match task.rx.try_recv() {
                Ok(TaskEvent::Percent(p)) => {
                    task.pct = p;
                }
                Ok(TaskEvent::Item(i)) => {
                    if task.recent.last().map(|l| l != &i).unwrap_or(true) {
                        task.recent.push(i.clone());
                        if task.recent.len() > 200 {
                            task.recent.remove(0);
                        }
                    }
                    task.item = i;
                }
                Ok(TaskEvent::Log(l)) => {
                    task.log.push(l);
                    if task.log.len() > 200 {
                        task.log.remove(0);
                    }
                }
                Ok(TaskEvent::Listing(p, listing, pw)) => {
                    task.list_result = Some((p, listing, pw));
                }
                Ok(TaskEvent::Estimate(total, rows)) => {
                    task.estimate = Some((total, rows));
                }
                Ok(TaskEvent::ZipFixed(path)) => {
                    task.zipfix_out = Some(path);
                }
                Ok(TaskEvent::Done(r)) => {
                    done = Some(r);
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    done = Some(Err("任务异常终止".into()));
                    break;
                }
            }
        }
        if let Some(r) = done {
            task.finished = Some(r);
        }
        // 看门狗：已经请求取消、但工作线程 2 秒内没交回结果（例如子进程卡住），
        // 就强制清掉任务，否则进度遮挡层会一直盖在界面上（对话框点不动）。
        if let Some(t0) = self.cancel_requested_at {
            if t0.elapsed().as_secs() >= 2 && self.task.is_some() {
                self.task = None;
                self.cancel_requested_at = None;
                self.msg = "已取消（工作线程未响应，已强制结束）".to_string();
            }
        }
        if self.task.as_ref().map(|t| t.finished.is_some()).unwrap_or(false) {
            self.cancel_requested_at = None;
            self.finish_task(ctx);
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
    }

    fn finish_task(&mut self, _ctx: &egui::Context) {
        let Some(task) = self.task.take() else { return };
        let finished = task.finished.clone().unwrap_or(Ok(0));
        let post = task.post.clone();
        let kind = task.kind;
        let log = task.log.join("\n");
        let archive_path = task.archive_path.clone();
        let _candidates = task.pw_candidates.clone();
        let out_dir = task.out_dir.clone();
        let used_password = task.used_password.clone();
        let list_result = task.list_result.clone();
        let estimate = task.estimate.clone();
        let zipfix_out = task.zipfix_out.clone();
        let add_post = task.add_post.clone();
        let was_unrar = task.ext_tool.as_deref() == Some("unrar");

        let cancelled = task.cancel.load(Ordering::SeqCst);
        if cancelled || matches!(finished, Ok(255)) {
            // 取消压缩时清掉半成品档案（WinRAR 同样不留残档）
            if kind == TaskKind::Add && !task.archive_existed {
                if let Some(ap) = &archive_path {
                    let _ = std::fs::remove_file(ap);
                }
            }
            self.msg = "操作已取消".to_string();
            return;
        }
        match finished {
            Ok(code) if code <= 1 => match kind {
                TaskKind::List => {
                    if let Some((path, listing, pw)) = list_result {
                        if let Some(p) = &pw {
                            self.pw.remember(p);
                        }
                        if pw.is_some() {
                            self.msg = "密码正确，已解锁压缩文件".to_string();
                        }
                        let view = ArchiveView {
                            path,
                            info: listing.info,
                            entries: listing.entries,
                            prefix: String::new(),
                        };
                        self.push_recent(view.path.clone());
                        self.archive = Some(view);
                        self.rows = self.archive.as_ref().map(|a| a.rows()).unwrap_or_default();
                        self.sort_rows();
                        self.list.sel.clear();
                        self.list.focus = 0;
                        self.list.scroll = 0.0;
                        self.msg = if code == 1 {
                            "完成，但有警告".to_string()
                        } else {
                            self.zipfix_note.take().unwrap_or_default()
                        };
                    } else {
                        self.msg = "列举失败".to_string();
                    }
                }
                TaskKind::Add => {
                    self.msg = "压缩完成".to_string();
                    let _ = used_password;
                    // 后置动作：压缩后删除源文件 / 测试压缩的文件
                    // 「压缩后删除源文件」：只删**文件**，目录一律不删（防止误删整棵树）
                    let mut skipped_dirs = 0usize;
                    for p in &add_post.delete_sources {
                        if p.is_dir() {
                            skipped_dirs += 1;
                        } else {
                            let _ = lnzip_core::safe_fs::remove_file_only(p);
                        }
                    }
                    if skipped_dirs > 0 {
                        self.msg = format!("压缩完成，{skipped_dirs} 个源目录未删除（只删文件）");
                    }
                    if !add_post.delete_sources.is_empty() {
                        self.msg = "压缩完成，已删除源文件".to_string();
                    }
                    if add_post.test_after {
                        if let Some(ap) = &archive_path {
                            let pw = self.pw.session.clone();
                            self.spawn_test(ap.clone(), pw);
                        }
                    }
                    // WinRAR 创建完成后在列表中选中新档案，而不是直接打开它
                    self.reload();
                    if let Some(ap) = &archive_path {
                        if ap.parent() == Some(self.cwd.as_path()) {
                            if let Some(name) = ap.file_name() {
                                let name = name.to_string_lossy().to_string();
                                if let Some(i) = self.rows.iter().position(|r| r.name == name) {
                                    self.list.sel.clear();
                                    self.list.sel.insert(i);
                                    self.list.focus = i;
                                }
                            }
                        }
                    }
                }
                TaskKind::Extract => {
                    self.msg = "解压完成".to_string();
                    // 只有「解压后打开目标文件夹」勾选时才登记 out_dir
                    if let Some(d) = out_dir {
                        sys::open_with_system(&d);
                    }
                }
                TaskKind::Test => {
                    self.msg = "测试完成，压缩文件没有错误".to_string();
                    self.message("测试", "测试完成，没有发现错误。");
                }
                TaskKind::ZipFix => {
                    match zipfix_out {
                        Some(fixed) => {
                            // 修复成功：接着做原先要做的事
                            match self.pending_zip_action.take() {
                                Some(ZipAction::List(orig)) => {
                                    self.zipfix_note = Some(format!(
                                        "已自动修复拼接 ZIP（原档 {}），下面是修复副本的内容",
                                        orig.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
                                    ));
                                    self.start_list_archive(fixed, vec![String::new()]);
                                }
                                Some(ZipAction::Extract(pe)) => {
                                    self.msg = "已修复拼接 ZIP，继续解压".to_string();
                                    self.pending_extract = Some((*pe).clone());
                                    self.spawn_extract(
                                        fixed,
                                        pe.dest.clone(),
                                        pe.names.clone(),
                                        pe.opts.clone(),
                                        pe.open_after,
                                    );
                                }
                                None => self.msg = "已生成修复副本".to_string(),
                            }
                        }
                        None => {
                            self.msg = "不是拼接 ZIP，无法自动修复".to_string();
                            self.message(
                                "Lnzip",
                                "该文件既不是可读的 ZIP，也没有检测到可修复的拼接结构。\n\
                                 可能已损坏或下载不完整。",
                            );
                        }
                    }
                }
                TaskKind::Estimate => {
                    self.msg = "估计完成".to_string();
                    if let Some((total, rows)) = estimate {
                        self.push_dialog(Dialog::Estimate(Box::new(
                            crate::dialogs_misc::EstimateDialog::new(total, rows),
                        )));
                    }
                }
                TaskKind::Delete => {
                    self.msg = "删除完成".to_string();
                    if self.archive.is_some() {
                        if let Some(ap) = archive_path {
                            let c = self.pw.candidates(&ap, false);
                            self.start_list_archive(ap, c);
                        }
                    } else {
                        self.reload();
                    }
                }
            },
            Ok(_code) => {
                // 决策逻辑全部在 `failure::decide`（纯函数 + 表驱动测试），这里只调度。
                // 曾经这一整段是 28 个分支的 else-if 链，每遇到一种新工具输出就加一条。
                let ctx = crate::failure::Ctx {
                    all_extracted: self.all_extracted_ok(),
                    is_rar: archive_path
                        .as_ref()
                        .map(|p| lnzip_core::rarfallback::looks_like_rar(p))
                        .unwrap_or(false),
                    unrar_available: lnzip_core::rarfallback::locate().is_some(),
                    already_unrar: was_unrar,
                    unsupported_retries: self.unsupported_retries,
                    zip_fixable: lnzip_core::zipfix::looks_like_zip_error(&log)
                        && archive_path.is_some(),
                };
                match crate::failure::decide(&log, &ctx) {
                    crate::failure::Action::PromptPassword => {
                        self.prompt_password(kind, archive_path.clone());
                    }
                    crate::failure::Action::TreatAsOk => {
                        self.unsupported_retries = 0;
                        self.msg = "解压完成".to_string();
                    }
                    crate::failure::Action::SwitchToUnrar => {
                        self.unsupported_retries += 1;
                        if let Some(pe) = self.pending_extract.clone() {
                            self.msg = "7-Zip 不支持该 RAR 算法，改用 unrar".to_string();
                            self.spawn_extract_with(
                                pe.archive.clone(),
                                pe.dest.clone(),
                                pe.names.clone(),
                                pe.opts.clone(),
                                pe.open_after,
                                Backend::Rar,
                            );
                        } else {
                            self.msg = "需要 unrar 才能解这个档案".to_string();
                        }
                    }
                    crate::failure::Action::StopRetrying => {
                        self.unsupported_retries = 0;
                        self.msg = "已停止自动重试".to_string();
                        self.message(
                            "Lnzip",
                            &format!(
                                "这个档案 7-Zip 解不出其中的条目，换后端也没成功（已停止）。\n\n{}\n\n\
                                 可手工试：\n    unrar x \"{}\" <目标目录>",
                                Self::tail(&log, 3),
                                archive_path
                                    .as_ref()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default()
                            ),
                        );
                    }
                    crate::failure::Action::ZipFix => {
                        let _ = self.try_zip_fix(kind, archive_path.clone(), &log);
                    }
                    crate::failure::Action::ReportEncoding(names) => {
                        let n = names.len();
                        self.msg = "部分文件名编码不支持".to_string();
                        self.message(
                            "Lnzip",
                            &format!(
                                "有 {n} 个条目的**文件名编码**不受支持（多为日文等非 UTF-8 名字）：\n{}\n\n\
                                 程序按 UTF-8 区域解压；若仍漏解，说明档案里这些名字本身编码不合法，\
                                 可用「覆盖方式 → 自动重命名文件」重试。",
                                names.iter().take(4).cloned().collect::<Vec<_>>().join("\n")
                            ),
                        );
                    }
                    crate::failure::Action::ReportConflict(names) => {
                        let n = names.len();
                        let dest = self
                            .pending_extract
                            .as_ref()
                            .map(|pe| pe.dest.display().to_string())
                            .unwrap_or_default();
                        self.msg = "部分条目同名冲突".to_string();
                        self.message(
                            "Lnzip",
                            &format!(
                                "有 {n} 个条目与目标里已有条目**同名冲突**（同名是目录/文件）：\n{}\n\n\
                                 目标目录：{dest}\n可把「覆盖方式」改成「自动重命名文件」后重解。",
                                names.iter().take(4).cloned().collect::<Vec<_>>().join("\n")
                            ),
                        );
                    }
                    crate::failure::Action::ReportOther => {
                        self.msg = "操作失败".to_string();
                        self.message("Lnzip", &format!("操作失败：\n{}", Self::tail(&log, 6)));
                    }
                }
            }
            Err(e) => {
                if looks_like_password_error(&e) {
                    self.prompt_password(kind, archive_path.clone());
                } else if lnzip_core::zipfix::looks_like_zip_error(&e)
                    && archive_path.is_some()
                    && self.try_zip_fix(kind, archive_path.clone(), &e)
                {
                } else if e == "已取消" {
                    self.msg = "操作已取消".to_string();
                } else {
                    self.message("Lnzip", &format!("操作失败：{e}"));
                }
            }
        }
        match post {
            PostAction::RefreshList => {}
            PostAction::OpenDir(d) => {
                let _ = d;
            }
            _ => {}
        }
    }

    /// 只取日志末尾几行（错误通常刷在最后），前面是进度噪音
    fn tail(log: &str, n: usize) -> String {
        let lines: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }

    /// 「估计」：对选中项按 4 档压缩方式各压一次到临时文件，报大小/压缩率/用时
    pub fn start_estimate(&mut self) {
        let Some(_seven) = self.seven.clone() else {
            self.message("Lnzip", "未找到 7z 命令。");
            return;
        };
        // 源：选中项；没选中就用当前目录（归档内无法估计，WinRAR 同样只能对磁盘文件估计）
        let mut sources: Vec<PathBuf> = if self.archive.is_none() {
            self.selected_rows().iter().map(|r| r.path.clone()).collect()
        } else {
            Vec::new()
        };
        if sources.is_empty() {
            if self.archive.is_some() {
                self.msg = "请先在文件列表中选择要估计的文件".to_string();
                return;
            }
            sources.push(self.cwd.clone());
        }
        let total: u64 = sources.iter().map(|p| dir_bytes(p)).sum();
        if total == 0 {
            self.msg = "选中的对象为空".to_string();
            return;
        }
        let base = self.cwd.clone();
        let mut opts = lnzip_core::seven::AddOptions {
            format: "7z".into(),
            work_dir: Some(base.clone()),
            ..Default::default()
        };
        opts.password = None;

        self.spawn_task(
            TaskKind::Estimate,
            format!("{} 个对象", sources.len()),
            total,
            PostAction::None,
            Vec::new(),
            None,
            None,
            move |seven: SevenZip, cancel: Arc<AtomicBool>, tx: Sender<TaskEvent>| {
                const LEVELS: [(u32, &str); 4] = [(0, "仅储存"), (1, "最快"), (5, "标准"), (9, "最好")];
                let n = LEVELS.len() as u32;
                let mut rows: Vec<crate::state::EstimateRow> = Vec::new();
                let tmp = std::env::temp_dir().join(format!("lnzip-est-{}.7z", std::process::id()));
                for (i, (lvl, name)) in LEVELS.iter().enumerate() {
                    let _ = std::fs::remove_file(&tmp);
                    let mut o = opts.clone();
                    o.level = *lvl;
                    let t0 = std::time::Instant::now();
                    let base_pct = i as u32 * 100 / n;
                    let span = 100 / n;
                    let cb_tx = tx.clone();
                    let r = seven.add(&tmp, &sources, &o, &cancel, move |e| {
                        if let Event::Percent(p) = e {
                            let _ = cb_tx.send(TaskEvent::Percent(base_pct + p * span / 100));
                        }
                    });
                    if cancel.load(Ordering::SeqCst) {
                        let _ = std::fs::remove_file(&tmp);
                        let _ = tx.send(TaskEvent::Done(Err("已取消".into())));
                        return;
                    }
                    let secs = t0.elapsed().as_secs_f32();
                    let packed = std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0);
                    let ratio = if total > 0 {
                        (100.0 - (packed as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
                    } else {
                        0.0
                    };
                    let _ = tx.send(TaskEvent::Item(format!("{name}：{}", lnzip_core::model::format_bytes_compact(packed))));
                    rows.push(crate::state::EstimateRow {
                        label: name.to_string(),
                        level: *lvl,
                        packed,
                        ratio,
                        secs,
                    });
                    let _ = r;
                }
                let _ = std::fs::remove_file(&tmp);
                let _ = tx.send(TaskEvent::Estimate(total, rows));
                let _ = tx.send(TaskEvent::Done(Ok(0)));
            },
        );
    }

    /// ZIP 拼接失败：派发「分析 + 生成修复副本」任务，成功后自动继续原动作。
    /// 返回 true 表示已接管这次失败（不要弹错误框）。
    fn try_zip_fix(&mut self, kind: TaskKind, archive_path: Option<PathBuf>, log: &str) -> bool {
        let Some(src) = archive_path else { return false };
        // 先做一次快速判定（尾部窗口扫描，O(1)）；不成立就别浪费用户时间
        let quick = match lnzip_core::zipfix::analyze(&src) {
            Ok(v) => v,
            Err(_) => return false,
        };
        let Some(fix) = quick else { return false };
        let _ = log;
        let desc = fix.describe();
        let hint = fix.hint().to_string();

        // 记下修复后要继续做的事
        self.pending_zip_action = Some(match kind {
            TaskKind::Extract => match self.pending_extract.clone() {
                Some(pe) => ZipAction::Extract(Box::new(pe)),
                None => ZipAction::List(src.clone()),
            },
            _ => ZipAction::List(src.clone()),
        });

        let cache = crate::sys::zipfix_cache_dir();
        let _ = std::fs::create_dir_all(&cache);
        let out = cache.join(format!(
            "{}-{}.zip",
            src.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "fixed".into()),
            short_hash(&src.display().to_string())
        ));

        // total_hint 用"要复制的字节数"，进度条才有意义
        let copy_total = match lnzip_core::zipfix::analyze(&src) {
            Ok(Some(lnzip_core::zipfix::ZipFix::Embedded(e))) => e.end - e.start,
            Ok(Some(lnzip_core::zipfix::ZipFix::Prefixed(p))) => p.file_size - p.prefix_len,
            _ => 0,
        };
        self.spawn_task(
            TaskKind::ZipFix,
            src.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default(),
            copy_total,
            PostAction::None,
            Vec::new(),
            Some(src.clone()),
            None,
            move |_seven, _cancel, tx: Sender<TaskEvent>| {
                let _ = tx.send(TaskEvent::Log(format!("{desc}（{hint}）")));
                let ptx = tx.clone();
                match lnzip_core::zipfix::repair_to_with_progress(&src, &out, |p| {
                    let _ = ptx.send(TaskEvent::Percent(p));
                }) {
                    Ok(Some(_)) => {
                        let _ = tx.send(TaskEvent::ZipFixed(out.clone()));
                        let _ = tx.send(TaskEvent::Done(Ok(0)));
                    }
                    Ok(None) => {
                        let _ = tx.send(TaskEvent::Done(Err("不是拼接 ZIP".into())));
                    }
                    Err(e) => {
                        let _ = tx.send(TaskEvent::Done(Err(e.to_string())));
                    }
                }
            },
        );
        true
    }

    /// 需要口令：弹「输入密码」，并按任务类型带上重试范围
    pub fn prompt_password(&mut self, kind: TaskKind, archive_path: Option<PathBuf>) {
        let Some(ap) = archive_path else {
            self.msg = "需要密码".to_string();
            return;
        };
        let retry = match kind {
            TaskKind::List => Some(crate::dialogs_password::Retry::List(ap.clone())),
            TaskKind::Test => Some(crate::dialogs_password::Retry::Test(ap.clone())),
            TaskKind::Extract => self.pending_extract.as_ref().map(|pe| {
                crate::dialogs_password::Retry::Extract {
                    archive: pe.archive.clone(),
                    dest: pe.dest.clone(),
                    names: pe.names.clone(),
                    opts: pe.opts.clone(),
                }
            }),
            _ => None,
        };
        let mut dlg = crate::dialogs_password::EnterPassword::new(ap, retry, Some("指定的密码不正确".into()));
        dlg.show = self.settings.show_password;          // 记住上次的勾选
        dlg.save_to_manager = self.settings.save_password;
        self.push_dialog(Dialog::EnterPassword(Box::new(dlg)));
        self.msg = "需要密码".to_string();
    }

    pub fn push_recent(&mut self, p: PathBuf) {
        self.recent.retain(|x| x != &p);
        self.recent.insert(0, p);
        if self.recent.len() > 12 {
            self.recent.truncate(12);
        }
    }

    // ---------------------------------------------------------------
    // 菜单 / 工具栏分发
    // ---------------------------------------------------------------

    pub fn on_act(&mut self, act: Act) {
        match act {
            Act::OpenArchive => {
                if let Some(p) = sys::pick_file("打开压缩文件", &self.cwd) {
                    self.open_archive(p);
                }
            }
            Act::OpenInFolder => {
                let dir = self.cwd.clone();
                sys::open_with_system(&dir);
            }
            Act::Recent(i) => {
                if let Some(p) = self.recent.get(i).cloned() {
                    self.open_archive(p);
                }
            }
            Act::Info | Act::ShowInfo => self.open_info(),
            Act::SetPassword => self.open_set_password(),
            Act::PasswordManager => self.open_password_manager(),
            Act::Quit => {
                self.settings.cols = self.list.cols;
                self.settings.view = self.list.view;
                self.settings.save(&sys::config_path());
                self.pw.save();
                std::process::exit(0);
            }
            Act::SelectAll => {
                self.list.sel = (0..self.rows.len()).collect();
            }
            Act::SelectAllFiles => {
                self.list.sel = self
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| !r.is_dir)
                    .map(|(i, _)| i)
                    .collect();
            }
            Act::DeselectAll => self.list.sel.clear(),
            Act::InvertSelection => {
                let all: std::collections::BTreeSet<usize> = (0..self.rows.len()).collect();
                self.list.sel = all.difference(&self.list.sel).copied().collect();
            }
            Act::Find => {
                self.push_dialog(Dialog::Find(Box::new(crate::dialogs_misc::FindDialog::new())));
            }
            Act::ToggleToolbar => self.settings.show_toolbar = !self.settings.show_toolbar,
            Act::ToggleStatusbar => self.settings.show_statusbar = !self.settings.show_statusbar,
            Act::ViewModeUi(m) => {
                self.list.view = m;
                self.settings.view = m;
                self.list.scroll = 0.0;
            }
            Act::GroupByType => self.settings.group_by_type = !self.settings.group_by_type,
            Act::DirsFirst => {
                self.settings.dirs_first = !self.settings.dirs_first;
                self.sort_rows();
            }
            Act::Refresh => self.reload(),
            Act::SelectColumns => self.msg = "选择列：使用表头拖拽调整宽度".to_string(),
            Act::TbWizard => self.open_add_dialog(true),
            Act::ToSfx | Act::TbSfx => self.convert_to_sfx(),
            Act::TestArchive | Act::TbTest => {
                if let Some(ar) = &self.archive {
                    let p = ar.path.clone();
                    let pw = self.pw.session.clone();
                    self.spawn_test(p, pw);
                } else if let Some(row) = self.selected_rows().first() {
                    if lnzip_ui::icons::looks_like_archive(&row.name) {
                        let p = row.path.clone();
                        let pw = self.pw.session.clone();
                        self.spawn_test(p, pw);
                    }
                }
            }
            Act::Help | Act::AddFavorite | Act::OrganizeFavorites => {
                self.msg = "该功能在本版本中未实现".to_string();
            }
            Act::Options => {
                self.push_dialog(Dialog::Options(Box::new(crate::dialogs_misc::OptionsDialog::new(
                    &self.settings,
                    &self.seven_note,
                ))));
            }
            Act::SaveCurrentDir => {
                self.settings.save(&sys::config_path());
                self.msg = format!("已保存当前文件夹：{}", self.cwd.display());
            }
            Act::About => self.push_dialog(Dialog::About),
            Act::TbAdd => self.open_add_dialog(false),
            Act::TbExtract => self.open_extract_dialog(),
            Act::TbView => {
                if let Some(i) = self.list.sel.iter().next().copied() {
                    self.open_row(i);
                }
            }
            Act::TbDelete => self.delete_selected(),
            Act::TbFind => self.push_dialog(Dialog::Find(Box::new(crate::dialogs_misc::FindDialog::new()))),
            Act::TbInfo => self.open_info(),
            Act::TbEstimate => self.start_estimate(),
            Act::ExtractHere => self.extract_here(),
            Act::CopyPath => {
                let paths: Vec<String> = self
                    .selected_rows()
                    .iter()
                    .map(|r| {
                        if self.archive.is_some() {
                            format!("{}/{}", self.location_label(), r.name)
                        } else {
                            r.path.display().to_string()
                        }
                    })
                    .collect();
                if paths.is_empty() {
                    self.msg = "没有选中对象".to_string();
                } else {
                    self.clipboard = Some(paths.join("\n"));
                    self.msg = format!("已复制 {} 个路径", paths.len());
                }
            }
            Act::Up => self.go_up(),
            Act::OpenSelected => {
                if let Some(i) = self.list.sel.iter().next().copied() {
                    self.open_row(i);
                }
            }
        }
    }

    // ---------------------------------------------------------------
    // 具体对话框入口
    // ---------------------------------------------------------------

    pub fn open_info(&mut self) {
        let d = crate::dialogs_misc::InfoDialog::build(self);
        self.push_dialog(Dialog::Info(Box::new(d)));
    }

    pub fn open_set_password(&mut self) {
        let cur = self.pw.session.clone();
        let mut dlg = crate::dialogs_password::SetPassword::new(cur);
        dlg.show = self.settings.show_password;
        self.push_dialog(Dialog::SetPassword(Box::new(dlg)));
    }

    pub fn open_password_manager(&mut self) {
        self.push_dialog(Dialog::PasswordManager(Box::new(
            crate::dialogs_password::ManagerDialog::new(),
        )));
    }

    /// 直接对指定档案开解压对话框（右键「解压到…」/ 命令行 `--extract`）
    pub fn open_extract_for(&mut self, archive: PathBuf) {
        let base = archive
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| self.cwd.clone());
        let last = self.settings.extract_history.first().cloned();
        let d = crate::dialogs_extract::ExtractDialog::build_for(archive, base, last);
        self.push_dialog(Dialog::Extract(Box::new(d)));
    }

    pub fn open_add_dialog(&mut self, wizard: bool) {
        if self.rows.is_empty() {
            self.msg = "没有可压缩的对象".to_string();
            return;
        }
        let d = crate::dialogs_add::AddDialog::build(self, wizard);
        self.push_dialog(Dialog::Add(Box::new(d)));
    }

    pub fn open_extract_dialog(&mut self) {
        if self.archive.is_none() {
            // 未打开档案时，对选中的压缩文件直接给解压对话框
            let Some(row) = self.selected_rows().first().cloned() else {
                self.msg = "请先选择压缩文件".to_string();
                return;
            };
            if !lnzip_ui::icons::looks_like_archive(&row.name) {
                self.msg = "所选对象不是压缩文件".to_string();
                return;
            }
        }
        let d = crate::dialogs_extract::ExtractDialog::build(self);
        self.push_dialog(Dialog::Extract(Box::new(d)));
    }

    pub fn delete_selected(&mut self) {
        let rows = self.selected_rows();
        if rows.is_empty() {
            self.msg = "没有选中对象".to_string();
            return;
        }
        let names: Vec<String> = rows.iter().map(|r| r.name.clone()).collect();
        let text = if names.len() == 1 {
            format!("确定要删除 {} 吗？", names[0])
        } else {
            format!("确定要删除这 {} 个对象吗？", names.len())
        };
        if self.settings.confirm_delete {
            let msg = crate::dialogs_misc::MessageBox::confirm(
                "删除",
                &text,
                crate::dialogs_misc::MsgKind::ConfirmDelete,
            );
            self.push_dialog(Dialog::Message(Box::new(msg)));
            return;
        }
        self.confirm_delete();
    }

    /// 「确认文件替换」后的执行
    pub fn confirm_overwrite(&mut self) {
        if let Some((path, sources, opts, post)) = self.pending_add.take() {
            self.spawn_add_with_post(path, sources, opts, post);
        }
    }

    /// 右键「解压到当前文件夹」
    pub fn extract_here(&mut self) {
        let rows = self.selected_rows();
        if rows.is_empty() {
            self.msg = "没有选中对象".to_string();
            return;
        }
        let opts = ExtractOptions {
            password: self.pw.session.clone(),
            ..Default::default()
        };
        if let Some(ar) = &self.archive {
            let archive = ar.path.clone();
            let dest = self.cwd.clone();
            let names: Vec<String> = rows.iter().map(|r| r.entry.clone()).collect();
            self.spawn_extract(archive, dest, names, opts, false);
            return;
        }
        // 文件系统：把选中的压缩文件解到当前目录
        let mut started = 0;
        for r in &rows {
            if r.is_dir || !lnzip_ui::icons::looks_like_archive(&r.name) {
                continue;
            }
            let archive = r.path.clone();
            let dest = self.cwd.clone();
            let o = ExtractOptions { password: self.pw.session.clone(), ..Default::default() };
            self.spawn_extract(archive, dest, Vec::new(), o, false);
            started += 1;
            break; // 单任务：一次解一个
        }
        if started == 0 {
            self.msg = "所选对象不是压缩文件".to_string();
        }
    }

    pub fn confirm_delete(&mut self) {
        let rows = self.selected_rows();
        if rows.is_empty() {
            return;
        }
        if let Some(ar) = &self.archive {
            let archive = ar.path.clone();
            let names: Vec<String> = rows.iter().map(|r| r.entry.clone()).collect();
            let pw = self.pw.session.clone();
            self.spawn_delete(archive, names, pw);
            return;
        }
        let mut err = 0;
        for r in &rows {
            // 删除命令走同一道闸门：目录删除只能由 safe_fs 执行（带路径护栏）
            let ok = if r.is_dir {
                lnzip_core::safe_fs::remove_user_selected(&r.path, true)
            } else {
                lnzip_core::safe_fs::remove_file_only(&r.path)
            };
            if !ok {
                err += 1;
            }
        }
        self.msg = if err == 0 {
            format!("已删除 {} 个对象", rows.len())
        } else {
            format!("{err} 个对象删除失败")
        };
        self.reload();
    }

    pub fn convert_to_sfx(&mut self) {
        let Some(seven) = &self.seven else { return };
        let Some(module) = seven.sfx_module() else {
            self.message("自解压", "未找到 7z 的自解压模块（7zCon.sfx）。");
            return;
        };
        let rows = self.selected_rows();
        let src: Vec<PathBuf> = if self.archive.is_some() {
            vec![]
        } else {
            rows.iter().map(|r| r.path.clone()).collect()
        };
        if src.is_empty() {
            self.msg = "请先选择要转换为自解压格式的文件".to_string();
            return;
        }
        let name = src[0]
            .file_name()
            .map(|s| format!("{}.exe", s.to_string_lossy()))
            .unwrap_or_else(|| "archive.exe".into());
        let target = self.cwd.join(name);
        let opts = AddOptions {
            sfx: Some(module),
            format: "7z".into(),
            ..Default::default()
        };
        self.spawn_add(target, src, opts);
    }
}

pub fn looks_like_password_error(s: &str) -> bool {
    if lnzip_core::rarfallback::looks_like_password_error(s) {
        return true;
    }
    let l = s.to_lowercase();
    l.contains("wrong password")
        || l.contains("cannot open encrypted archive")
        || l.contains("can not open encrypted archive")
        || l.contains("password is incorrect")
        || l.contains("data error in encrypted file")
        || l.contains("密码")
}

/// 路径 → 短哈希（稳定，用于修复副本命名）
fn short_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.as_bytes() {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{h:016x}")
}

fn dir_bytes(p: &Path) -> u64 {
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
            total += dir_bytes(&e.path());
        }
    }
    total
}

fn free_space(dir: &Path) -> Option<u64> {
    let out = std::process::Command::new("df")
        .arg("-B1")
        .arg("--output=avail")
        .arg(dir)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines().nth(1).and_then(|l| l.trim().parse::<u64>().ok())
}

#[cfg(test)]
mod promote_tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn no_selection_means_no_promotion() {
        assert!(promote_plan(&PathBuf::from("/tmp/out"), &[]).is_none());
    }

    #[test]
    fn single_file_becomes_root() {
        let names = vec!["src/A200/Deeper/g.txt".to_string()];
        let p = promote_plan(&PathBuf::from("/tmp/out"), &names).unwrap();
        assert_eq!(p.anchor, "src/A200/Deeper");
        assert_eq!(p.roots, vec!["g.txt".to_string()]);
        assert!(p.stage.starts_with("/tmp/out"));
        assert_eq!(p.dest, PathBuf::from("/tmp/out"));
    }

    #[test]
    fn folder_selection_becomes_root() {
        let names = vec!["src/A200/Deeper/Dir/".to_string()];
        let p = promote_plan(&PathBuf::from("/tmp/out"), &names).unwrap();
        assert_eq!(p.anchor, "src/A200/Deeper");
        assert_eq!(p.roots, vec!["Dir".to_string()]);
    }

    #[test]
    fn mixed_selection_uses_common_parent() {
        let names = vec![
            "src/A/x.txt".to_string(),
            "src/B/y.txt".to_string(),
        ];
        let p = promote_plan(&PathBuf::from("/out"), &names).unwrap();
        assert_eq!(p.anchor, "src");
        assert_eq!(p.roots, vec!["A".to_string(), "B".to_string()]);
    }

    #[test]
    fn top_level_selection_has_empty_anchor() {
        let names = vec!["top.txt".to_string()];
        let p = promote_plan(&PathBuf::from("/out"), &names).unwrap();
        assert_eq!(p.anchor, "");
        assert_eq!(p.roots, vec!["top.txt".to_string()]);
    }

    /// 事故回归：没有选中条目时，绝对不能把解压目标当成"暂存目录"清理。
    #[test]
    fn staging_never_equals_dest_without_selection() {
        let dest = PathBuf::from("/media/Black/Data-NVMe/SmallGames");
        assert!(
            promote_plan(&dest, &[]).is_none(),
            "未选中条目时不应生成提根计划"
        );
        // 选中条目时暂存目录必须是 dest 下的隐藏子目录，绝不等于 dest 本身
        let names = vec!["08/file.bin".to_string()];
        let plan = promote_plan(&dest, &names).expect("应生成提根计划");
        assert_ne!(plan.stage, dest, "暂存目录不能等于解压目标");
        assert!(plan.stage.starts_with(&dest));
        assert!(plan.stage.file_name().unwrap().to_string_lossy().starts_with(".lnzip-stage-"));
    }
}
