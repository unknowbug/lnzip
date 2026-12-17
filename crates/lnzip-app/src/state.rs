//! 应用状态：行模型、归档视图、后台任务、设置。

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::Receiver;
use std::sync::Arc;

use lnzip_core::model::{ArchiveInfo, Entry, SortKey};
use lnzip_core::seven::SevenZip;
use lnzip_ui::listview::{ListRow, ListState, ViewMode};
use lnzip_ui::{icons::kind_for_name, theme};

use crate::passwords::PasswordStore;

// ---------------------------------------------------------------------------
// 列表行
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct Row {
    pub name: String,
    /// 文件系统全路径（归档行里为归档路径）
    pub path: PathBuf,
    /// 归档内路径（文件系统行为空）
    pub entry: String,
    pub is_dir: bool,
    pub size: u64,
    pub size_known: bool,
    pub packed: u64,
    pub packed_known: bool,
    pub kind: String,
    pub modified: String,
    pub crc: String,
    pub attrs: String,
    /// true = 合成出来的「..」行（返回上级），不参与选中/解压等操作
    pub parent: bool,
}

impl Row {
    pub fn to_list(&self) -> ListRow {
        ListRow {
            name: self.name.clone(),
            icon: Some(kind_for_name(&self.name, self.is_dir)),
            is_dir: self.is_dir,
            size: self.size,
            size_known: self.size_known,
            packed: self.packed,
            packed_known: self.packed_known,
            kind: self.kind.clone(),
            modified: self.modified.clone(),
            crc: self.crc.clone(),
            attrs: self.attrs.clone(),
        }
    }
}

/// 把列表的原始选中索引换算成"有效选中行"。
///
/// 合成的「..」行不是可解压对象，但选中它时应等价于「全选当前列表里的真实行」
/// （与 Ctrl+A 结果一致），而不是变成空选择。
pub fn resolve_selection(
    rows: &[Row],
    sel: &std::collections::BTreeSet<usize>,
) -> Vec<Row> {
    let parent_selected = sel
        .iter()
        .any(|&i| rows.get(i).map(|r| r.parent).unwrap_or(false));
    if parent_selected {
        return rows.iter().filter(|r| !r.parent).cloned().collect();
    }
    sel.iter()
        .filter_map(|&i| rows.get(i))
        .filter(|r| !r.parent)
        .cloned()
        .collect()
}

/// 按列比较（名称列区分目录/文件，其余列同值再按名称稳定排序）。
pub fn cmp_rows(a: &Row, b: &Row, key: SortKey, asc: bool, dirs_first: bool) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    if dirs_first && a.is_dir != b.is_dir {
        return if a.is_dir { Ordering::Less } else { Ordering::Greater };
    }
    let base = match key {
        SortKey::Name => natural_cmp(&a.name, &b.name),
        SortKey::Size => a.size.cmp(&b.size),
        SortKey::Packed => a.packed.cmp(&b.packed),
        SortKey::Kind => a.kind.cmp(&b.kind),
        SortKey::Modified => a.modified.cmp(&b.modified),
        SortKey::Crc => a.crc.cmp(&b.crc),
        SortKey::Attr => a.attrs.cmp(&b.attrs),
    };
    let base = if base == Ordering::Equal { natural_cmp(&a.name, &b.name) } else { base };
    if asc {
        base
    } else {
        base.reverse()
    }
}

/// 自然序比较：数字段按数值，大小写不敏感（Windows 资源管理器口径）。
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let al: Vec<char> = a.to_lowercase().chars().collect();
    let bl: Vec<char> = b.to_lowercase().chars().collect();
    let (mut i, mut j) = (0usize, 0usize);
    while i < al.len() && j < bl.len() {
        let ca = al[i];
        let cb = bl[j];
        if ca.is_ascii_digit() && cb.is_ascii_digit() {
            let sa: String = al[i..].iter().take_while(|c| c.is_ascii_digit()).collect();
            let sb: String = bl[j..].iter().take_while(|c| c.is_ascii_digit()).collect();
            let na: u128 = sa.parse().unwrap_or(0);
            let nb: u128 = sb.parse().unwrap_or(0);
            match na.cmp(&nb) {
                Ordering::Equal => {}
                o => return o,
            }
            i += sa.len();
            j += sb.len();
            continue;
        }
        match ca.cmp(&cb) {
            Ordering::Equal => {
                i += 1;
                j += 1;
            }
            o => return o,
        }
    }
    al.len().cmp(&bl.len())
}

// ---------------------------------------------------------------------------
// 归档视图
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct ArchiveView {
    pub path: PathBuf,
    pub info: ArchiveInfo,
    pub entries: Vec<Entry>,
    /// 归档内当前前缀（"" = 根，否则形如 "src/"）
    pub prefix: String,
}

impl ArchiveView {
    /// 当前前缀下的直接子项 → 行。
    ///
    /// 归档里既可能有显式目录条目（`src/`、`src`），也可能只有文件路径（`src/a.txt`），
    /// 因此目录一律"合成"并按名字去重，文件只在当前层直接出现。
    pub fn rows(&self) -> Vec<Row> {
        use std::collections::BTreeMap;
        let mut files: Vec<Row> = Vec::new();
        let mut dirs: BTreeMap<String, String> = BTreeMap::new(); // 目录名 → 修改时间

        for e in &self.entries {
            let Some(rest) = e.name.strip_prefix(&self.prefix) else { continue };
            let rest = rest.trim_end_matches('/');
            if rest.is_empty() {
                continue;
            }
            match rest.split_once('/') {
                Some((dir, tail)) => {
                    if !dir.is_empty() {
                        dirs.entry(dir.to_string()).or_insert_with(|| {
                            // 用显式目录条目的时间（若存在）
                            if let Some(d) = self
                                .entries
                                .iter()
                                .find(|x| x.is_dir && x.name.trim_end_matches('/') == format!("{}{}", self.prefix, dir))
                            {
                                lnzip_core::model::format_modified(&d.modified)
                            } else {
                                String::new()
                            }
                        });
                    }
                    let _ = tail;
                }
                None => {
                    if e.is_dir {
                        dirs.entry(rest.to_string())
                            .or_insert_with(|| lnzip_core::model::format_modified(&e.modified));
                        continue;
                    }
                    files.push(Row {
                        name: rest.to_string(),
                        path: self.path.clone(),
                        entry: e.name.clone(),
                        is_dir: false,
                        size: e.size,
                        size_known: true,
                        packed: e.packed,
                        packed_known: true,
                        kind: lnzip_core::model::kind_label(rest, false, true),
                        modified: lnzip_core::model::format_modified(&e.modified),
                        crc: e.crc.clone(),
                        parent: false,
                attrs: "..A..".into(),
                    });
                }
            }
        }

        let mut out: Vec<Row> = Vec::new();
        {
            // 档案内「..」：非根时返回上一层（prefix 去掉最后一级），
            // 根目录时 go_up() 会退出档案回到所在文件夹——与 WinRAR 一致
            let _ = &self.prefix;
            let up = self
                .prefix
                .trim_end_matches('/')
                .rsplit_once('/')
                .map(|(head, _)| format!("{head}/"))
                .unwrap_or_default();
            out.push(Row {
                name: "..".to_string(),
                path: self.path.clone(),
                entry: up,
                is_dir: true,
                size: 0,
                size_known: false,
                packed: 0,
                packed_known: false,
                kind: "文件夹".to_string(),
                modified: String::new(),
                crc: String::new(),
                attrs: "D....".to_string(),
                parent: true,
            });
        }
        let dir_rows: Vec<Row> = dirs
            .into_iter()
            .map(|(name, modified)| Row {
                name: name.clone(),
                path: self.path.clone(),
                entry: format!("{}{}/", self.prefix, name),
                is_dir: true,
                size: 0,
                size_known: false,
                packed: 0,
                packed_known: false,
                kind: "文件夹".into(),
                modified,
                crc: String::new(),
                parent: false,
                attrs: "D....".into(),
            })
            .collect();
        out.extend(dir_rows);
        out.append(&mut files);
        out
    }

    /// 归档内当前位置的显示名（`archive.7z` 或 `archive.7z/src`）
    pub fn display_path(&self) -> String {
        if self.prefix.is_empty() {
            self.path.display().to_string()
        } else {
            format!("{}/{}", self.path.display(), self.prefix.trim_end_matches('/'))
        }
    }
}

// ---------------------------------------------------------------------------
// 后台任务
// ---------------------------------------------------------------------------

/// 「估计」的一行结果
#[derive(Clone, Debug)]
pub struct EstimateRow {
    pub label: String,
    /// 压缩档位（0=仅储存 … 5=最好），估计时用于分组显示
    #[allow(dead_code)]
    pub level: u32,
    pub packed: u64,
    pub ratio: f32,
    pub secs: f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TaskKind {
    List,
    Estimate,
    ZipFix,
    Add,
    Extract,
    Test,
}

impl TaskKind {
    pub fn title(self) -> &'static str {
        match self {
            TaskKind::List => "正在扫描压缩文件内容",
            TaskKind::Estimate => "正在估计压缩率",
            TaskKind::ZipFix => "正在分析/修复 ZIP 拼接",
            TaskKind::Add => "正在创建压缩文件",
            TaskKind::Extract => "正在解压",
            TaskKind::Test => "正在测试压缩文件",
        }
    }
}

#[derive(Clone, Debug)]
pub enum TaskEvent {
    Percent(u32),
    Item(String),
    Log(String),
    /// 列举结果（大结构，直接走通道，不放 TLS）
    Listing(PathBuf, lnzip_core::model::Listing, Option<String>),
    /// 「估计」结果
    Estimate(u64, Vec<EstimateRow>),
    /// ZIP 修复完成（修复副本路径）
    ZipFixed(PathBuf),
    Done(Result<i32, String>),
}

/// 压缩完成后要做的后置动作（WinRAR「压缩后删除源文件」「测试压缩的文件」）
#[derive(Clone, Debug, Default)]
pub struct AddPost {
    pub test_after: bool,
}

/// ZIP 修复完成后要继续的动作
#[derive(Clone, Debug)]
pub enum ZipAction {
    List(PathBuf),
    Extract(Box<PendingExtract>),
}

/// 等待重试的解压参数（输入密码后按原范围重试，不能丢选中项与覆盖策略）
#[derive(Clone, Debug)]
pub struct PendingExtract {
    pub archive: PathBuf,
    pub dest: PathBuf,
    pub names: Vec<String>,
    pub opts: lnzip_core::seven::ExtractOptions,
    pub open_after: bool,
}

/// 任务完成后的动作
#[derive(Clone, Debug)]
pub enum PostAction {
    None,
    RefreshList,
    OpenDir(PathBuf),
    /// 解压成功后用系统默认程序打开这个文件（双击档案内文件「查看」用）
    OpenFile(PathBuf),
}

/// 覆盖确认（WinRAR 的「询问覆盖」）：真正的冲突才问，目录同名合并不问。
pub struct OverwriteAsk {
    pub archive: PathBuf,
    pub dest: PathBuf,
    pub names: Vec<String>,
    pub opts: lnzip_core::seven::ExtractOptions,
    pub open_after: bool,
    pub items: Vec<lnzip_core::collide::Collision>,
}

pub struct Task {
    pub kind: TaskKind,
    pub title: String,
    pub target: String,
    pub pct: u32,
    pub item: String,
    /// 最近处理过的条目（黑区里滚动显示，最多保留 200 条）
    pub recent: Vec<String>,
    pub log: Vec<String>,
    pub cancel: Arc<AtomicBool>,
    pub rx: Receiver<TaskEvent>,
    pub started: std::time::Instant,
    pub finished: Option<Result<i32, String>>,
    pub post: PostAction,
    /// 密码候选（列表任务重试用尽后提示输入）
    pub pw_candidates: Vec<String>,
    pub archive_path: Option<PathBuf>,
    pub backgrounded: bool,
    /// 输入数据总量提示（用于估算速度/剩余时间）
    pub total_hint: u64,
    /// 完成后打开密码管理器条目的索引（密码试用成功时）
    pub used_password: Option<String>,
    /// 该任务解压后要打开的目标目录
    pub out_dir: Option<PathBuf>,
    /// 列举任务的结果
    pub list_result: Option<(PathBuf, lnzip_core::model::Listing, Option<String>)>,
    /// 压缩任务的后置动作
    pub add_post: AddPost,
    /// 压缩前目标档案是否已存在（取消时据此清理半成品）
    pub archive_existed: bool,
    /// 「估计」的结果：输入总量 + 各压缩方式的试算
    pub estimate: Option<(u64, Vec<EstimateRow>)>,
    /// ZIP 修复产物路径
    pub zipfix_out: Option<PathBuf>,
}

impl Task {
    pub fn elapsed(&self) -> f32 {
        self.started.elapsed().as_secs_f32()
    }
}

// ---------------------------------------------------------------------------
// 设置
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Settings {
    pub default_format: usize,
    pub default_level: usize,
    pub view: ViewMode,
    pub show_toolbar: bool,
    pub show_statusbar: bool,
    pub dirs_first: bool,
    pub group_by_type: bool,
    pub confirm_delete: bool,
    pub auto_try_passwords: bool,
    pub cols: [f32; 7],
    pub win: [f32; 2],
    // ---- 对话框选项（跨进程保持）----
    /// 口令框：显示密码
    pub show_password: bool,
    /// 口令框：将密码保存到密码管理器（默认关：用户没主动加过就不记）
    pub save_password: bool,
    /// 解压框：解压后打开目标文件夹
    pub extract_open_after: bool,
    /// 解压框：不保留文件夹结构
    pub extract_flat: bool,
    /// 解压框：覆盖方式下标
    pub extract_overwrite: usize,
    /// 上次退出时的窗口位置（屏幕坐标）；pos_set=false 表示还没记录过
    pub pos: [f32; 2],
    pub pos_set: bool,
    /// 轻量面板（右键解压）的位置，与主窗口分开记，互不覆盖
    pub pos_compact: [f32; 2],
    pub pos_compact_set: bool,
    /// 压缩框：格式 / 压缩方式 / 分卷 / 更新方式 / 方法 / 字典 下标
    pub add_format: usize,
    pub add_level: usize,
    pub add_volume: usize,
    pub add_update: usize,
    pub add_method: usize,
    pub add_dict: usize,
    /// 压缩框：各复选框
    pub add_solid: bool,
    pub add_sfx: bool,
    pub add_delete_after: bool,
    pub add_test_after: bool,
    pub add_recurse: bool,
    /// 解压目标历史（下拉框用，最多 10 条，最新在前）
    pub extract_history: Vec<String>,
    /// 解压时还原档案内时间戳与权限（默认 true）
    pub extract_restore_meta: bool,
    pub add_store_paths: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_format: 0,
            default_level: 3,
            view: ViewMode::Details,
            show_toolbar: true,
            show_statusbar: true,
            dirs_first: true,
            group_by_type: false,
            confirm_delete: true,
            auto_try_passwords: true,
            cols: lnzip_core::model::COLUMN_WIDTHS,
            win: [900.0, 560.0],
            show_password: false,
            save_password: false,
            extract_open_after: true,
            extract_flat: false,
            extract_overwrite: 0,
            pos: [0.0, 0.0],
            pos_set: false,
            pos_compact: [0.0, 0.0],
            pos_compact_set: false,
            add_format: 0,
            add_level: 3,
            add_volume: 0,
            add_update: 0,
            add_method: 0,
            add_dict: 2,
            add_solid: true,
            add_sfx: false,
            add_delete_after: false,
            add_test_after: false,
            add_recurse: true,
            extract_history: Vec::new(),
            extract_restore_meta: true,
            add_store_paths: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 主状态
// ---------------------------------------------------------------------------

pub enum Dialog {
    None,
    Add(Box<crate::dialogs_add::AddDialog>),
    Extract(Box<crate::dialogs_extract::ExtractDialog>),
    EnterPassword(Box<crate::dialogs_password::EnterPassword>),
    SetPassword(Box<crate::dialogs_password::SetPassword>),
    PasswordManager(Box<crate::dialogs_password::ManagerDialog>),
    PasswordEdit(Box<crate::dialogs_password::EditDialog>),
    Info(Box<crate::dialogs_misc::InfoDialog>),
    Estimate(Box<crate::dialogs_misc::EstimateDialog>),
    About,
    Overwrite(Box<OverwriteAsk>),
    Options(Box<crate::dialogs_misc::OptionsDialog>),
    Find(Box<crate::dialogs_misc::FindDialog>),
    Message(Box<crate::dialogs_misc::MessageBox>),
}

impl Dialog {
    pub fn title(&self) -> &str {
        match self {
            Dialog::None => "",
            Dialog::Add(_) => "压缩文件名和参数",
            Dialog::Extract(_) => "解压路径和选项",
            Dialog::EnterPassword(_) => "输入密码",
            Dialog::SetPassword(_) => "设置密码",
            Dialog::PasswordManager(_) => "密码管理器",
            Dialog::PasswordEdit(d) => d.title(),
            Dialog::Info(_) => "信息",
            Dialog::Estimate(_) => "估计压缩",
            Dialog::About => "关于 Lnzip",
            Dialog::Overwrite(_) => "覆盖确认",
            Dialog::Options(_) => "设置",
            Dialog::Find(_) => "查找",
            Dialog::Message(m) => &m.title,
        }
    }

    pub fn size(&self) -> egui::Vec2 {
        match self {
            Dialog::None => egui::vec2(0.0, 0.0),
            Dialog::Add(_) => egui::vec2(440.0, 400.0),
            Dialog::Extract(_) => egui::vec2(440.0, 364.0),
            Dialog::EnterPassword(_) => egui::vec2(400.0, 216.0),
            Dialog::SetPassword(_) => egui::vec2(370.0, 196.0),
            Dialog::PasswordManager(_) => egui::vec2(524.0, 330.0),
            Dialog::PasswordEdit(_) => egui::vec2(392.0, 226.0),
            Dialog::Info(_) => egui::vec2(420.0, 286.0),
            Dialog::Estimate(_) => egui::vec2(470.0, 316.0),
            Dialog::About => egui::vec2(430.0, 268.0),
            Dialog::Overwrite(_) => egui::vec2(470.0, 250.0),
            Dialog::Options(_) => egui::vec2(430.0, 300.0),
            Dialog::Find(_) => egui::vec2(380.0, 168.0),
            Dialog::Message(m) => egui::vec2(380.0, m.height),
        }
    }
}

pub struct App {
    pub seven: Option<SevenZip>,
    pub seven_note: String,
    pub cwd: PathBuf,
    pub archive: Option<ArchiveView>,
    pub rows: Vec<Row>,
    /// 查找过滤（None = 不过滤）
    pub filter: Option<String>,
    /// 路径历史（下拉框）
    pub history: Vec<PathBuf>,
    /// 当前目录可用空间（字节），用于状态栏第二段
    pub free_space: Option<u64>,
    /// 覆盖确认后待执行的压缩
    pub pending_add: Option<(PathBuf, Vec<PathBuf>, lnzip_core::seven::AddOptions, AddPost)>,
    /// 密码重试用的解压参数
    pub pending_extract: Option<PendingExtract>,
    pub list: ListState,
    pub settings: Settings,
    pub pw: PasswordStore,
    pub msg: String,
    pub recent: Vec<PathBuf>,
    pub menu_open: Option<usize>,
    /// 当前帧的菜单模型（弹出层定位用）
    pub menu_model: Vec<crate::menus::MenuDef>,
    /// 窗口矩形（弹出层定位用）
    pub window_rect: egui::Rect,
    /// 路径下拉是否展开
    pub path_popup_open: bool,
    /// 右键菜单（屏幕位置, 行号）
    pub ctx_menu: Option<(egui::Pos2, usize)>,
    /// 待写入剪贴板的文本（在 update 末尾 flush）
    pub clipboard: Option<String>,
    /// ZIP 拼接失败后，修复完要接着做的事
    pub pending_zip_action: Option<crate::state::ZipAction>,
    /// 修复说明，等下一次列表完成后写进状态栏（否则会被列表流程覆盖）
    pub zipfix_note: Option<String>,
    /// 轻量模式：命令行 --extract / --extract-here 时只显示对话框，不画主界面
    pub compact: bool,
    /// 二级弹出（最近档案 / 文件列表 / 查看）
    pub submenu: Option<(usize, Vec<(lnzip_ui::widgets::MenuItem, crate::menus::Act)>)>,
    pub dialogs: Vec<Dialog>,
    pub task: Option<Task>,
    pub maximized: bool,
    /// 启动时要设置一次窗口位置（首帧发送 OuterPosition 后清空）
    pub pending_pos: std::cell::Cell<Option<(f32, f32)>>,
    /// 地址栏里正在编辑的文本（未聚焦时每帧同步为当前位置）
    pub path_input: String,
    /// 地址栏控件矩形（下拉弹层判断"点击是否落在控件上"用）
    pub path_combo_rect: egui::Rect,
    /// 当前窗口标题（避免每帧发 Title 命令）
    pub win_title: String,
    /// 已经给系统窗口摆过位置的对话框代次（之后位置交给窗口管理器）
    pub dlg_positioned: std::collections::BTreeSet<u32>,
    /// 当前帧开始时刻（帧耗时看门狗用）
    pub frame_started_at: std::cell::Cell<Option<std::time::Instant>>,
    /// 每个对话框实例的代次：用于让对话框内部的临时状态（例如下拉框展开标记）
    /// 不跨实例残留。否则「打开下拉 → 取消对话框 → 重新打开」时，下拉会带着
    /// 上次的展开状态一起回来，盖住对话框，表现为「点什么都点不了」。
    pub dialog_gen: u32,
    /// 取消请求发出的时刻（用于看门狗：线程不响应时强制清任务）
    pub cancel_requested_at: Option<std::time::Instant>,
    /// 防重复解压的死循环闸门：(档案, 目标, 次数, 首次时刻)
    pub extract_guard: Option<(PathBuf, PathBuf, u32, std::time::Instant)>,
    /// 上次落盘窗口位置的时刻（节流用）
    pub pos_saved_at: std::cell::Cell<std::time::Instant>,
    pub caption_font: String,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, seven: Option<SevenZip>, cwd: PathBuf) -> Self {
        let cfg = crate::sys::config_path();
        let settings = Settings::load(&cfg);
        let pw = PasswordStore::load(&cfg);
        let list = ListState {
            view: settings.view,
            cols: settings.cols,
            sort_key: SortKey::Name,
            sort_asc: true,
            ..Default::default()
        };
        let caption_font = theme::install_fonts(&cc.egui_ctx).unwrap_or_else(|| "系统默认".to_string());
        let seven_note = match &seven {
            Some(s) => format!("{} — {}", s.exe.display(), s.version),
            None => "未找到 7z（请安装 p7zip / 7zip）".to_string(),
        };
        let mut app = Self {
            seven,
            seven_note,
            cwd: cwd.clone(),
            archive: None,
            rows: Vec::new(),
            filter: None,
            history: vec![cwd.clone()],
            free_space: None,
            pending_add: None,
            pending_extract: None,
            list,
            settings,
            pw,
            msg: "就绪".to_string(),
            recent: Vec::new(),
            menu_open: None,
            menu_model: Vec::new(),
            window_rect: egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 560.0)),
            path_popup_open: false,
            ctx_menu: None,
            clipboard: None,
            pending_zip_action: None,
            zipfix_note: None,
            compact: false,
            submenu: None,
            dialogs: Vec::new(),
            task: None,
            maximized: false,
            pending_pos: std::cell::Cell::new(None),
            pos_saved_at: std::cell::Cell::new(std::time::Instant::now()),
            extract_guard: None,
            cancel_requested_at: None,
            path_input: String::new(),
            path_combo_rect: egui::Rect::NOTHING,
            win_title: String::new(),
            dlg_positioned: std::collections::BTreeSet::new(),
            frame_started_at: std::cell::Cell::new(None),
            dialog_gen: 0,
            caption_font,
        };
        app.reload();
        app
    }

    /// 顶层对话框
    pub fn has_modal(&self) -> bool {
        self.dialogs.iter().any(|d| !matches!(d, Dialog::None))
    }

    pub fn push_dialog(&mut self, d: Dialog) {
        self.dialog_gen = self.dialog_gen.wrapping_add(1);
        self.dialogs.push(d);
        if std::env::var_os("LNZIP_DEBUG").is_some() {
            eprintln!("[dlg] push -> 栈深 {}", self.dialogs.len());
        }
    }


    pub fn message(&mut self, title: &str, text: &str) {
        self.push_dialog(Dialog::Message(Box::new(crate::dialogs_misc::MessageBox::ok(title, text))));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(name: &str, parent: bool) -> Row {
        Row {
            name: name.into(),
            entry: name.into(),
            parent,
            ..Default::default()
        }
    }

    #[test]
    fn selecting_parent_means_all_real_rows() {
        let rows = vec![row("..", true), row("a.mp4", false), row("b.zip", false)];
        let mut sel = std::collections::BTreeSet::new();
        sel.insert(0usize);
        let out = resolve_selection(&rows, &sel);
        assert_eq!(out.len(), 2, "选中「..」应等价于全选当前列表的真实行");
        assert!(out.iter().all(|r| !r.parent));
        assert_eq!(out[0].name, "a.mp4");
        assert_eq!(out[1].name, "b.zip");
    }

    #[test]
    fn normal_selection_excludes_parent_and_preserves_order() {
        let rows = vec![row("..", true), row("a.mp4", false), row("b.zip", false)];
        let mut sel = std::collections::BTreeSet::new();
        sel.insert(2usize);
        let out = resolve_selection(&rows, &sel);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "b.zip");

        let empty = std::collections::BTreeSet::new();
        assert!(resolve_selection(&rows, &empty).is_empty());
    }

    #[test]
    fn parent_with_other_rows_still_selects_all_real_rows() {
        let rows = vec![row("..", true), row("a.mp4", false)];
        let mut sel = std::collections::BTreeSet::new();
        sel.insert(1usize);
        sel.insert(0usize);
        let out = resolve_selection(&rows, &sel);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].name, "a.mp4");
    }
}
