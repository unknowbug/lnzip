//! 密码族对话框：输入密码 / 设置密码 / 密码管理器 / 添加-编辑密码。
//!
//! 与 WinRAR 的对应：
//! * 输入密码 —— 打开或测试加密档案失败时弹出，带「显示密码」「将密码保存到密码管理器」，
//!   错误时在框内显示「指定的密码不正确」。
//! * 设置密码   —— Ctrl+P/文件菜单，设置本次会话的默认口令（两次输入校验）。
//! * 密码管理器 —— 描述 / 密码 / 用于 三列列表 + 添加 / 编辑 / 删除 / 上移 / 下移。
//! * 添加-编辑密码 —— 描述 / 密码 / 用于（掩码，分号分隔）。

use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Color32, Rect};
use lnzip_core::seven::ExtractOptions;
use lnzip_ui::theme::*;
use lnzip_ui::widgets as w;
use lnzip_ui::widgets::EditStyle;

use crate::passwords::PwEntry;
use crate::state::{App, Dialog};

const ERR: Color32 = Color32::from_rgb(0xB0, 0x1B, 0x1B);

// ---------------------------------------------------------------------------
// 重试目标
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub enum Retry {
    List(PathBuf),
    Test(PathBuf),
    Extract {
        archive: PathBuf,
        dest: PathBuf,
        names: Vec<String>,
        opts: ExtractOptions,
    },
}

// ---------------------------------------------------------------------------
// 输入密码
// ---------------------------------------------------------------------------

pub struct EnterPassword {
    pub archive: PathBuf,
    pub retry: Option<Retry>,
    pub pw: String,
    pub show: bool,
    pub save_to_manager: bool,
    pub error: Option<String>,
    pub focus_once: bool,
    /// 口令下拉（管理器条目 + 会话最近使用）是否展开
    pub drop_open: bool,
}

/// 下拉里的一项：已记录的密码 / 本次会话用过的口令
enum PwPick {
    Stored(usize),
    Recent(usize),
}

impl EnterPassword {
    pub fn new(archive: PathBuf, retry: Option<Retry>, error: Option<String>) -> Self {
        Self {
            archive,
            retry,
            pw: String::new(),
            show: false,
            save_to_manager: false,
            error,
            focus_once: true,
            drop_open: false,
        }
    }
}

pub fn draw_enter(app: &mut App, ctx: &egui::Context, d: &mut EnterPassword, rect: Rect) -> bool {
    let mut close = false;
    let mut do_ok = false;
    let mut open_manager = false;
    let mut drop_anchor = pos2(rect.left() + 54.0, rect.top() + 100.0);
    let mut drop_width = 336.0f32;
    // 打开下拉的那一帧不能被「点面板外关闭」判据当场关掉
    let mut just_opened = false;
    // 这两项要跨进程记住
    let mut show_changed: Option<bool> = None;
    let mut save_changed: Option<bool> = None;

    crate::dialogs::ui_at(ctx, egui::Id::unique(("enterdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "输入密码");
        if x {
            close = true;
        }
        let name = d
            .archive
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| d.archive.display().to_string());

        // 标题行：「为加密文件输入密码」+ 档案名
        crate::dialogs::label(ui, pos2(body.left(), body.top() + 8.0), "为加密文件输入密码：", TEXT);
        let p = ui.painter().with_clip_rect(body);
        p.text(
            pos2(body.left() + 10.0, body.top() + 28.0),
            Align2::LEFT_CENTER,
            w::ellipsize(ui, &name, font(), body.width() - 16.0),
            font(),
            Color32::from_rgb(0x1E, 0x45, 0x6E),
        );

        // 密码行
        let lbl_w = 44.0;
        let y = body.top() + 54.0;
        crate::dialogs::label(ui, pos2(body.left(), y), "密码:", TEXT);
        let arrow_w = 18.0;
        let e1_full = Rect::from_min_size(pos2(body.left() + lbl_w, y - 10.0), vec2(body.width() - lbl_w, 21.0));
        let e1 = Rect::from_min_size(e1_full.min, vec2(e1_full.width() - arrow_w + 1.0, e1_full.height()));
        drop_anchor = pos2(e1.left(), e1_full.bottom() + 1.0);
        drop_width = e1_full.width().max(240.0);
        let resp = w::edit(
            ui,
            e1,
            "pw-enter",
            &mut d.pw,
            EditStyle { password: !d.show, enabled: true },
        );
        if d.focus_once {
            resp.request_focus();
            d.focus_once = false;
        }
        if resp.changed() {
            d.error = None;
        }
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            do_ok = true;
        }

        // 口令下拉（箭头按钮，与 WinRAR 的档案名/口令下拉同构）
        let arrow = Rect::from_min_size(pos2(e1_full.right() - arrow_w, e1_full.top()), vec2(arrow_w, e1_full.height()));
        let arid = ui.make_persistent_id(("pw-enter-arrow", rect.left() as i32));
        let aresp = ui.interact(arrow, arid, egui::Sense::click());
        {
            let ap = ui.painter().with_clip_rect(arrow);
            if aresp.is_pointer_button_down_on() {
                w::pressed(&ap, arrow, FACE_PRESSED);
            } else {
                w::raised(&ap, arrow, FACE);
            }
            let c = arrow.center();
            ap.add(egui::Shape::convex_polygon(
                vec![
                    pos2(c.x - 3.5, c.y - 2.0),
                    pos2(c.x + 3.5, c.y - 2.0),
                    pos2(c.x, c.y + 2.5),
                ],
                Color32::BLACK,
                egui::Stroke::NONE,
            ));
        }
        if aresp.clicked() {
            d.drop_open = !d.drop_open;
            just_opened = d.drop_open;
        }

        // 显示密码（缩进到输入框下方；勾选状态持久化到设置）
        let ck = Rect::from_min_size(pos2(e1.left(), e1.bottom() + 7.0), vec2(160.0, 16.0));
        if w::checkbox(ui, ck, "显示密码", d.show, true).clicked() {
            d.show = !d.show;
            show_changed = Some(d.show);
        }
        // 保存到密码管理器
        let ck2 = Rect::from_min_size(pos2(e1.left(), ck.bottom() + 5.0), vec2(body.width() - lbl_w, 16.0));
        if w::checkbox(ui, ck2, "将密码保存到密码管理器", d.save_to_manager, true).clicked() {
            d.save_to_manager = !d.save_to_manager;
            save_changed = Some(d.save_to_manager);
        }

        // 错误信息
        if let Some(err) = &d.error {
            let er = Rect::from_min_size(pos2(e1.left(), ck2.bottom() + 5.0), vec2(body.width() - lbl_w, 16.0));
            let ep = ui.painter().with_clip_rect(er);
            ep.text(
                pos2(er.left(), er.center().y),
                Align2::LEFT_CENTER,
                w::ellipsize(ui, err, font(), er.width()),
                font(),
                ERR,
            );
        }

        // 按钮
        let row = crate::dialogs::button_row_rect(rect);
        if let Some(i) = crate::dialogs::buttons(ui, row, &["确定", "取消", "帮助"], Some(0)) {
            match i {
                0 => do_ok = true,
                1 => close = true,
                _ => {}
            }
        }
        // 「密码管理器…」放在按钮行左侧（WinRAR 在此处提供入口）
        let mb = Rect::from_min_size(pos2(row.left(), row.top()), vec2(90.0, DLG_BTN_H));
        if w::button(ui, mb, "密码管理器…", true, false).clicked() {
            open_manager = true;
        }
        let _ = body.bottom();
    });

    // 口令下拉层（在选择之后处理，避免借用冲突）
    if d.drop_open {
        let items: Vec<(w::MenuItem, Option<PwPick>)> = {
            let mut v: Vec<(w::MenuItem, Option<PwPick>)> = Vec::new();
            let show_now = d.show;
            let push_pw = |pw: &str, v: &mut Vec<(w::MenuItem, Option<PwPick>)>, pick: PwPick| {
                let text = if show_now {
                    pw.to_string()
                } else {
                    crate::passwords::PasswordStore::mask(pw)
                };
                v.push((w::MenuItem::item(text, ""), Some(pick)));
            };
            // 已记录的密码（只显示口令本身，不带文件名/描述）
            for (i, e) in app.pw.entries.iter().enumerate() {
                push_pw(&e.password, &mut v, PwPick::Stored(i));
            }
            // 本次会话用过的（未记录的）
            let mut sep_done = false;
            for (i, p) in app.pw.recent.iter().enumerate() {
                if app.pw.entries.iter().any(|e| &e.password == p) {
                    continue;
                }
                if !sep_done && !v.is_empty() {
                    v.push((w::MenuItem::sep(), None));
                    sep_done = true;
                }
                push_pw(p, &mut v, PwPick::Recent(i));
            }
            if v.is_empty() {
                v.push((
                    w::MenuItem::disabled("（还没有记录密码：勾选下面的选项即可保存）"),
                    None,
                ));
            }
            v
        };
        let labels: Vec<w::MenuItem> = items.iter().map(|(m, _)| m.clone()).collect();
        let geom = w::menu_geom_compact(ctx, &labels);
        // 锚点：密码框下拉箭头下方
        let anchor = drop_anchor;
        let panel = Rect::from_min_size(anchor, vec2(geom.width.max(drop_width), geom.height));
        let hot = ctx.input(|i| i.pointer.hover_pos()).and_then(|hp| {
            if !panel.contains(hp) {
                return None;
            }
            Some(((hp.y - panel.top() - 2.0).max(0.0) / MENU_POPUP_ITEM_H) as usize)
        });
        let mut picked: Option<usize> = None;
        egui::Area::new(egui::Id::unique(("pw-enter-drop", rect.left() as i32)))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(anchor)
            .show(ctx, |ui| {
                ui.set_clip_rect(panel.expand(6.0));
                ui.allocate_space(panel.size());
                let p = ui.painter().with_clip_rect(panel.expand(6.0));
                p.rect_filled(panel.translate(vec2(2.0, 2.0)), egui::CornerRadius::ZERO, Color32::from_black_alpha(48));
                p.rect_filled(panel, egui::CornerRadius::ZERO, FACE);
                p.rect_stroke(
                    panel,
                    egui::CornerRadius::ZERO,
                    egui::Stroke::new(1.0, SHADOW),
                    egui::StrokeKind::Inside,
                );
                picked = w::menu_popup_compact(ui, panel, &labels, hot);
            });
        if let Some(i) = picked {
            match items.get(i).and_then(|(_, k)| k.as_ref()) {
                Some(PwPick::Stored(k)) => {
                    d.pw = app.pw.entries[*k].password.clone();
                    d.error = None;
                    d.drop_open = false;
                }
                Some(PwPick::Recent(k)) => {
                    d.pw = app.pw.recent[*k].clone();
                    d.error = None;
                    d.drop_open = false;
                }
                None => {}
            }
        }
        // 点面板外关闭（打开的那一帧跳过）
        if !just_opened {
            if let Some(c) = w::any_click(ctx) {
                if !panel.expand(2.0).contains(c) {
                    d.drop_open = false;
                }
            }
        }
    }

    if let Some(v) = show_changed {
        app.settings.show_password = v;
        let cfg = crate::sys::config_path();
        app.settings.save(&cfg);
    }
    if let Some(v) = save_changed {
        app.settings.save_password = v;
        let cfg = crate::sys::config_path();
        app.settings.save(&cfg);
    }
    if open_manager {
        app.open_password_manager();
    }
    if do_ok {
        let pw = d.pw.clone();
        if pw.is_empty() {
            d.error = Some("密码不能为空".into());
            return false;
        }
        if d.save_to_manager {
            let name = d
                .archive
                .file_name()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            app.pw.add(PwEntry {
                desc: name.clone(),
                password: pw.clone(),
                used_for: name,
            });
        }
        app.pw.remember(&pw);
        match d.retry.clone() {
            Some(Retry::List(p)) => app.start_list_archive(p, vec![pw]),
            Some(Retry::Test(p)) => app.spawn_test(p, Some(pw)),
            Some(Retry::Extract { archive, dest, names, mut opts }) => {
                opts.password = Some(pw);
                // 保留原先的「解压后打开目标文件夹」选择，不要硬编码 true
                let open_after = app
                    .pending_extract
                    .as_ref()
                    .map(|pe| pe.open_after)
                    .unwrap_or(opts.open_after);
                app.spawn_extract(archive, dest, names, opts, open_after);
            }
            None => {}
        }
        app.msg = "已输入密码".to_string();
        return true;
    }
    close
}

// ---------------------------------------------------------------------------
// 设置密码
// ---------------------------------------------------------------------------

pub struct SetPassword {
    pub pw: String,
    pub pw2: String,
    pub show: bool,
    pub error: Option<String>,
    pub focus_once: bool,
}

impl SetPassword {
    pub fn new(cur: Option<String>) -> Self {
        let _had = cur.is_some();
        Self {
            pw: cur.unwrap_or_default(),
            pw2: String::new(),
            show: false,
            error: None,
            focus_once: true,
        }
    }
}

pub fn draw_set(app: &mut App, ctx: &egui::Context, d: &mut SetPassword, rect: Rect) -> bool {
    let mut show_changed: Option<bool> = None;
    let mut close = false;
    let mut do_ok = false;
    let mut open_manager = false;

    crate::dialogs::ui_at(ctx, egui::Id::unique(("setpwd", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "设置密码");
        if x {
            close = true;
        }
        let lbl_w = 96.0;
        let r1 = Rect::from_min_size(pos2(body.left(), body.top() + 10.0), vec2(body.width(), 21.0));
        crate::dialogs::label(ui, pos2(r1.left(), r1.center().y), "密码:", TEXT);
        let e1 = Rect::from_min_size(pos2(r1.left() + lbl_w, r1.top()), vec2(r1.width() - lbl_w, 21.0));
        let resp = w::edit(ui, e1, "pw-set-1", &mut d.pw, EditStyle { password: !d.show, enabled: true });
        if d.focus_once {
            resp.request_focus();
            d.focus_once = false;
        }

        let r2 = Rect::from_min_size(pos2(body.left(), r1.bottom() + 10.0), vec2(body.width(), 21.0));
        crate::dialogs::label(ui, pos2(r2.left(), r2.center().y), "再次输入密码:", TEXT);
        let e2 = Rect::from_min_size(pos2(r2.left() + lbl_w, r2.top()), vec2(r2.width() - lbl_w, 21.0));
        w::edit(ui, e2, "pw-set-2", &mut d.pw2, EditStyle { password: !d.show, enabled: true });
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            do_ok = true;
        }

        let ck = Rect::from_min_size(pos2(e2.left(), r2.bottom() + 7.0), vec2(150.0, 16.0));
        if w::checkbox(ui, ck, "显示密码", d.show, true).clicked() {
            d.show = !d.show;
            show_changed = Some(d.show);
        }
        if let Some(err) = &d.error {
            let er = Rect::from_min_size(pos2(ck.left(), ck.bottom() + 5.0), vec2(body.width() - lbl_w, 16.0));
            ui.painter().with_clip_rect(er).text(
                pos2(er.left(), er.center().y),
                Align2::LEFT_CENTER,
                w::ellipsize(ui, err, font(), er.width()),
                font(),
                ERR,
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
        let mb = Rect::from_min_size(pos2(row.left(), row.top()), vec2(90.0, DLG_BTN_H));
        if w::button(ui, mb, "密码管理器…", true, false).clicked() {
            open_manager = true;
        }
    });

    if let Some(v) = show_changed {
        app.settings.show_password = v;
        let cfg = crate::sys::config_path();
        app.settings.save(&cfg);
    }
    if let Some(v) = show_changed {
        app.settings.show_password = v;
        let cfg = crate::sys::config_path();
        app.settings.save(&cfg);
    }
    if open_manager {
        app.open_password_manager();
    }
    if do_ok {
        if d.pw.is_empty() {
            app.pw.session = None;
            app.msg = "已清除密码".to_string();
            return true;
        }
        if d.pw != d.pw2 {
            d.error = Some("两次输入的密码不一致".into());
            return false;
        }
        app.pw.session = Some(d.pw.clone());
        app.msg = "已设置密码（本次运行有效）".to_string();
        return true;
    }
    close
}

// ---------------------------------------------------------------------------
// 密码管理器
// ---------------------------------------------------------------------------

pub struct ManagerDialog {
    pub sel: Option<usize>,
    pub show_pw: bool,
    pub scroll: f32,
}

impl ManagerDialog {
    pub fn new() -> Self {
        Self { sel: None, show_pw: false, scroll: 0.0 }
    }
}

pub fn draw_manager(app: &mut App, ctx: &egui::Context, d: &mut ManagerDialog, rect: Rect) -> bool {
    let mut close = false;
    let mut do_add = false;
    let mut do_edit = false;
    let mut do_del = false;
    let mut do_up = false;
    let mut do_down = false;

    crate::dialogs::ui_at(ctx, egui::Id::unique(("pwmgrdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "密码管理器");
        if x {
            close = true;
        }

        // 列表区
        let list = Rect::from_min_max(body.min, pos2(body.right(), body.bottom() - 34.0));
        let header = Rect::from_min_size(list.min, vec2(list.width(), 20.0));
        let lp = ui.painter().with_clip_rect(list);
        w::sunken(&lp, list, LIST_BG);
        let hp = ui.painter().with_clip_rect(header);
        w::raised(&hp, header, FACE);
        let cols = [(list.width() * 0.34).min(140.0), 130.0];
        let x1 = header.left() + cols[0];
        let x2 = x1 + cols[1];
        hp.text(pos2(header.left() + 4.0, header.center().y), Align2::LEFT_CENTER, "描述", font(), TEXT);
        w::vline(&hp, x1, header.top() + 2.0, header.bottom() - 2.0, SHADOW);
        hp.text(pos2(x1 + 4.0, header.center().y), Align2::LEFT_CENTER, "密码", font(), TEXT);
        w::vline(&hp, x2, header.top() + 2.0, header.bottom() - 2.0, SHADOW);
        hp.text(pos2(x2 + 4.0, header.center().y), Align2::LEFT_CENTER, "用于", font(), TEXT);

        let rowsarea = Rect::from_min_max(pos2(list.left(), header.bottom()), list.max);
        let row_h = ROW_H;
        let visible = (rowsarea.height() / row_h).floor() as usize;
        let n = app.pw.entries.len();
        // 滚轮
        if ui.rect_contains_pointer(rowsarea) {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy.abs() > 0.0 {
                let maxs = (n as f32 * row_h - rowsarea.height()).max(0.0);
                d.scroll = (d.scroll - dy).clamp(0.0, maxs);
            }
        }
        let first = ((d.scroll / row_h).floor() as usize).min(n.saturating_sub(visible));
        for (i, _e) in app.pw.entries.iter().enumerate().take(n.min(first + visible + 1)).skip(first) {
            let y = rowsarea.top() + (i - first) as f32 * row_h - (d.scroll - first as f32 * row_h);
            let r = Rect::from_min_size(pos2(rowsarea.left(), y), vec2(rowsarea.width(), row_h));
            if !rowsarea.contains(r.center()) {
                continue;
            }
            let selected = d.sel == Some(i);
            if selected {
                lp.rect_filled(r, egui::CornerRadius::ZERO, SEL_BG);
            }
            let color = if selected { SEL_TEXT } else { TEXT };
            let e = &app.pw.entries[i];
            lp.text(
                pos2(r.left() + 4.0, r.center().y),
                Align2::LEFT_CENTER,
                w::ellipsize(ui, &e.desc, font(), cols[0] - 8.0),
                font(),
                color,
            );
            let shown = if d.show_pw { e.password.clone() } else { crate::passwords::PasswordStore::mask(&e.password) };
            lp.text(
                pos2(x1 + 4.0, r.center().y),
                Align2::LEFT_CENTER,
                w::ellipsize(ui, &shown, font(), cols[1] - 8.0),
                font(),
                color,
            );
            lp.text(
                pos2(x2 + 4.0, r.center().y),
                Align2::LEFT_CENTER,
                w::ellipsize(ui, &e.used_for, font(), list.right() - x2 - 8.0),
                font(),
                color,
            );
            let id = ui.make_persistent_id(("pwmgrrow", i));
            let resp = ui.interact(r, id, egui::Sense::click());
            if resp.clicked() {
                d.sel = Some(i);
            }
            if resp.double_clicked() {
                d.sel = Some(i);
                do_edit = true;
            }
        }
        if n == 0 {
            lp.text(
                pos2(rowsarea.left() + 6.0, rowsarea.top() + 10.0),
                Align2::LEFT_CENTER,
                "（密码管理器为空）",
                font(),
                TEXT_DISABLED,
            );
        }

        // 底部按钮
        let row = crate::dialogs::button_row_rect(rect);
        // 「显示密码」放在按钮行最左，避免与「关闭」重叠
        let ck = Rect::from_min_size(pos2(row.left(), row.top() + 4.0), vec2(96.0, 16.0));
        if w::checkbox(ui, ck, "显示密码", d.show_pw, true).clicked() {
            d.show_pw = !d.show_pw;
        }
        let mut bx = row.left() + 104.0;
        let lw = 58.0;
        let has_sel = d.sel.is_some();
        for (label, act) in [("添加…", 0u8), ("编辑…", 1), ("删除", 2), ("上移", 3), ("下移", 4)] {
            let enabled = match act {
                0 => true,
                1 | 2 => has_sel,
                3 => has_sel && d.sel.unwrap_or(0) > 0,
                _ => has_sel && d.sel.unwrap_or(usize::MAX) + 1 < n,
            };
            let r = Rect::from_min_size(pos2(bx, row.top()), vec2(lw, DLG_BTN_H));
            if w::button(ui, r, label, enabled, false).clicked() {
                match act {
                    0 => do_add = true,
                    1 => do_edit = true,
                    2 => do_del = true,
                    3 => do_up = true,
                    _ => do_down = true,
                }
            }
            bx += lw + 4.0;
        }
        let cr = Rect::from_min_size(pos2(row.right() - DLG_BTN_W, row.top()), vec2(DLG_BTN_W, DLG_BTN_H));
        if w::button(ui, cr, "关闭", true, true).clicked() {
            close = true;
        }
    });

    if do_add {
        app.push_dialog(Dialog::PasswordEdit(Box::new(EditDialog::new_add())));
    }
    if do_edit {
        if let Some(i) = d.sel {
            app.push_dialog(Dialog::PasswordEdit(Box::new(EditDialog::new_edit(i, &app.pw.entries))));
        }
    }
    if do_del {
        if let Some(i) = d.sel {
            app.pw.remove(i);
            d.sel = None;
            app.msg = "已删除密码条目".to_string();
        }
    }
    if do_up {
        if let Some(i) = d.sel {
            app.pw.move_up(i);
            d.sel = if i > 0 { Some(i - 1) } else { Some(i) };
        }
    }
    if do_down {
        if let Some(i) = d.sel {
            app.pw.move_down(i);
            d.sel = if i + 1 < app.pw.entries.len() { Some(i + 1) } else { Some(i) };
        }
    }
    close
}

// ---------------------------------------------------------------------------
// 添加 / 编辑密码
// ---------------------------------------------------------------------------

pub struct EditDialog {
    pub index: Option<usize>,
    pub desc: String,
    pub pw: String,
    pub used_for: String,
    pub show: bool,
    pub error: Option<String>,
    pub focus_once: bool,
}

impl EditDialog {
    pub fn new_add() -> Self {
        Self {
            index: None,
            desc: String::new(),
            pw: String::new(),
            used_for: String::new(),
            show: false,
            error: None,
            focus_once: true,
        }
    }
    pub fn new_edit(i: usize, entries: &[PwEntry]) -> Self {
        let e = entries.get(i).cloned().unwrap_or_default();
        Self {
            index: Some(i),
            desc: e.desc,
            pw: e.password,
            used_for: e.used_for,
            show: false,
            error: None,
            focus_once: true,
        }
    }
    pub fn title(&self) -> &str {
        if self.index.is_some() {
            "编辑密码"
        } else {
            "添加密码"
        }
    }
}

pub fn draw_edit(app: &mut App, ctx: &egui::Context, d: &mut EditDialog, rect: Rect) -> bool {
    let mut close = false;
    let mut do_ok = false;
    let title = d.title().to_string();

    crate::dialogs::ui_at(ctx, egui::Id::unique(("pweditdlg", rect.left() as i32, crate::dialogs::dlg_gen(ctx))), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, &title);
        if x {
            close = true;
        }
        let lbl_w = 48.0;
        let r1 = Rect::from_min_size(pos2(body.left(), body.top() + 6.0), vec2(body.width(), 21.0));
        crate::dialogs::label(ui, pos2(r1.left(), r1.center().y), "描述:", TEXT);
        let e1 = Rect::from_min_size(pos2(r1.left() + lbl_w, r1.top()), vec2(r1.width() - lbl_w, 21.0));
        let resp = w::edit(ui, e1, "pwedit-desc", &mut d.desc, EditStyle { password: false, enabled: true });
        if d.focus_once {
            resp.request_focus();
            d.focus_once = false;
        }

        let r2 = Rect::from_min_size(pos2(body.left(), r1.bottom() + 9.0), vec2(body.width(), 21.0));
        crate::dialogs::label(ui, pos2(r2.left(), r2.center().y), "密码:", TEXT);
        let e2 = Rect::from_min_size(pos2(r2.left() + lbl_w, r2.top()), vec2(r2.width() - lbl_w, 21.0));
        w::edit(ui, e2, "pwedit-pw", &mut d.pw, EditStyle { password: !d.show, enabled: true });

        let ck = Rect::from_min_size(pos2(e2.left(), r2.bottom() + 6.0), vec2(140.0, 16.0));
        if w::checkbox(ui, ck, "显示密码", d.show, true).clicked() {
            d.show = !d.show;
        }

        let r3 = Rect::from_min_size(pos2(body.left(), ck.bottom() + 8.0), vec2(body.width(), 21.0));
        crate::dialogs::label(ui, pos2(r3.left(), r3.center().y), "用于:", TEXT);
        let e3 = Rect::from_min_size(pos2(r3.left() + lbl_w, r3.top()), vec2(r3.width() - lbl_w, 21.0));
        w::edit(ui, e3, "pwedit-used", &mut d.used_for, EditStyle { password: false, enabled: true });
        let hp = ui.painter().with_clip_rect(body);
        hp.text(
            pos2(r3.left() + lbl_w, r3.bottom() + 10.0),
            Align2::LEFT_CENTER,
            w::ellipsize(ui, "档案名或掩码，多个用 ; 分隔，例如 *.7z;secret.zip", font(), body.width() - lbl_w),
            font(),
            TEXT_DISABLED,
        );

        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            do_ok = true;
        }
        if let Some(err) = &d.error {
            ui.painter().with_clip_rect(body).text(
                pos2(r3.left() + lbl_w, r3.bottom() + 28.0),
                Align2::LEFT_CENTER,
                err.clone(),
                font(),
                ERR,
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
        if d.pw.is_empty() {
            d.error = Some("密码不能为空".into());
            return false;
        }
        let entry = PwEntry {
            desc: if d.desc.trim().is_empty() {
                "（无描述）".to_string()
            } else {
                d.desc.trim().to_string()
            },
            password: d.pw.clone(),
            used_for: d.used_for.trim().to_string(),
        };
        match d.index {
            Some(i) => {
                app.pw.update(i, entry);
                app.msg = "密码条目已更新".to_string();
            }
            None => {
                app.pw.add(entry);
                app.msg = "密码条目已添加".to_string();
            }
        }
        return true;
    }
    close
}
