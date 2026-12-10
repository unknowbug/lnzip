//! 「解压路径和选项」对话框。

use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Rect};
use lnzip_core::seven::{ExtractOptions, Overwrite};
use lnzip_ui::theme::*;
use lnzip_ui::widgets as w;

use crate::state::App;
use crate::sys;

pub const OVERWRITES: [(&str, Overwrite); 4] = [
    ("询问覆盖", Overwrite::Ask),
    ("替换文件", Overwrite::Overwrite),
    ("跳过已存在的文件", Overwrite::Skip),
    ("自动重命名文件", Overwrite::Rename),
];

pub struct ExtractDialog {
    pub archive: PathBuf,
    pub dest: String,
    pub overwrite_idx: usize,
    pub show_files: bool,
    pub open_after: bool,
    pub flat: bool,
    pub entries: Vec<String>,
    pub tree: Vec<(String, PathBuf)>,
    pub tree_sel: Option<usize>,
    pub error: Option<String>,
}

impl ExtractDialog {
    /// 命令行 `--extract <档案>`：不经列表直接给这个档案开解压对话框
    pub fn build_for(archive: PathBuf, base: PathBuf, last_used: Option<String>) -> Self {
        let stem = archive
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "解压".into());
        // 默认目标 = 档案所在目录/<stem>，与 WinRAR 一致。
        // **不**按内容拍平：档案里存的是 `A269/…`，解到 `…/A269` 下就该得到
        // `…/A269/A269/…`（用户口径：那才是正确结构）。
        // 默认目标：上次用过的解压路径（由调用方传入）；没有则「档案所在目录/<stem>」
        let dest = match last_used {
            Some(h) if !h.is_empty() => PathBuf::from(h),
            _ => base.join(&stem),
        };
        let mut tree: Vec<(String, PathBuf)> = Vec::new();
        for (label, p) in [
            ("主目录", sys::home()),
            ("桌面", sys::home().join("桌面")),
            ("下载", sys::home().join("下载")),
            ("文档", sys::home().join("文档")),
            ("当前文件夹", base.clone()),
        ] {
            if p.is_dir() {
                tree.push((label.to_string(), p));
            }
        }
        Self {
            archive,
            dest: dest.display().to_string(),
            overwrite_idx: 0,
            show_files: false,
            open_after: true,
            flat: false,
            entries: Vec::new(),
            tree,
            tree_sel: None,
            error: None,
        }
    }

    pub fn build(app: &App) -> Self {
        let (archive, entries) = match &app.archive {
            Some(a) => {
                let sel: Vec<String> = app
                    .list
                    .sel
                    .iter()
                    .filter_map(|&i| app.rows.get(i))
                    .map(|r| r.entry.clone())
                    .collect();
                (a.path.clone(), sel)
            }
            None => {
                let p = app
                    .selected_rows()
                    .first()
                    .map(|r| r.path.clone())
                    .unwrap_or_else(|| app.cwd.clone());
                (p, Vec::new())
            }
        };
        let stem = archive
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "解压".into());
        // 在档案管理器中打开档案后点「解压」：默认目标 = **档案所在文件夹**，
        // 不再自动补一层 `<档案名>/`（用户口径）。未打开档案（对列表里的压缩文件
        // 解压）时仍用 `当前目录/<档案名>`。
        // 默认目标：**上次用过的解压路径**（历史第一条）；没有历史时才回落到
        // 「档案所在文件夹」（档案已打开）或「当前目录/<档案名>」。
        let dest = match app.settings.extract_history.first() {
            Some(h) => PathBuf::from(h),
            None => match &app.archive {
                Some(a) => a
                    .path
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| app.cwd.clone()),
                None => app.cwd.join(&stem),
            },
        };
        let mut tree: Vec<(String, PathBuf)> = Vec::new();
        for (label, p) in [
            ("主目录", sys::home()),
            ("桌面", sys::home().join("桌面")),
            ("下载", sys::home().join("下载")),
            ("文档", sys::home().join("文档")),
            ("当前文件夹", app.cwd.clone()),
        ] {
            if p.is_dir() {
                tree.push((label.to_string(), p));
            }
        }
        Self {
            archive,
            dest: dest.display().to_string(),
            overwrite_idx: app.settings.extract_overwrite.min(OVERWRITES.len() - 1),
            show_files: false,
            open_after: app.settings.extract_open_after,
            flat: app.settings.extract_flat,
            entries,
            tree,
            tree_sel: None,
            error: None,
        }
    }
}

pub fn draw(app: &mut App, ctx: &egui::Context, d: &mut ExtractDialog, rect: Rect) -> bool {
    let mut close = false;
    let mut do_ok = false;

    crate::dialogs::ui_at(ctx, egui::Id::unique(("extractdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "解压路径和选项");
        if x {
            close = true;
        }

        // ---- 目标路径 ----
        let gb1 = Rect::from_min_size(pos2(body.left(), body.top()), vec2(body.width(), 150.0));
        w::groupbox(ui, gb1, "目标路径");
        // 行内三段：输入框 + 历史箭头 + 浏览…，整体右边界与下方「覆盖方式」下拉对齐
        let e0 = Rect::from_min_size(
            pos2(gb1.left() + 10.0, gb1.top() + 14.0),
            // 左右各留 10 的组内边距，再让出箭头 20 + 间隙 4 + 浏览 58
            vec2(gb1.width() - 20.0 - 20.0 - 4.0 - 58.0, 20.0),
        );
        let hist: Vec<String> = app.settings.extract_history.clone();
        let edit_id = ui.make_persistent_id(("clsedit", "extract-dest"));
        let focused = ui.memory(|m| m.has_focus(edit_id));

        // 历史切换：滚轮与上下方向键行为一致（都走这一条路径）。
        // 注意用 raw_scroll_delta：smooth_scroll_delta 会在多帧里衰减，
        // 一格滚轮会被当成好几次，结果只能在前两条之间跳（用户实测 1↔3）。
        let mut step: i32 = 0;
        if !hist.is_empty() {
            if ui.rect_contains_pointer(e0) {
                // 直接从原始事件里数滚轮：一格只走一步，且把事件吃掉，
                // 免得同帧被别处再消费一次（smooth_scroll_delta 会跨帧衰减，
                // 一格会被算成好几次 —— 用户实测只能在第 1、3 条之间跳）。
                let mut wheel = 0.0f32;
                ui.input(|i| {
                    for e in &i.raw.events {
                        if let egui::Event::MouseWheel { delta, .. } = e {
                            wheel += delta.y;
                        }
                    }
                });
                if wheel.abs() > 0.0 {
                    step = if wheel > 0.0 { -1 } else { 1 };
                    ui.input_mut(|i| {
                        i.raw.events.retain(|e| !matches!(e, egui::Event::MouseWheel { .. }));
                    });
                }
            }
            if focused {
                // 方向键同样切历史，并把事件从文本编辑里取走（否则会移光标）
                let up = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp));
                let down =
                    ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown));
                if up {
                    step = -1;
                } else if down {
                    step = 1;
                }
            }
            if step != 0 {
                let cur = hist.iter().position(|h| h == &d.dest);
                let next = match (cur, step) {
                    (None, s) if s > 0 => 0,
                    (None, _) => hist.len() - 1,
                    (Some(i), s) if s > 0 => (i + 1).min(hist.len() - 1),
                    (Some(i), _) => i.saturating_sub(1),
                };
                d.dest = hist[next].clone();
            }
        }

        w::edit(ui, e0, "extract-dest", &mut d.dest, Default::default());
        let arrow = Rect::from_min_size(pos2(e0.right(), e0.top()), vec2(20.0, 20.0));
        if !hist.is_empty() {
            let cur = hist.iter().position(|h| h == &d.dest).unwrap_or(0);
            // 列表对齐输入框左边界、宽度覆盖整行（输入框 + 箭头），与 WinRAR 一致
            let pw = arrow.right() - e0.left();
            if let Some(i) =
                w::combo_box_at(ui, arrow, "extract-hist", &hist, cur, true, Some(pw), Some(e0.left()))
            {
                d.dest = hist[i].clone();
            }
        }
        let b0 = Rect::from_min_size(pos2(arrow.right() + 4.0, e0.top()), vec2(58.0, 20.0));
        if w::button(ui, b0, "浏览…", true, false).clicked() {
            let start = PathBuf::from(&d.dest);
            let start = if start.is_dir() { start } else { sys::home() };
            if let Some(p) = sys::pick_dir("解压到", &start) {
                d.dest = p.display().to_string();
            }
        }
        // 常用目录树
        let tree = Rect::from_min_size(pos2(gb1.left() + 10.0, e0.bottom() + 6.0), vec2(gb1.width() - 20.0, gb1.height() - 46.0));
        w::sunken(ui.painter(), tree, LIST_BG);
        let mut y = tree.top() + 2.0;
        for (i, (label, path)) in d.tree.clone().iter().enumerate() {
            if y + ROW_H > tree.bottom() {
                break;
            }
            let r = Rect::from_min_size(pos2(tree.left() + 2.0, y), vec2(tree.width() - 4.0, ROW_H));
            let sel = d.tree_sel == Some(i);
            let resp = w::tree_row(ui, r, 1, label, sel, false, false);
            if resp.clicked() {
                d.tree_sel = Some(i);
                d.dest = path.display().to_string();
            }
            y += ROW_H;
        }

        // ---- 覆盖方式 ----
        let gb2 = Rect::from_min_size(pos2(body.left(), gb1.bottom() + 8.0), vec2(body.width(), 44.0));
        w::groupbox(ui, gb2, "覆盖方式");
        let c1 = Rect::from_min_size(pos2(gb2.left() + 10.0, gb2.top() + 12.0), vec2(gb2.width() - 20.0, 20.0));
        let overwrite_items: Vec<String> = OVERWRITES.iter().map(|(n, _)| n.to_string()).collect();
        if let Some(i) = w::combo_box(ui, c1, "extract-overwrite", &overwrite_items, d.overwrite_idx, true) {
            d.overwrite_idx = i;
        }

        // ---- 其他 ----
        let gb3 = Rect::from_min_size(pos2(body.left(), gb2.bottom() + 8.0), vec2(body.width(), 58.0));
        w::groupbox(ui, gb3, "其他");
        let ck1 = Rect::from_min_size(pos2(gb3.left() + 12.0, gb3.top() + 14.0), vec2(gb3.width() - 24.0, 16.0));
        if w::checkbox(ui, ck1, "解压后打开目标文件夹", d.open_after, true).clicked() {
            d.open_after = !d.open_after;
        }
        let ck2 = Rect::from_min_size(pos2(gb3.left() + 12.0, ck1.bottom() + 4.0), vec2(gb3.width() - 24.0, 16.0));
        if w::checkbox(ui, ck2, "不保留文件夹结构（全部解压到同一层）", d.flat, true).clicked() {
            d.flat = !d.flat;
        }

        if let Some(err) = &d.error {
            ui.painter().with_clip_rect(body).text(
                pos2(body.left() + 4.0, body.bottom() - 30.0),
                Align2::LEFT_CENTER,
                err.clone(),
                font(),
                egui::Color32::from_rgb(0xB0, 0x1B, 0x1B),
            );
        }

        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["确定", "取消", "帮助"], Some(0)) {
            match i {
                0 => do_ok = true,
                1 => close = true,
                _ => {}
            }
        }
    });

    if do_ok {
        let dest = PathBuf::from(d.dest.trim());
        if dest.as_os_str().is_empty() {
            d.error = Some("请输入目标路径".into());
            return false;
        }
        if std::fs::create_dir_all(&dest).is_err() {
            d.error = Some("无法创建目标文件夹".into());
            return false;
        }
        let opts = ExtractOptions {
            password: app.pw.session.clone(),
            flat: d.flat,
            overwrite: OVERWRITES[d.overwrite_idx].1,
            open_after: d.open_after,
            show_files: d.show_files,
        };
        // 记住这次的选择，下次开框沿用
        app.settings.extract_overwrite = d.overwrite_idx;
        app.settings.extract_open_after = d.open_after;
        app.settings.extract_flat = d.flat;
        let cfg = crate::sys::config_path();
        app.settings.save(&cfg);

        let names = d.entries.clone();
        app.spawn_extract(d.archive.clone(), dest, names, opts, d.open_after);
        return true;
    }
    close
}
