//! Win32 classic 主题：色板、度量、字体栈。
//!
//! 全部数值以 96DPI（缩放 1.0）下 WinRAR 6.x 中文版的实测版面为口径，
//! 与架构文档 T1（度量）/ T2（色板）一一对应。改这里等于改版面，勿随手调。

use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId};
use std::sync::Arc;

// ---------------------------------------------------------------------------
// T2：色板（Win32 系统色 + WinRAR 自定义色）
// ---------------------------------------------------------------------------

/// 3D 面（对话框 / 工具栏 / 菜单栏 / 状态栏底色）
pub const FACE: Color32 = Color32::from_rgb(0xF0, 0xF0, 0xF0);
/// 3D 面按下态
pub const FACE_PRESSED: Color32 = Color32::from_rgb(0xE0, 0xE0, 0xE0);
/// 高光边（上 / 左）
pub const HILIGHT: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 中间亮边
pub const LIGHT: Color32 = Color32::from_rgb(0xDF, 0xDF, 0xDF);
/// 暗边（右 / 下）
pub const SHADOW: Color32 = Color32::from_rgb(0xA0, 0xA0, 0xA0);
/// 最深边（按钮外框右 / 下）
pub const DKSHADOW: Color32 = Color32::from_rgb(0x69, 0x69, 0x69);
/// 凹陷框（编辑框 / 列表）外框
pub const SUNKEN: Color32 = Color32::from_rgb(0x80, 0x80, 0x80);
/// 正文
pub const TEXT: Color32 = Color32::from_rgb(0x00, 0x00, 0x00);
/// 禁用正文
pub const TEXT_DISABLED: Color32 = Color32::from_rgb(0x6D, 0x6D, 0x6D);
/// 列表底
pub const LIST_BG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 选中行底（Win10 系统 highlight）
pub const SEL_BG: Color32 = Color32::from_rgb(0x00, 0x78, 0xD7);
/// 选中行字
pub const SEL_TEXT: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 菜单 / 工具栏热区底
pub const HOT_BG: Color32 = Color32::from_rgb(0xCC, 0xE8, 0xFF);
/// 标题栏底
pub const CAPTION_BG: Color32 = Color32::from_rgb(0xF0, 0xF0, 0xF0);
/// 关闭按钮热区
pub const CLOSE_HOT: Color32 = Color32::from_rgb(0xE8, 0x11, 0x23);
/// 进度条填充（WinRAR 用系统 highlight）
pub const PROGRESS_BG: Color32 = Color32::from_rgb(0xFF, 0xFF, 0xFF);
/// 归档 / 压缩包强调色（工具按钮里的金色）
pub const GOLD: Color32 = Color32::from_rgb(0xC8, 0xA2, 0x4B);
pub const GOLD_DARK: Color32 = Color32::from_rgb(0x8A, 0x6D, 0x2B);
pub const GOLD_LIGHT: Color32 = Color32::from_rgb(0xE8, 0xD2, 0x9A);
/// 图标蓝
pub const ICON_BLUE: Color32 = Color32::from_rgb(0x3A, 0x6E, 0xA5);
pub const ICON_BLUE_LIGHT: Color32 = Color32::from_rgb(0x9F, 0xC6, 0xE8);
/// 图标红
pub const ICON_RED: Color32 = Color32::from_rgb(0xC0, 0x30, 0x30);

// ---------------------------------------------------------------------------
// T1：度量（px @96DPI，容差 ±1）
// ---------------------------------------------------------------------------

pub const TITLEBAR_H: f32 = 30.0;
pub const TITLE_BTN_W: f32 = 46.0;
pub const MENUBAR_H: f32 = 21.0;
pub const MENU_ITEM_PAD_X: f32 = 8.0;
pub const MENU_POPUP_ITEM_H: f32 = 21.0;
pub const TOOLBAR_H: f32 = 57.0;
pub const TOOLBAR_ICON: f32 = 24.0;
pub const TOOLBAR_BTN_H: f32 = 50.0;
pub const NAVBAR_H: f32 = 26.0;
pub const HEADER_H: f32 = 21.0;
pub const ROW_H: f32 = 17.0;
pub const STATUS_H: f32 = 22.0;
pub const ICON16: f32 = 16.0;
pub const LIST_ICON_DX: f32 = 2.0;
pub const LIST_TEXT_DX: f32 = 21.0;
pub const DLG_BTN_W: f32 = 75.0;
pub const DLG_BTN_H: f32 = 23.0;
pub const DLG_PAD: f32 = 10.0;
pub const DLG_CAPTION_H: f32 = 26.0;
pub const SCROLLBAR_W: f32 = 16.0;

/// 界面字号（9pt @96DPI ≈ 12px）
pub const FONT_PX: f32 = 12.0;
/// 小一号（状态栏、提示）
pub const FONT_SMALL_PX: f32 = 12.0;

pub fn font() -> FontId {
    FontId::proportional(FONT_PX)
}

pub fn font_mono() -> FontId {
    FontId::monospace(FONT_PX)
}

// ---------------------------------------------------------------------------
// 字体安装：Win10 zh-CN 的对话框字体是 Microsoft YaHei 9pt，
// 这里取 Noto Sans CJK SC（度量与雅黑最接近），拉丁部分同源。
// ---------------------------------------------------------------------------

/// 候选字体文件（按优先级）。路径由 fontconfig 在运行时解析，找不到就跳过。
const CJK_CANDIDATES: [&str; 6] = [
    "Noto Sans CJK SC",
    "Source Han Sans SC",
    "Microsoft YaHei",
    "HarmonyOS Sans SC",
    "WenQuanYi Micro Hei",
    "sans-serif:lang=zh-cn",
];

fn fc_match(pattern: &str) -> Option<std::path::PathBuf> {
    let out = std::process::Command::new("fc-match")
        .arg("-f")
        .arg("%{file}")
        .arg(pattern)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if p.is_empty() || !std::path::Path::new(&p).exists() {
        None
    } else {
        Some(std::path::PathBuf::from(p))
    }
}

/// 安装 UI 字体。返回实际使用的 CJK 字体路径（供「关于」显示）。
pub fn install_fonts(ctx: &egui::Context) -> Option<String> {
    let mut fonts = FontDefinitions::default();

    let mut cjk_file = None;
    for cand in CJK_CANDIDATES {
        if let Some(p) = fc_match(cand) {
            let ok = p.exists();
            if ok {
                cjk_file = Some(p);
                break;
            }
        }
    }

    let mut proportional = Vec::new();
    let mut monospace = Vec::new();

    if let Some(path) = &cjk_file {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("lnzip-cjk".to_owned(), Arc::new(FontData::from_owned(bytes)));
            proportional.push("lnzip-cjk".to_owned());
            monospace.push("lnzip-cjk".to_owned());
        }
    }

    fonts.families.insert(FontFamily::Proportional, proportional);
    fonts.families.insert(FontFamily::Monospace, monospace);
    ctx.set_fonts(fonts);

    // 全局样式：零间距、无圆角、无阴影——Win32 观感的前提
    ctx.set_theme(egui::ThemePreference::Light);
    ctx.all_styles_mut(|style| {
    style.spacing.item_spacing = egui::vec2(0.0, 0.0);
    style.spacing.button_padding = egui::vec2(0.0, 0.0);
    style.spacing.window_margin = egui::Margin::ZERO;
    style.spacing.menu_margin = egui::Margin::ZERO;
    style.visuals = egui::Visuals::light();
    style.visuals.panel_fill = FACE;
    style.visuals.window_fill = FACE;
    style.visuals.override_text_color = Some(TEXT);
    style.visuals.selection.bg_fill = SEL_BG;
    style.visuals.selection.stroke = egui::Stroke::new(1.0, SEL_TEXT);
    style.visuals.widgets.noninteractive.bg_fill = FACE;
    style.visuals.widgets.inactive.bg_fill = FACE;
    style.visuals.widgets.hovered.bg_fill = HOT_BG;
    style.visuals.widgets.active.bg_fill = FACE_PRESSED;
    for w in [
        &mut style.visuals.widgets.noninteractive,
        &mut style.visuals.widgets.inactive,
        &mut style.visuals.widgets.hovered,
        &mut style.visuals.widgets.active,
        &mut style.visuals.widgets.open,
    ] {
        w.corner_radius = egui::CornerRadius::ZERO;
        w.bg_stroke = egui::Stroke::NONE;
        w.fg_stroke = egui::Stroke::new(1.0, TEXT);
    }
    style.visuals.extreme_bg_color = LIST_BG;
    style.visuals.text_cursor.stroke = egui::Stroke::new(1.0, TEXT);
    });

    cjk_file.map(|p| p.display().to_string())
}
