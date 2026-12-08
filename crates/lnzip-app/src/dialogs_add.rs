//! 「压缩文件名和参数」对话框（添加 / 向导）。

use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Color32, Rect};
use lnzip_core::seven::AddOptions;
use lnzip_ui::theme::*;
use lnzip_ui::widgets as w;
use lnzip_ui::widgets::EditStyle;

use crate::state::{App, Dialog};
use crate::sys;

pub const FORMATS: [(&str, &str); 3] = [("7z", "7z"), ("zip", "zip"), ("tar", "tar")];
pub const LEVELS: [&str; 6] = ["仅储存", "最快", "较快", "标准", "较好", "最好"];
pub const VOLUMES: [(&str, Option<&str>); 5] = [
    ("不接受", None),
    ("10 MB", Some("10m")),
    ("100 MB", Some("100m")),
    ("700 MB", Some("700m")),
    ("4480 MB", Some("4480m")),
];
pub const UPDATES: [&str; 2] = lnzip_core::seven::UPDATE_LABELS;
pub const METHODS: [&str; 4] = ["LZMA2", "LZMA", "PPMd", "Deflate"];
pub const DICTS: [&str; 5] = ["64 KB", "1 MB", "16 MB", "64 MB", "256 MB"];

pub struct AddDialog {
    pub archive: String,
    pub format_idx: usize,
    pub level_idx: usize,
    pub volume_idx: usize,
    pub update_idx: usize,
    pub method_idx: usize,
    pub dict_idx: usize,
    pub tab: usize,
    pub delete_after: bool,
    pub sfx: bool,
    pub recovery: bool,
    pub lock: bool,
    pub solid: bool,
    pub test_after: bool,
    pub recurse: bool,
    pub store_paths: bool,
    pub exclude: String,
    pub sources: Vec<PathBuf>,
    pub base_dir: PathBuf,
    pub wizard: bool,
    pub error: Option<String>,
}

impl AddDialog {
    pub fn build(app: &App, wizard: bool) -> Self {
        let base_dir = app.cwd.clone();
        let sources: Vec<PathBuf> = if app.archive.is_none() {
            let sel: Vec<PathBuf> = app
                .list
                .sel
                .iter()
                .filter_map(|&i| app.rows.get(i))
                .map(|r| r.path.clone())
                .collect();
            if sel.is_empty() {
                vec![base_dir.clone()]
            } else {
                sel
            }
        } else {
            vec![base_dir.clone()]
        };
        let first = sources
            .first()
            .and_then(|p| p.file_name())
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| "archive".to_string());
        let stem = first.split('.').next().unwrap_or("archive").to_string();
        let ext = lnzip_core::model::default_ext(FORMATS[app.settings.default_format.min(2)].0);
        Self {
            archive: format!("{stem}{ext}"),
            format_idx: app.settings.add_format.min(FORMATS.len() - 1),
            level_idx: app.settings.add_level.min(LEVELS.len() - 1),
            volume_idx: app.settings.add_volume.min(VOLUMES.len() - 1),
            update_idx: app.settings.add_update.min(UPDATES.len() - 1),
            method_idx: app.settings.add_method.min(METHODS.len() - 1),
            dict_idx: app.settings.add_dict.min(DICTS.len() - 1),
            tab: 0,
            delete_after: app.settings.add_delete_after,
            sfx: app.settings.add_sfx,
            recovery: false,
            lock: false,
            solid: app.settings.add_solid,
            test_after: app.settings.add_test_after,
            recurse: app.settings.add_recurse,
            store_paths: app.settings.add_store_paths,
            exclude: String::new(),
            sources,
            base_dir,
            wizard,
            error: None,
        }
    }

    fn options(&self, password: Option<String>, sfx: Option<PathBuf>) -> AddOptions {
        AddOptions {
            excludes: self
                .exclude
                .split_whitespace()
                .map(|s| s.to_string())
                .collect(),
            format: FORMATS[self.format_idx].0.to_string(),
            level: [0u32, 1, 3, 5, 7, 9][self.level_idx.min(5)],
            method: METHODS[self.method_idx].to_string(),
            dict: DICT_7Z[self.dict_idx.min(4)].to_string(),
            password,
            encrypt_headers: true,
            solid: self.solid,
            volume: VOLUMES[self.volume_idx].1.map(|s| s.to_string()),
            sfx: if self.sfx { sfx } else { None },
            recurse: self.recurse,
            store_paths: self.store_paths,
            work_dir: Some(self.base_dir.clone()),
            update: self.update_idx as u8,
        }
    }
}

pub const DICT_7Z: [&str; 5] = ["64k", "1m", "16m", "64m", "256m"];

impl crate::state::Settings {
    pub fn default_level_to_index(&self) -> usize {
        AddOptions::level_to_index([0u32, 1, 3, 5, 7, 9][self.default_level.min(5)])
    }
}

pub fn draw(app: &mut App, ctx: &egui::Context, d: &mut AddDialog, rect: Rect) -> bool {
    let mut close = false;
    let mut do_ok = false;
    let mut open_setpw = false;

    crate::dialogs::ui_at(ctx, egui::Id::unique(("adddlg", rect.left() as i32)), rect, |ui| {
        let (body, x) = crate::dialogs::frame(ui, rect, "压缩文件名和参数");
        if x {
            close = true;
        }

        // 页签
        let tabrect = Rect::from_min_size(pos2(body.left(), body.top()), vec2(body.width(), 22.0));
        if let Some(i) = w::tabs(ui, tabrect, &["常规", "高级", "选项"], d.tab) {
            d.tab = i;
        }
        // 底部留出按钮行（23 + 上下留白），避免内容与按钮重叠
        let content = Rect::from_min_max(
            pos2(body.left(), tabrect.bottom() + 2.0),
            pos2(body.right(), body.bottom() - 31.0),
        );

        let lbl_w = 88.0;
        let edit_w = content.width() - lbl_w - 66.0;

        match d.tab {
            0 => {
                // 档案名 + 浏览
                let r0 = Rect::from_min_size(pos2(content.left(), content.top() + 4.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r0.left(), r0.center().y), "压缩文件名:", TEXT);
                let e0 = Rect::from_min_size(pos2(r0.left() + lbl_w, r0.top()), vec2(edit_w, 20.0));
                w::edit(ui, e0, "add-name", &mut d.archive, EditStyle::default());
                let b0 = Rect::from_min_size(pos2(e0.right() + 4.0, r0.top()), vec2(58.0, 20.0));
                if w::button(ui, b0, "浏览…", true, false).clicked() {
                    if let Some(p) = sys::pick_save_file("压缩文件名", &d.base_dir.clone(), &d.archive.clone()) {
                        d.archive = p.display().to_string();
                    }
                }
                // 档案格式
                let r1 = Rect::from_min_size(pos2(content.left(), r0.bottom() + 8.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r1.left(), r1.center().y), "档案格式:", TEXT);
                let c1 = Rect::from_min_size(pos2(r1.left() + lbl_w, r1.top()), vec2(120.0, 20.0));
                let fmt_items: Vec<String> = FORMATS.iter().map(|(n, _)| n.to_string()).collect();
                if let Some(i) = w::combo_box(ui, c1, "add-format", &fmt_items, d.format_idx, true) {
                    d.format_idx = i;
                    // 扩展名跟随格式
                    let stem = d.archive.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or_else(|| d.archive.clone());
                    d.archive = format!("{stem}{}", lnzip_core::model::default_ext(FORMATS[d.format_idx].0));
                }
                // 压缩方式
                let r2 = Rect::from_min_size(pos2(content.left(), r1.bottom() + 8.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r2.left(), r2.center().y), "压缩方式:", TEXT);
                let c2 = Rect::from_min_size(pos2(r2.left() + lbl_w, r2.top()), vec2(120.0, 20.0));
                let level_items: Vec<String> = LEVELS.iter().map(|s| s.to_string()).collect();
                if let Some(i) = w::combo_box(ui, c2, "add-level", &level_items, d.level_idx, true) {
                    d.level_idx = i;
                }
                // 分卷
                let r3 = Rect::from_min_size(pos2(content.left(), r2.bottom() + 8.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r3.left(), r3.center().y), "压缩分卷大小:", TEXT);
                let c3 = Rect::from_min_size(pos2(r3.left() + lbl_w, r3.top()), vec2(140.0, 20.0));
                let vol_items: Vec<String> = VOLUMES.iter().map(|(n, _)| n.to_string()).collect();
                if let Some(i) = w::combo_box(ui, c3, "add-volume", &vol_items, d.volume_idx, true) {
                    d.volume_idx = i;
                }
                // 更新方式
                let r4 = Rect::from_min_size(pos2(content.left(), r3.bottom() + 8.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r4.left(), r4.center().y), "更新方式:", TEXT);
                let c4 = Rect::from_min_size(pos2(r4.left() + lbl_w, r4.top()), vec2(180.0, 20.0));
                let upd_items: Vec<String> = UPDATES.iter().map(|s| s.to_string()).collect();
                if let Some(i) = w::combo_box(ui, c4, "add-update", &upd_items, d.update_idx, true) {
                    d.update_idx = i;
                }

                // 加密状态 + 设置密码
                let pwr = Rect::from_min_size(pos2(content.left(), r4.bottom() + 9.0), vec2(content.width(), 20.0));
                let ptxt = match &app.pw.session {
                    Some(_) => "加密：已设置密码（含文件名加密）",
                    None => "加密：未设置密码",
                };
                ui.painter().with_clip_rect(pwr).text(
                    pos2(pwr.left() + 4.0, pwr.center().y),
                    Align2::LEFT_CENTER,
                    ptxt,
                    font(),
                    if app.pw.session.is_some() { TEXT } else { TEXT_DISABLED },
                );
                let pb = Rect::from_min_size(pos2(pwr.right() - 96.0, pwr.top() + 1.0), vec2(90.0, 20.0));
                if w::button(ui, pb, "设置密码…", true, false).clicked() {
                    open_setpw = true;
                }

                // 档案选项
                let gb = Rect::from_min_max(
                    pos2(content.left(), pwr.bottom() + 6.0),
                    pos2(content.right(), content.bottom()),
                );
                w::groupbox(ui, gb, "压缩选项");
                let mut y = gb.top() + 14.0;
                for (label, on) in [
                    ("压缩后删除源文件", &mut d.delete_after),
                    ("创建自解压格式档案", &mut d.sfx),
                ] {
                    let r = Rect::from_min_size(pos2(gb.left() + 12.0, y), vec2(gb.width() - 24.0, 16.0));
                    if w::checkbox(ui, r, label, *on, true).clicked() {
                        *on = !*on;
                    }
                    y += 18.0;
                }
                // 7z 无对应能力：按 WinRAR 的置灰规则禁用，而不是留一个「可点但不生效」的空开关
                for (label, on) in [("添加恢复记录", &mut d.recovery), ("锁定压缩文件", &mut d.lock)] {
                    let r = Rect::from_min_size(pos2(gb.left() + 12.0, y), vec2(gb.width() - 24.0, 16.0));
                    let _ = w::checkbox(ui, r, label, *on, false);
                    y += 18.0;
                }
                for (label, on) in [
                    ("固实压缩档案", &mut d.solid),
                    ("测试压缩的文件", &mut d.test_after),
                ] {
                    let r = Rect::from_min_size(pos2(gb.left() + 12.0, y), vec2(gb.width() - 24.0, 16.0));
                    if w::checkbox(ui, r, label, *on, true).clicked() {
                        *on = !*on;
                    }
                    y += 18.0;
                }
            }
            1 => {
                let r1 = Rect::from_min_size(pos2(content.left(), content.top() + 8.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r1.left(), r1.center().y), "压缩方法:", TEXT);
                let c1 = Rect::from_min_size(pos2(r1.left() + lbl_w, r1.top()), vec2(140.0, 20.0));
                let method_items: Vec<String> = METHODS.iter().map(|s| s.to_string()).collect();
                if let Some(i) = w::combo_box(ui, c1, "add-method", &method_items, d.method_idx, FORMATS[d.format_idx].0 == "7z") {
                    d.method_idx = i;
                }
                let r2 = Rect::from_min_size(pos2(content.left(), r1.bottom() + 8.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r2.left(), r2.center().y), "字典大小:", TEXT);
                let c2 = Rect::from_min_size(pos2(r2.left() + lbl_w, r2.top()), vec2(140.0, 20.0));
                let dict_items: Vec<String> = DICTS.iter().map(|s| s.to_string()).collect();
                if let Some(i) = w::combo_box(ui, c2, "add-dict", &dict_items, d.dict_idx, FORMATS[d.format_idx].0 == "7z") {
                    d.dict_idx = i;
                }
                let ck1 = Rect::from_min_size(pos2(content.left() + 4.0, r2.bottom() + 12.0), vec2(260.0, 16.0));
                if w::checkbox(ui, ck1, "包含子文件夹（递归）", d.recurse, true).clicked() {
                    d.recurse = !d.recurse;
                }
                let ck2 = Rect::from_min_size(pos2(content.left() + 4.0, ck1.bottom() + 6.0), vec2(300.0, 16.0));
                if w::checkbox(ui, ck2, "保存完整路径", d.store_paths, true).clicked() {
                    d.store_paths = !d.store_paths;
                }
                let note = "提示：7z 的「固实压缩」可显著提高压缩率，但对随机解压不利。";
                ui.painter().with_clip_rect(content).text(
                    pos2(content.left() + 4.0, ck2.bottom() + 16.0),
                    Align2::LEFT_CENTER,
                    note,
                    font(),
                    TEXT_DISABLED,
                );
            }
            _ => {
                let r1 = Rect::from_min_size(pos2(content.left(), content.top() + 8.0), vec2(content.width(), 20.0));
                crate::dialogs::label(ui, pos2(r1.left(), r1.center().y), "排除文件:", TEXT);
                let e1 = Rect::from_min_size(pos2(r1.left() + lbl_w, r1.top()), vec2(r1.width() - lbl_w, 20.0));
                w::edit(ui, e1, "add-exclude", &mut d.exclude, EditStyle::default());
                ui.painter().with_clip_rect(content).text(
                    pos2(content.left() + 4.0, r1.bottom() + 14.0),
                    Align2::LEFT_CENTER,
                    "掩码用空格分隔，例如 *.tmp *.log",
                    font(),
                    TEXT_DISABLED,
                );
                // 源文件列表
                let sr = Rect::from_min_max(pos2(content.left(), r1.bottom() + 40.0), pos2(content.right(), content.bottom() - 2.0));
                w::groupbox(ui, sr, "要压缩的文件");
                let mut y = sr.top() + 14.0;
                for (i, s) in d.sources.iter().enumerate().take(10) {
                    let name = s
                        .strip_prefix(&d.base_dir)
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|_| s.display().to_string());
                    ui.painter().with_clip_rect(sr).text(
                        pos2(sr.left() + 10.0, y + i as f32 * 16.0),
                        Align2::LEFT_CENTER,
                        w::ellipsize(ui, &name, font(), sr.width() - 20.0),
                        font(),
                        TEXT,
                    );
                    y += 0.0;
                }
            }
        }

        if let Some(err) = &d.error {
            ui.painter().with_clip_rect(body).text(
                pos2(body.left() + 4.0, body.bottom() - 30.0),
                Align2::LEFT_CENTER,
                err.clone(),
                font(),
                Color32::from_rgb(0xB0, 0x1B, 0x1B),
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

    if open_setpw {
        app.open_set_password();
        return false;
    }
    if do_ok {
        // 记住这次的压缩参数
        app.settings.add_format = d.format_idx;
        app.settings.add_level = d.level_idx;
        app.settings.add_volume = d.volume_idx;
        app.settings.add_update = d.update_idx;
        app.settings.add_method = d.method_idx;
        app.settings.add_dict = d.dict_idx;
        app.settings.add_solid = d.solid;
        app.settings.add_sfx = d.sfx;
        app.settings.add_delete_after = d.delete_after;
        app.settings.add_test_after = d.test_after;
        app.settings.add_recurse = d.recurse;
        app.settings.add_store_paths = d.store_paths;
        let cfg = crate::sys::config_path();
        app.settings.save(&cfg);

        let name = d.archive.trim().to_string();
        if name.is_empty() {
            d.error = Some("请输入压缩文件名".into());
            return false;
        }
        let path = if name.contains('/') {
            PathBuf::from(&name)
        } else {
            d.base_dir.join(&name)
        };
        if path.exists() && app.archive.as_ref().map(|a| a.path != path).unwrap_or(true) {
            // 覆盖确认由 7z -y 直接处理（WinRAR 会先问，这里保持一致：直接替换）
        }
        let sfx_mod = app.seven.as_ref().and_then(|s| s.sfx_module());
        let opts = d.options(app.pw.session.clone(), sfx_mod);
        let sources = d.sources.clone();
        let post = crate::state::AddPost {
            delete_sources: if d.delete_after { sources.clone() } else { Vec::new() },
            test_after: d.test_after,
        };
        // 同名档案覆盖前必须确认（WinRAR 会问）
        if path.exists() {
            app.pending_add = Some((path.clone(), sources, opts, post));
            app.push_dialog(Dialog::Message(Box::new(
                crate::dialogs_misc::MessageBox::confirm(
                    "确认文件替换",
                    &format!("{} 已经存在。\n要替换它吗？", path.display()),
                    crate::dialogs_misc::MsgKind::ConfirmOverwrite,
                ),
            )));
            return true;
        }
        app.spawn_add_with_post(path, sources, opts, post);
        return true;
    }
    close
}

