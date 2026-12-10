//! 其余对话框：消息框 / 信息 / 关于 / 设置 / 查找。

use egui::{pos2, vec2, Align2, Rect};
use lnzip_ui::theme::*;
use lnzip_ui::widgets as w;
use lnzip_ui::widgets::EditStyle;

use crate::state::{App, Settings};

// ---------------------------------------------------------------------------
// 消息框（确定 / 删除确认）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MsgKind {
    Info,
    ConfirmDelete,
    ConfirmOverwrite,
}

pub struct MessageBox {
    pub title: String,
    pub text: String,
    pub height: f32,
    pub kind: MsgKind,
}

impl MessageBox {
    pub fn ok(title: &str, text: &str) -> Self {
        let lines = text.lines().count().max(1) as f32;
        Self {
            title: title.to_string(),
            text: text.to_string(),
            height: (110.0 + lines * 16.0).min(320.0),
            kind: MsgKind::Info,
        }
    }
    pub fn confirm(title: &str, text: &str, kind: MsgKind) -> Self {
        let mut m = Self::ok(title, text);
        m.kind = kind;
        m
    }
}

pub fn draw_message(app: &mut App, ctx: &egui::Context, d: &mut MessageBox, rect: Rect) -> bool {
    let mut close = false;
    let mut ok = false;
    let mut cancel = false;
    crate::dialogs::ui_at(ctx, egui::Id::unique(("msgdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, &d.title.clone());
        if x {
            cancel = true;
        }
        crate::dialogs::label_lines(ui, body, &d.text.clone(), TEXT);
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            ok = true;
        }
        let row = crate::dialogs::button_row_rect(rect);
        let labels: &[&str] = if d.kind == MsgKind::Info { &["确定"] } else { &["确定", "取消"] };
        if let Some(i) = crate::dialogs::buttons(ui, row, labels, Some(0)) {
            if i == 0 {
                ok = true;
            } else {
                cancel = true;
            }
        }
    });
    if ok {
        match d.kind {
            MsgKind::ConfirmDelete => app.confirm_delete(),
            MsgKind::ConfirmOverwrite => app.confirm_overwrite(),
            MsgKind::Info => {}
        }
        return true;
    }
    if cancel && d.kind == MsgKind::ConfirmOverwrite {
        app.pending_add = None;
    }
    if cancel {
        close = true;
    }
    close
}

// ---------------------------------------------------------------------------
// 信息
// ---------------------------------------------------------------------------

pub struct InfoDialog {
    pub lines: Vec<(String, String)>,
    pub title_text: String,
    pub scroll: f32,
}

impl InfoDialog {
    pub fn build(app: &App) -> Self {
        let mut lines: Vec<(String, String)> = Vec::new();
        let mut title = "信息".to_string();
        if let Some(a) = &app.archive {
            title = a
                .path
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "信息".into());
            lines.push(("档案".into(), a.path.display().to_string()));
            lines.push(("类型".into(), a.info.kind.clone()));
            lines.push((
                "物理大小".into(),
                format!("{} 字节", lnzip_core::model::format_bytes_grouped(a.info.physical_size)),
            ));
            lines.push((
                "头大小".into(),
                format!("{} 字节", lnzip_core::model::format_bytes_grouped(a.info.headers_size)),
            ));
            lines.push(("压缩方法".into(), a.info.method.clone()));
            lines.push(("固实".into(), if a.info.solid { "是".into() } else { "否".into() }));
            lines.push(("块数".into(), a.info.blocks.to_string()));
            let files = a.entries.iter().filter(|e| !e.is_dir).count();
            let dirs = a.entries.iter().filter(|e| e.is_dir).count();
            lines.push(("条目".into(), format!("{files} 个文件, {dirs} 个文件夹")));
            let orig: u64 = a.entries.iter().filter(|e| !e.is_dir).map(|e| e.size).sum();
            let packed: u64 = a.entries.iter().filter(|e| !e.is_dir).map(|e| e.packed).sum();
            lines.push((
                "原大小 / 压缩后".into(),
                format!(
                    "{} / {} 字节",
                    lnzip_core::model::format_bytes_grouped(orig),
                    lnzip_core::model::format_bytes_grouped(packed)
                ),
            ));
            if orig > 0 {
                lines.push((
                    "压缩率".into(),
                    format!("{:.0}%", 100.0 - (packed as f64 / orig as f64) * 100.0),
                ));
            }
            lines.push((
                "加密".into(),
                if a.info.encrypted || a.entries.iter().any(|e| e.encrypted) {
                    "是".into()
                } else {
                    "否".into()
                },
            ));
        } else if let Some(r) = app.selected_rows().first() {
            title = r.name.clone();
            lines.push(("名称".into(), r.name.clone()));
            lines.push(("位置".into(), r.path.display().to_string()));
            lines.push(("类型".into(), r.kind.clone()));
            if r.size_known {
                lines.push((
                    "大小".into(),
                    format!("{} 字节", lnzip_core::model::format_bytes_grouped(r.size)),
                ));
            }
            lines.push(("修改时间".into(), r.modified.clone()));
            lines.push(("属性".into(), r.attrs.clone()));
            let arch = if r.is_dir { "文件夹".to_string() } else { "文件".to_string() };
            lines.push(("种类".into(), arch));
        } else {
            lines.push(("路径".into(), app.location_label()));
            lines.push(("对象".into(), format!("{} 个", app.rows.len())));
        }
        Self { lines, title_text: title, scroll: 0.0 }
    }
}

pub fn draw_info(_app: &mut App, ctx: &egui::Context, d: &mut InfoDialog, rect: Rect) -> bool {
    let mut close = false;
    let open_archive = false;
    let _ = &open_archive;
    let title = format!("信息 — {}", d.title_text);
    crate::dialogs::ui_at(ctx, egui::Id::unique(("infodlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, &title);
        if x {
            close = true;
        }
        let list = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - 34.0));
        w::sunken(ui.painter(), list, LIST_BG);
        let p = ui.painter().with_clip_rect(list.shrink(2.0));
        let lh = 17.0;
        let mut y = list.top() + 4.0 - d.scroll;
        for (k, v) in &d.lines {
            if y + lh > list.top() && y < list.bottom() {
                p.text(pos2(list.left() + 8.0, y + lh / 2.0), Align2::LEFT_CENTER, k.clone(), font(), TEXT_DISABLED);
                p.text(
                    pos2(list.left() + 140.0, y + lh / 2.0),
                    Align2::LEFT_CENTER,
                    w::ellipsize(ui, v, font(), list.width() - 150.0),
                    font(),
                    TEXT,
                );
            }
            y += lh;
        }
        // 滚轮
        if ui.rect_contains_pointer(list) {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy.abs() > 0.0 {
                let maxs = ((d.lines.len() as f32 * lh + 8.0) - list.height()).max(0.0);
                d.scroll = (d.scroll - dy).clamp(0.0, maxs);
            }
        }
        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["确定", "帮助"], Some(0)) {
            if i == 0 {
                close = true;
            }
        }
    });
    close
}

// ---------------------------------------------------------------------------
// 关于
// ---------------------------------------------------------------------------

pub fn draw_about(app: &mut App, ctx: &egui::Context, rect: Rect) -> bool {
    let mut close = false;
    let mut copy = false;
    let seven = app.seven_note.clone();
    let font_path = app.caption_font.clone();

    crate::dialogs::ui_at(ctx, egui::Id::unique(("aboutdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "关于 Lnzip");
        if x {
            close = true;
        }
        let p = ui.painter().with_clip_rect(body);

        // 图标：用可缩放的归档图标（16 单位规范坐标系，40px 也清晰）
        let icon = Rect::from_min_size(pos2(body.left() + 4.0, body.top() + 4.0), vec2(40.0, 40.0));
        lnzip_ui::icons::paint_file(
            &ui.painter().with_clip_rect(icon),
            icon,
            lnzip_ui::icons::FileIconKind::Archive,
        );

        // 标题块
        let tx = icon.right() + 12.0;
        let tw = (body.right() - tx).max(60.0);
        let mut y = body.top() + 2.0;
        for (txt, size, dy) in [
            (format!("Lnzip {}", env!("CARGO_PKG_VERSION")), 14.0f32, 20.0f32),
            ("WinRAR 界面复刻 · Rust 实现".to_string(), 12.0, 16.0),
            ("压缩内核：系统 7z 子进程".to_string(), 12.0, 16.0),
        ] {
            p.text(
                pos2(tx, y),
                Align2::LEFT_TOP,
                w::ellipsize(ui, &txt, egui::FontId::proportional(size), tw),
                egui::FontId::proportional(size),
                TEXT,
            );
            y += dy;
        }

        // 分隔线（放在三条标题之后，避免压住第三行）
        let sep_y = body.top() + 64.0;
        crate::dialogs::hline_ui(ui, body.left(), body.right(), sep_y);

        // 信息行（标签列 + 可截断的值）
        let label_w = 62.0;
        let rows = [
            ("7z", seven.clone()),
            ("界面字体", font_path.clone()),
            ("许可证", "MIT License".to_string()),
            ("仓库", "github.com/unknowbug/lnzip".to_string()),
        ];
        let mut ry = sep_y + 8.0;
        for (k, v) in rows {
            p.text(
                pos2(body.left() + 2.0, ry),
                Align2::LEFT_TOP,
                k,
                font(),
                TEXT_DISABLED,
            );
            p.text(
                pos2(body.left() + label_w, ry),
                Align2::LEFT_TOP,
                w::ellipsize(ui, &v, font(), body.width() - label_w - 4.0),
                font(),
                TEXT,
            );
            ry += 17.0;
        }

        // 说明
        ry += 4.0;
        for line in ["本程序不包含任何压缩算法实现，", "所有归档读写均由 7z 完成。"] {
            p.text(
                pos2(body.left() + 2.0, ry),
                Align2::LEFT_TOP,
                w::ellipsize(ui, line, font(), body.width() - 4.0),
                font(),
                TEXT_DISABLED,
            );
            ry += 16.0;
        }

        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["确定", "复制信息"], Some(0)) {
            match i {
                0 => close = true,
                _ => copy = true,
            }
        }
    });

    if copy {
        let info = format!(
            "Lnzip {}\n7z: {seven}\n界面字体: {font_path}\n许可证: MIT\n仓库: https://github.com/unknowbug/lnzip",
            env!("CARGO_PKG_VERSION")
        );
        app.clipboard = Some(info);
        app.msg = "关于信息已复制".to_string();
    }
    close
}

/// 覆盖确认：只有真正解不了的冲突（文件↔目录）或文件同名才问，
/// 目录同名直接合并不打扰用户。
pub fn draw_overwrite(
    app: &mut App,
    ctx: &egui::Context,
    d: &mut crate::state::OverwriteAsk,
    rect: Rect,
) -> bool {
    let mut close = false;
    let mut choice: Option<u8> = None; // 0=替换 1=自动重命名 2=跳过
    let items = d.items.clone();

    crate::dialogs::ui_at(ctx, egui::Id::unique(("ovwdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "覆盖确认");
        if x {
            close = true;
        }
        let p = ui.painter().with_clip_rect(body);

        let head = if items.len() == 1 {
            "目标里已存在同名条目，如何处理？".to_string()
        } else {
            format!("目标里有 {} 个同名条目，如何处理？", items.len())
        };
        p.text(pos2(body.left() + 2.0, body.top() + 2.0), Align2::LEFT_TOP, head, font(), TEXT);

        // 列表（最多 6 条，其余折叠）
        let mut y = body.top() + 22.0;
        for c in items.iter().take(6) {
            let what = match c.kind {
                lnzip_core::collide::Kind::FileFile => "文件同名",
                lnzip_core::collide::Kind::FileOverDir => "目标同名是【目录】，替换会删除它",
                lnzip_core::collide::Kind::DirOverFile => "目标同名是【文件】，替换会删除它",
            };
            let line = format!("{}    —  {what}", c.entry);
            p.text(
                pos2(body.left() + 12.0, y),
                Align2::LEFT_TOP,
                w::ellipsize(ui, &line, font(), body.width() - 16.0),
                font(),
                TEXT,
            );
            y += 16.0;
        }
        if items.len() > 6 {
            p.text(
                pos2(body.left() + 12.0, y),
                Align2::LEFT_TOP,
                format!("…另有 {} 个", items.len() - 6),
                font(),
                TEXT_DISABLED,
            );
        }

        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["替换", "自动重命名", "跳过", "取消"], Some(0)) {
            match i {
                0 => choice = Some(0),
                1 => choice = Some(1),
                2 => choice = Some(2),
                _ => close = true,
            }
        }
    });

    if let Some(c) = choice {
        // 替换：先删掉挡路的那几项（用户已在对话框里看到会删哪些）
        let mut skipped_dirs: Vec<std::path::PathBuf> = Vec::new();
        if c == 0 {
            for it in &d.items {
                match it.kind {
                    lnzip_core::collide::Kind::FileFile => {
                        let _ = std::fs::remove_file(&it.path);
                    }
                    lnzip_core::collide::Kind::FileOverDir => {
                        // 绝不用文件覆盖并删除已有目录：跳过，交给用户自己处理
                        skipped_dirs.push(it.path.clone());
                    }
                    lnzip_core::collide::Kind::DirOverFile => {
                        let _ = std::fs::remove_file(&it.path);
                    }
                }
            }
        }
        let mut opts = d.opts.clone();
        opts.overwrite = match c {
            0 => lnzip_core::seven::Overwrite::Overwrite,
            1 => lnzip_core::seven::Overwrite::Rename,
            _ => lnzip_core::seven::Overwrite::Skip,
        };
        app.spawn_extract_with(
            d.archive.clone(),
            d.dest.clone(),
            d.names.clone(),
            opts,
            d.open_after,
            crate::state::App::pick_backend(&d.archive),
        );
        return true;
    }
    close
}

// ---------------------------------------------------------------------------
// 估计压缩（WinRAR「估计」）：对同一批文件按不同压缩方式各压一次，报大小/压缩率/用时
// ---------------------------------------------------------------------------

pub struct EstimateDialog {
    pub total: u64,
    pub rows: Vec<crate::state::EstimateRow>,
}

impl EstimateDialog {
    pub fn new(total: u64, rows: Vec<crate::state::EstimateRow>) -> Self {
        Self { total, rows }
    }
}

pub fn draw_estimate(app: &mut App, ctx: &egui::Context, d: &mut EstimateDialog, rect: Rect) -> bool {
    let mut close = false;
    let mut start_add = false;
    crate::dialogs::ui_at(ctx, egui::Id::unique(("estdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "估计压缩");
        if x {
            close = true;
        }
        let p = ui.painter().with_clip_rect(body);
        p.text(
            pos2(body.left(), body.top() + 6.0),
            Align2::LEFT_CENTER,
            format!(
                "输入：{}（{} 档压缩方式实测，均压缩到临时文件后立即删除）",
                lnzip_core::model::format_bytes_compact(d.total),
                d.rows.len()
            ),
            font(),
            TEXT,
        );

        // 表头
        let head = Rect::from_min_size(pos2(body.left(), body.top() + 20.0), vec2(body.width(), HEADER_H));
        w::raised(ui.painter(), head, FACE);
        let cols = [110.0f32, 120.0, 100.0];
        let x1 = head.left() + cols[0];
        let x2 = x1 + cols[1];
        let x3 = x2 + cols[2];
        let hp = ui.painter().with_clip_rect(head);
        hp.text(pos2(head.left() + 4.0, head.center().y), Align2::LEFT_CENTER, "压缩方式", font(), TEXT);
        w::vline(&hp, x1, head.top() + 2.0, head.bottom() - 2.0, SHADOW);
        hp.text(pos2(x1 + 4.0, head.center().y), Align2::LEFT_CENTER, "大小", font(), TEXT);
        w::vline(&hp, x2, head.top() + 2.0, head.bottom() - 2.0, SHADOW);
        hp.text(pos2(x2 + 4.0, head.center().y), Align2::LEFT_CENTER, "压缩率", font(), TEXT);
        w::vline(&hp, x3, head.top() + 2.0, head.bottom() - 2.0, SHADOW);
        hp.text(pos2(x3 + 4.0, head.center().y), Align2::LEFT_CENTER, "用时", font(), TEXT);

        // 行
        let list = Rect::from_min_max(pos2(body.left(), head.bottom()), pos2(body.right(), body.bottom() - 40.0));
        w::sunken(ui.painter(), list, LIST_BG);
        let lp = ui.painter().with_clip_rect(list.shrink(1.0));
        let mut y = list.top() + 1.0;
        for r in &d.rows {
            if y + ROW_H > list.bottom() {
                break;
            }
            let rr = Rect::from_min_size(pos2(list.left() + 1.0, y), vec2(list.width() - 2.0, ROW_H));
            lp.text(pos2(rr.left() + 4.0, rr.center().y), Align2::LEFT_CENTER, r.label.clone(), font(), TEXT);
            lp.text(
                pos2(x1 + 4.0, rr.center().y),
                Align2::LEFT_CENTER,
                format!(
                    "{} ({})",
                    lnzip_core::model::format_bytes_compact(r.packed),
                    lnzip_core::model::format_bytes_grouped(r.packed)
                ),
                font(),
                TEXT,
            );
            lp.text(pos2(x2 + 4.0, rr.center().y), Align2::LEFT_CENTER, format!("{:.0}%", r.ratio), font(), TEXT);
            lp.text(pos2(x3 + 4.0, rr.center().y), Align2::LEFT_CENTER, format!("{:.2} 秒", r.secs), font(), TEXT);
            w::hline(&lp, rr.left(), rr.right(), rr.bottom(), LIGHT);
            y += ROW_H;
        }

        // 结论行
        if let Some(best) = d.rows.iter().min_by_key(|r| r.packed) {
            let txt = format!(
                "最小结果：{} 档，{}（省 {}）",
                best.label,
                lnzip_core::model::format_bytes_compact(best.packed),
                lnzip_core::model::format_bytes_compact(d.total.saturating_sub(best.packed))
            );
            ui.painter().with_clip_rect(body).text(
                pos2(body.left(), list.bottom() + 12.0),
                Align2::LEFT_CENTER,
                w::ellipsize(ui, &txt, font(), body.width()),
                font(),
                TEXT,
            );
        }

        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["压缩…", "关闭"], Some(1)) {
            match i {
                0 => start_add = true,
                _ => close = true,
            }
        }
    });
    if start_add {
        app.open_add_dialog(false);
        return true;
    }
    close
}

// ---------------------------------------------------------------------------
// 设置
// ---------------------------------------------------------------------------

pub struct OptionsDialog {
    pub tab: usize,
    pub seven_note: String,
    /// 编辑中的设置副本（跨帧保留；点「确定/应用」才写回 app.settings）
    pub draft: Settings,
}

impl OptionsDialog {
    pub fn new(s: &Settings, seven_note: &str) -> Self {
        Self { tab: 0, seven_note: seven_note.to_string(), draft: s.clone() }
    }
}

pub fn draw_options(app: &mut App, ctx: &egui::Context, d: &mut OptionsDialog, rect: Rect) -> bool {
    let mut close = false;
    let mut do_ok = false;
    let mut do_apply = false;
    let seven = d.seven_note.clone();

    crate::dialogs::ui_at(ctx, egui::Id::unique(("optsdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "设置");
        if x {
            close = true;
        }
        let tabrect = Rect::from_min_size(pos2(body.left(), body.top()), vec2(body.width(), 22.0));
        if let Some(i) = w::tabs(ui, tabrect, &["常规", "压缩", "集成"], d.tab) {
            d.tab = i;
        }
        let content = Rect::from_min_max(pos2(body.left(), tabrect.bottom() + 4.0), pos2(body.right(), body.bottom() - 40.0));

        match d.tab {
            0 => {
                let ck1 = Rect::from_min_size(pos2(content.left() + 4.0, content.top() + 6.0), vec2(content.width(), 16.0));
                if w::checkbox(ui, ck1, "显示工具栏", d.draft.show_toolbar, true).clicked() {
                    d.draft.show_toolbar = !d.draft.show_toolbar;
                }
                let ck2 = Rect::from_min_size(pos2(content.left() + 4.0, ck1.bottom() + 6.0), vec2(content.width(), 16.0));
                if w::checkbox(ui, ck2, "显示状态栏", d.draft.show_statusbar, true).clicked() {
                    d.draft.show_statusbar = !d.draft.show_statusbar;
                }
                let ck3 = Rect::from_min_size(pos2(content.left() + 4.0, ck2.bottom() + 6.0), vec2(content.width(), 16.0));
                if w::checkbox(ui, ck3, "删除前确认", d.draft.confirm_delete, true).clicked() {
                    d.draft.confirm_delete = !d.draft.confirm_delete;
                }
                let ck4 = Rect::from_min_size(pos2(content.left() + 4.0, ck3.bottom() + 6.0), vec2(content.width(), 16.0));
                if w::checkbox(ui, ck4, "打开加密档案时自动试用密码管理器中的密码", d.draft.auto_try_passwords, true).clicked() {
                    d.draft.auto_try_passwords = !d.draft.auto_try_passwords;
                }
                let ck5 = Rect::from_min_size(pos2(content.left() + 4.0, ck4.bottom() + 6.0), vec2(content.width(), 16.0));
                if w::checkbox(ui, ck5, "文件夹排在文件前面", d.draft.dirs_first, true).clicked() {
                    d.draft.dirs_first = !d.draft.dirs_first;
                }
                ui.painter().with_clip_rect(content).text(
                    pos2(content.left() + 4.0, ck5.bottom() + 22.0),
                    Align2::LEFT_CENTER,
                    format!("7z: {seven}"),
                    font(),
                    TEXT_DISABLED,
                );
            }
            1 => {
                let ck1 = Rect::from_min_size(pos2(content.left() + 4.0, content.top() + 6.0), vec2(content.width(), 16.0));
                w::checkbox(ui, ck1, "默认使用固实压缩", true, false).clicked();
                ui.painter().with_clip_rect(content).text(
                    pos2(content.left() + 4.0, ck1.bottom() + 18.0),
                    Align2::LEFT_CENTER,
                    "压缩级别与固实设置在「压缩文件名和参数」对话框中按次调整。",
                    font(),
                    TEXT_DISABLED,
                );
            }
            _ => {
                let mut bx = content.left() + 4.0;
                for label in ["密码管理器…", "保存设置", "打开配置文件夹"] {
                    let r = Rect::from_min_size(pos2(bx, content.top() + 8.0), vec2(100.0, DLG_BTN_H));
                    if w::button(ui, r, label, true, false).clicked() {
                        match label {
                            "密码管理器…" => app.open_password_manager(),
                            "保存设置" => {
                                d.draft.save(&crate::sys::config_path());
                                app.msg = "设置已保存".to_string();
                            }
                            _ => crate::sys::open_with_system(&crate::sys::config_dir()),
                        }
                    }
                    bx += 106.0;
                }
                ui.painter().with_clip_rect(content).text(
                    pos2(content.left() + 4.0, content.top() + 40.0),
                    Align2::LEFT_CENTER,
                    format!("配置文件: {}", crate::sys::config_path().display()),
                    font(),
                    TEXT_DISABLED,
                );
            }
        }

        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["确定", "取消", "应用"], Some(0)) {
            match i {
                0 => do_ok = true,
                1 => close = true,
                _ => do_apply = true,
            }
        }
    });

    if do_apply || do_ok {
        app.settings.show_toolbar = d.draft.show_toolbar;
        app.settings.show_statusbar = d.draft.show_statusbar;
        app.settings.confirm_delete = d.draft.confirm_delete;
        app.settings.auto_try_passwords = d.draft.auto_try_passwords;
        app.settings.dirs_first = d.draft.dirs_first;
        app.settings.save(&crate::sys::config_path());
        app.sort_rows();
        app.msg = "设置已应用".to_string();
    }
    if do_ok {
        return true;
    }
    close
}

// ---------------------------------------------------------------------------
// 查找
// ---------------------------------------------------------------------------

pub struct FindDialog {
    pub text: String,
    pub focus_once: bool,
}

impl FindDialog {
    pub fn new() -> Self {
        Self { text: String::new(), focus_once: true }
    }
}

pub fn draw_find(app: &mut App, ctx: &egui::Context, d: &mut FindDialog, rect: Rect) -> bool {
    let mut close = false;
    let mut do_find = false;
    let mut do_clear = false;
    crate::dialogs::ui_at(ctx, egui::Id::unique(("finddlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "查找");
        if x {
            close = true;
        }
        let r0 = Rect::from_min_size(pos2(body.left(), body.top() + 8.0), vec2(body.width(), 20.0));
        crate::dialogs::label(ui, pos2(r0.left(), r0.center().y), "名称包含:", TEXT);
        let e0 = Rect::from_min_size(pos2(r0.left() + 66.0, r0.top()), vec2(r0.width() - 66.0, 20.0));
        let resp = w::edit(ui, e0, "find-text", &mut d.text, EditStyle::default());
        if d.focus_once {
            resp.request_focus();
            d.focus_once = false;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            do_find = true;
        }
        ui.painter().with_clip_rect(body).text(
            pos2(body.left() + 4.0, r0.bottom() + 14.0),
            Align2::LEFT_CENTER,
            "在当前列表中过滤匹配项（清空并确定可取消过滤）",
            font(),
            TEXT_DISABLED,
        );
        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["确定", "取消", "清除"], Some(0)) {
            match i {
                0 => do_find = true,
                1 => close = true,
                _ => do_clear = true,
            }
        }
    });
    if do_clear {
        app.filter = None;
        app.sort_rows();
        app.msg = "已清除过滤".to_string();
        return true;
    }
    if do_find {
        let t = d.text.trim().to_string();
        app.filter = if t.is_empty() { None } else { Some(t) };
        app.sort_rows();
        app.msg = format!("过滤：{} 个匹配", app.rows.len());
        return true;
    }
    close
}
