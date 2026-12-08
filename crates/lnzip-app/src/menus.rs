//! 菜单模型：菜单结构与动作枚举（按当前状态决定可用性，与 WinRAR 的置灰规则对齐）。

use lnzip_ui::listview::ViewMode;
use lnzip_ui::widgets::MenuItem;

use crate::state::App;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Act {
    // 文件
    OpenArchive,
    OpenInFolder,
    Recent(usize),
    Info,
    SetPassword,
    PasswordManager,
    Quit,
    // 编辑
    SelectAll,
    SelectAllFiles,
    DeselectAll,
    InvertSelection,
    Find,
    // 查看
    ToggleToolbar,
    ToggleStatusbar,
    ViewModeUi(ViewMode),
    GroupByType,
    DirsFirst,
    Refresh,
    SelectColumns,
    // 工具
    Wizard,
    ShowInfo,
    Repair,
    ToSfx,
    TestArchive,
    Report,
    Benchmark,
    // 收藏夹
    AddFavorite,
    OrganizeFavorites,
    // 选项
    Options,
    SaveCurrentDir,
    // 帮助
    Help,
    About,
    // 工具栏 / 导航
    TbAdd,
    TbExtract,
    TbTest,
    TbView,
    TbDelete,
    TbFind,
    TbWizard,
    TbInfo,
    TbRepair,
    TbEstimate,
    TbVirus,
    TbComment,
    TbProtect,
    TbSfx,
    Up,
    OpenSelected,
}

pub struct MenuDef {
    pub title: &'static str,
    pub items: Vec<(MenuItem, Act)>,
}

/// 构建全部菜单。`has_sel` / `in_archive` 决定置灰状态。
pub fn build(app: &App) -> Vec<MenuDef> {
    let in_archive = app.archive.is_some();
    let _has_sel = !app.list.sel.is_empty();
    let has_rows = !app.rows.is_empty();
    let sfx_available = app
        .seven
        .as_ref()
        .and_then(|s| s.sfx_module())
        .is_some();

    let mut file_items: Vec<(MenuItem, Act)> = vec![
        (MenuItem::item("打开档案…", "Ctrl+O"), Act::OpenArchive),
        (MenuItem::item("打开所在文件夹", ""), Act::OpenInFolder),
    ];
    // 最近打开的档案（子菜单）
    let mut recent = MenuItem::item("最近打开的档案", "");
    if app.recent.is_empty() {
        recent = recent.off();
    }
    file_items.push((recent.sub(), Act::Recent(usize::MAX)));
    file_items.push((MenuItem::sep(), Act::Refresh));
    let mut info = MenuItem::item("信息…", "Ctrl+I");
    if !has_rows {
        info = info.off();
    }
    file_items.push((info, Act::Info));
    file_items.push((MenuItem::item("设置密码…", "Ctrl+P"), Act::SetPassword));
    file_items.push((MenuItem::item("密码管理器…", ""), Act::PasswordManager));
    file_items.push((MenuItem::sep(), Act::Refresh));
    file_items.push((MenuItem::item("退出", "Alt+F4"), Act::Quit));

    let edit_items = vec![
        (MenuItem::item("选择全部", "Ctrl+A"), Act::SelectAll),
        (MenuItem::item("选择全部文件", "Num+"), Act::SelectAllFiles),
        (MenuItem::item("取消选择", "Num-"), Act::DeselectAll),
        (MenuItem::item("反向选择", "*"), Act::InvertSelection),
        (MenuItem::sep(), Act::Refresh),
        (MenuItem::item("查找…", "Ctrl+F"), Act::Find),
    ];

    let mut view_items = vec![
        (MenuItem::checked("工具栏", app.settings.show_toolbar), Act::ToggleToolbar),
        (MenuItem::checked("状态栏", app.settings.show_statusbar), Act::ToggleStatusbar),
        (MenuItem::sep(), Act::Refresh),
    ];
    for (m, accel) in [
        (ViewMode::Icons, "Ctrl+4"),
        (ViewMode::List, "Ctrl+3"),
        (ViewMode::Details, "Ctrl+2"),
    ] {
        let mut it = MenuItem::checked(m.label(), app.list.view == m);
        it = it.with_accel(accel);
        view_items.push((it, Act::ViewModeUi(m)));
    }
    view_items.push((MenuItem::sep(), Act::Refresh));
    view_items.push((MenuItem::checked("按类型分组", app.settings.group_by_type), Act::GroupByType));
    view_items.push((MenuItem::checked("文件夹在前", app.settings.dirs_first), Act::DirsFirst));
    view_items.push((MenuItem::sep(), Act::Refresh));
    view_items.push((MenuItem::item("刷新", "F5"), Act::Refresh));
    view_items.push((MenuItem::disabled("选择列…"), Act::SelectColumns));

    let mut repair = MenuItem::item("修复档案…", "Alt+R");
    repair = repair.off(); // 7z 无修复功能，与 WinRAR 在非 RAR 场景下的表现一致
    let mut sfx = MenuItem::item("转换为自解压格式…", "");
    if !sfx_available || !has_rows {
        sfx = sfx.off();
    }
    let mut test = MenuItem::item("测试压缩文件", "Alt+T");
    if !in_archive {
        test = test.off();
    }
    let tool_items = vec![
        (MenuItem::item("向导…", ""), Act::Wizard),
        (MenuItem::item("显示信息", "Ctrl+I"), Act::ShowInfo),
        (repair, Act::Repair),
        (sfx, Act::ToSfx),
        (test, Act::TestArchive),
        (MenuItem::sep(), Act::Refresh),
        (MenuItem::disabled("生成报告…"), Act::Report),
        (MenuItem::sep(), Act::Refresh),
        (MenuItem::disabled("基准测试").with_accel("Ctrl+B"), Act::Benchmark),
    ];

    let fav_items = vec![
        (MenuItem::disabled("添加到收藏夹…"), Act::AddFavorite),
        (MenuItem::disabled("整理收藏夹…"), Act::OrganizeFavorites),
    ];

    let opt_items = vec![
        (MenuItem::item("设置…", "Ctrl+S"), Act::Options),
        (MenuItem::sep(), Act::Refresh),
        (MenuItem::item("保存当前文件夹", ""), Act::SaveCurrentDir),
        (MenuItem::sep(), Act::Refresh),
        (MenuItem::item("文件列表", "").sub(), Act::GroupByType),
        (MenuItem::item("密码管理器…", ""), Act::PasswordManager),
    ];

    let help_items = vec![
        (MenuItem::disabled("帮助主题").with_accel("F1"), Act::Help),
        (MenuItem::sep(), Act::Refresh),
        (MenuItem::item("关于 Lnzip…", ""), Act::About),
    ];

    vec![
        MenuDef { title: "文件(F)", items: file_items },
        MenuDef { title: "编辑(E)", items: edit_items },
        MenuDef { title: "查看(V)", items: view_items },
        MenuDef { title: "工具(S)", items: tool_items },
        MenuDef { title: "收藏夹(O)", items: fav_items },
        MenuDef { title: "选项(N)", items: opt_items },
        MenuDef { title: "帮助(H)", items: help_items },
    ]
}

/// 「最近打开的档案」子菜单项
pub fn recent_menu(app: &App) -> Vec<(MenuItem, Act)> {
    let mut v: Vec<(MenuItem, Act)> = Vec::new();
    for (i, p) in app.recent.iter().take(12).enumerate() {
        v.push((MenuItem::item(p.display().to_string(), ""), Act::Recent(i)));
    }
    if v.is_empty() {
        v.push((MenuItem::disabled("（空）"), Act::Refresh));
    }
    v
}

/// 「文件列表」子菜单
pub fn filelist_menu(app: &App) -> Vec<(MenuItem, Act)> {
    vec![
        (MenuItem::checked("详细信息", app.list.view == ViewMode::Details).with_accel("Ctrl+2"), Act::ViewModeUi(ViewMode::Details)),
        (MenuItem::checked("列表", app.list.view == ViewMode::List).with_accel("Ctrl+3"), Act::ViewModeUi(ViewMode::List)),
        (MenuItem::checked("大图标", app.list.view == ViewMode::Icons).with_accel("Ctrl+4"), Act::ViewModeUi(ViewMode::Icons)),
        (MenuItem::sep(), Act::Refresh),
        (MenuItem::checked("文件夹在前", app.settings.dirs_first), Act::DirsFirst),
        (MenuItem::checked("按类型分组", app.settings.group_by_type), Act::GroupByType),
    ]
}
