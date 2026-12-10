//! 主窗口：六横带版面（标题栏 / 菜单栏 / 工具栏 / 导航栏 / 列表 / 状态栏）、
//! 弹出层、进度对话框、快捷键、窗口缩放。

use std::path::PathBuf;

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, StrokeKind, Ui};
use lnzip_ui::icons::ToolIcon;
use lnzip_ui::listview::{listview, ListRow};
use lnzip_ui::theme::*;
use lnzip_ui::widgets as w;
use lnzip_ui::widgets::{MenuItem, ToolButton};

use crate::menus::{self, Act};
use crate::state::{App, Dialog};
use crate::sys;

impl eframe::App for App {
    /// 窗口清屏色 = 窗口底色。不设的话未被绘制覆盖的边缘会露出默认黑色，
    /// 用户看到的就是"窗口四周一圈黑".
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.941, 0.941, 0.941, 1.0]
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_task(&ctx);
        if !self.has_modal() && self.task.is_none() {
            self.shortcuts(&ctx);
        }

        // 位置记录依赖每帧检查；窗口被 WM 拖动时我们收不到输入，定时唤醒一下
        ctx.request_repaint_after(std::time::Duration::from_millis(800));
        let full = ui.max_rect();
        self.window_rect = full;
        // 窗口管理器最大化/还原时同步我们的标记（双击标题栏、WM 快捷键都走这条）
        if let Some(m) = ctx.input(|i| i.viewport().maximized) {
            self.maximized = m;
        }

        // 窗口背景（曾经因为一次误删导致整窗黑底）
        ui.painter()
            .rect_filled(full, egui::CornerRadius::ZERO, FACE);

        // 窗口位置/拖动全部交给 window 模块
        crate::window::apply_pending(&ctx, self);
        crate::window::track_position(self, &ctx);

        if self.compact {
            // 轻量模式：窗口跟着当前对话框走，绝不裁剪对话框
            // （曾经把小面板锁死在 468×430，打开 524 宽的密码管理器就被切掉两边）
            let n = self.dialogs.len().max(1) as f32;
            let off = (n - 1.0) * 18.0;
            let want = if let Some(top) = self.dialogs.last() {
                let s = top.size();
                vec2(
                    (s.x + 20.0 + off).max(360.0),
                    (s.y + TITLEBAR_H + 16.0 + off).max(200.0),
                )
            } else if self.task.is_some() {
                // 进度内容 168 高 + 标题栏 + 上下留白，别留一大片空白
                vec2(460.0, TITLEBAR_H + 168.0 + 24.0)
            } else {
                vec2(468.0, 430.0)
            };
            if (full.width() - want.x).abs() > 2.0 || (full.height() - want.y).abs() > 2.0 {
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(want));
            }

            // 轻量模式：只显示一条标题与对话框本体（右键「解压」时不该弹整个主界面）
            let cap = Rect::from_min_size(full.min, vec2(full.width(), TITLEBAR_H));
            // 标题只写程序名：对话框自己已经有标题条，不重复
            let title = match self.dialogs.last() {
                Some(crate::state::Dialog::Extract(_)) => "Lnzip 解压".to_string(),
                Some(_) => "Lnzip".to_string(),
                None => "Lnzip".to_string(),
            };
            if w::caption_with_pointer(ui, cap, &title, None, true, false, &crate::sys::pointer_global) == w::CaptionHit::Close { self.close_compact(&ctx) }
            // 对话框在标题条以下居中
            self.window_rect =
                Rect::from_min_max(pos2(full.left(), full.top() + TITLEBAR_H), full.max);
            self.draw_menu_popup(&ctx);
            // 顺序很重要：先画进度（含遮挡层），再画对话框。
            // 反过来时，任务未及时清空会让进度遮挡层盖住对话框 —— 表现为
            // 「取消解压后再打开解压框，什么都点不了」（用户实测）。
            self.draw_progress(&ctx);
            self.draw_dialogs(&ctx);
            // 标题栏拖动（最上层，进度框/对话框开着也能拖）
            let _ = crate::window::handle_title(&ctx, full, crate::window::Kind::Compact, false);
            // 没有任务也没有对话框了就退出
            if self.task.is_none() && self.dialogs.is_empty() && !self.clipboard.is_some() {
                self.close_compact(&ctx);
            }
            if let Some(text) = self.clipboard.take() {
                ctx.copy_text(text);
            }
            return;
        }

        let mut acts: Vec<Act> = Vec::new();
        self.draw_main(ui, full, &mut acts);
        for a in acts {
            self.on_act(a);
        }

        if let Some(text) = self.clipboard.take() {
            ctx.copy_text(text);
        }
        self.draw_ctx_menu(&ctx);
        self.draw_menu_popup(&ctx);
        self.draw_path_popup(&ctx);
        // 同上：进度在对话框之下
        self.draw_progress(&ctx);
        self.draw_dialogs(&ctx);
        if crate::window::handle_title(&ctx, full, crate::window::Kind::Main, self.maximized)
            == crate::window::TitleAction::ToggleMax
        {
            self.maximized = !self.maximized;
            let m = self.maximized;
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(m));
        }
    }
}

impl App {
    // ---------------------------------------------------------------
    // 六横带
    // ---------------------------------------------------------------

    fn draw_main(&mut self, ui: &mut Ui, full: Rect, acts: &mut Vec<Act>) {
        self.resize_handles(ui, full);

        let mut y = full.top();

        // ---- 1 标题栏 ----
        let cap = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), TITLEBAR_H));
        let title = format!("{} - Lnzip", self.location_label());
        match w::caption_with_pointer(ui, cap, &title, None, false, self.maximized, &crate::sys::pointer_global) {
            w::CaptionHit::Close => self.request_quit(),
            w::CaptionHit::Min => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Minimized(true)),
            w::CaptionHit::Max => {
                self.maximized = !self.maximized;
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(self.maximized));
            }
            _ => {}
        }
        y += TITLEBAR_H;

        // ---- 2 菜单栏 ----
        let mrect = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), MENUBAR_H));
        let model = menus::build(self);
        let titles: Vec<&'static str> = model.iter().map(|m| m.title).collect();
        let open = w::menubar(ui, mrect, &titles, self.menu_open);
        self.menu_open = open;
        self.menu_model = model;
        y += MENUBAR_H;

        // ---- 3 工具栏 ----
        if self.settings.show_toolbar {
            let trect = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), TOOLBAR_H));
            let (buttons, btn_acts) = self.toolbar_model();
            if let Some(i) = w::toolbar(ui, trect, &buttons) {
                if let Some(a) = btn_acts.get(i) {
                    acts.push(*a);
                }
            }
            y += TOOLBAR_H;
        }

        // ---- 4 导航栏 ----
        let nrect = Rect::from_min_size(pos2(full.left(), y), vec2(full.width(), NAVBAR_H));
        self.nav_bar(ui, nrect);
        y += NAVBAR_H;

        // ---- 5 列表 ----
        let status_h = if self.settings.show_statusbar { STATUS_H } else { 0.0 };
        let list_area = Rect::from_min_max(
            pos2(full.left(), y),
            pos2(full.right(), full.bottom() - status_h),
        );
        let lrows: Vec<ListRow> = self.rows.iter().map(|r| r.to_list()).collect();
        let out = listview(ui, list_area, &lrows, &mut self.list, false);
        if out.sort_changed {
            self.sort_rows();
        }
        if out.cols_changed {
            self.settings.cols = self.list.cols;
        }
        if let Some(i) = out.activated {
            self.open_row(i);
        }
        if out.selection_changed {
            self.msg.clear();
        }
        if out.context.is_some() {
            // 右键：记住屏幕坐标，弹出上下文菜单（WinRAR 的右键菜单）
            if let Some(pos) = ui.input(|i| i.pointer.interact_pos()) {
                self.ctx_menu = Some((pos, out.context.unwrap_or(0)));
            }
        }
        // 双击空白 / 右键空白
        if out.clicked && out.context.is_none() {
            // 无操作，保留 WinRAR 的「点空白取消选择」行为
        }

        // ---- 帧耗时看门狗 ----
        // 单帧超过 5 秒说明某一层在阻塞（锁/同步 X 调用/大 I-O），
        // 打印出来便于定位；正常情况不会触发。
        if let Some(t0) = self.frame_started_at.get() {
            let dt = t0.elapsed();
            if dt.as_secs_f32() > 5.0 {
                eprintln!(
                    "[frame] 单帧耗时 {:.1}s（dialogs={} task={}）",
                    dt.as_secs_f32(),
                    self.dialogs.len(),
                    self.task.is_some()
                );
            }
        }

        // ---- 6 状态栏 ----
        if self.settings.show_statusbar {
            let srect = Rect::from_min_size(
                pos2(full.left(), full.bottom() - STATUS_H),
                vec2(full.width(), STATUS_H),
            );
            let [p1, p2, p3] = self.status_parts();
            w::statusbar(
                ui,
                srect,
                &[
                    (p1.as_str(), f32::INFINITY),
                    (p2.as_str(), 96.0),
                    (p3.as_str(), f32::INFINITY),
                ],
            );
        }
    }

    /// 轻量模式收尾：直接关窗口（不写设置、不退出进程外的东西）
    fn close_compact(&mut self, ctx: &egui::Context) {
        if let Some(t) = &self.task {
            t.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn request_quit(&mut self) {
        self.settings.cols = self.list.cols;
        self.settings.view = self.list.view;
        self.settings.save(&sys::config_path());
        self.pw.save();
        std::process::exit(0);
    }

    // ---------------------------------------------------------------
    // 工具栏模型
    // ---------------------------------------------------------------

    fn toolbar_model(&self) -> (Vec<ToolButton>, Vec<Act>) {
        let in_arc = self.archive.is_some();
        let has_rows = !self.rows.is_empty();
        let sfx_ok = self.seven.as_ref().and_then(|s| s.sfx_module()).is_some();
        // 「测试」对任何档案都可用：档案已打开，或选中了压缩文件（7z t 直接可跑）
        let can_test = in_arc
            || self
                .list
                .sel
                .iter()
                .filter_map(|&i| self.rows.get(i))
                .any(|r| !r.is_dir && lnzip_ui::icons::looks_like_archive(&r.name));
        let mut b: Vec<ToolButton> = Vec::new();
        let mut a: Vec<Act> = Vec::new();

        b.push(ToolButton::new(ToolIcon::Add, "添加"));
        a.push(Act::TbAdd);
        b.push(ToolButton::new(ToolIcon::ExtractTo, "解压到"));
        a.push(Act::TbExtract);
        b.push(if can_test {
            ToolButton::new(ToolIcon::Test, "测试")
        } else {
            ToolButton::new(ToolIcon::Test, "测试").off()
        });
        a.push(Act::TbTest);
        b.push(ToolButton::new(ToolIcon::View, "查看"));
        a.push(Act::TbView);
        a.push(Act::TbDelete);

        b.push(ToolButton::new(ToolIcon::Find, "查找").sep());
        a.push(Act::TbFind);
        b.push(ToolButton::new(ToolIcon::Info, "信息").sep());
        a.push(Act::TbInfo);
        b.push(ToolButton::new(ToolIcon::Estimate, "估计"));
        a.push(Act::TbEstimate);
        b.push(if sfx_ok && has_rows {
            ToolButton::new(ToolIcon::Sfx, "SFX")
        } else {
            ToolButton::new(ToolIcon::Sfx, "SFX").off()
        });
        a.push(Act::TbSfx);
        (b, a)
    }

    // ---------------------------------------------------------------
    // 导航栏：向上按钮 + 路径下拉框
    // ---------------------------------------------------------------

    fn nav_bar(&mut self, ui: &mut Ui, rect: Rect) {
        let p = ui.painter().with_clip_rect(rect);
        p.rect_filled(rect, egui::CornerRadius::ZERO, FACE);
        w::hline(&p, rect.left(), rect.right(), rect.bottom() - 1.0, SHADOW);

        let up = Rect::from_min_size(pos2(rect.left() + 2.0, rect.center().y - 11.0), vec2(24.0, 22.0));
        let can_up = self.archive.is_some() || self.cwd.parent().is_some();
        let id = ui.make_persistent_id("navbarup");
        let resp = ui.interact(up, id, if can_up { Sense::click() } else { Sense::hover() });
        if resp.is_pointer_button_down_on() && can_up {
            w::pressed(&p, up, FACE_PRESSED);
        } else {
            w::raised(&p, up, FACE);
        }
        lnzip_ui::icons::paint_tool(&p.with_clip_rect(up), up.shrink(3.0), ToolIcon::Up);
        if !can_up {
            p.rect_filled(up.shrink(1.0), egui::CornerRadius::ZERO, Color32::from_white_alpha(140));
        }
        if resp.clicked() && can_up {
            self.go_up();
        }

        // 地址栏：可编辑输入框 + 右侧下拉箭头（与 WinRAR 一致）
        let row = Rect::from_min_size(
            pos2(up.right() + 4.0, rect.center().y - 10.0),
            vec2((rect.right() - up.right() - 8.0).max(60.0), 20.0),
        );
        let arrow = Rect::from_min_size(pos2(row.right() - 20.0, row.top()), vec2(20.0, 20.0));
        let edit_rect = Rect::from_min_size(row.min, vec2((row.width() - 20.0).max(40.0), row.height()));
        self.path_combo_rect = row;

        // 未聚焦时把文本同步成当前位置（用户正在输入时不动它）
        let focused = ui.memory(|m| m.has_focus(ui.make_persistent_id(("clsedit", "pathbar"))));
        if !focused {
            let label = self.location_label();
            if self.path_input != label {
                self.path_input = label;
            }
        }
        let resp = w::edit(ui, edit_rect, "pathbar", &mut self.path_input, Default::default());
        // 回车：目录就跳转，文件就打开
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let p = PathBuf::from(self.path_input.trim());
            if p.is_dir() {
                self.navigate_to(p);
            } else if p.is_file() && lnzip_ui::icons::looks_like_archive(&p.display().to_string()) {
                self.open_archive(p);
            } else {
                self.msg = "路径不存在".to_string();
            }
        }
        if resp.clicked() && ui.input(|i| i.modifiers.ctrl) {
            // Ctrl+点击：全选文本，方便直接改
            ui.memory_mut(|m| m.request_focus(ui.make_persistent_id(("clsedit", "pathbar"))));
        }

        // 下拉箭头：与其它下拉框完全一致的灰色凸起按钮（按下陷下去），
        // 别自作主张改成白底——用户口径：只有**列表**要白，按钮保持标准样式。
        let aid = ui.make_persistent_id("pathbararrow");
        let aresp = ui.interact(arrow, aid, Sense::click());
        {
            let p = ui.painter().with_clip_rect(arrow.expand(1.0));
            if aresp.is_pointer_button_down_on() {
                w::pressed(&p, arrow, lnzip_ui::theme::FACE_PRESSED);
            } else {
                w::raised(&p, arrow, lnzip_ui::theme::FACE);
            }
            let c = arrow.center();
            p.add(egui::Shape::convex_polygon(
                vec![
                    pos2(c.x - 3.5, c.y - 1.5),
                    pos2(c.x + 3.5, c.y - 1.5),
                    pos2(c.x, c.y + 2.5),
                ],
                lnzip_ui::theme::TEXT,
                egui::Stroke::NONE,
            ));
        }
        if aresp.clicked() {
            self.path_popup_open = !self.path_popup_open;
        }
    }

    // ---------------------------------------------------------------
    // 菜单弹出层
    // ---------------------------------------------------------------

    fn draw_menu_popup(&mut self, ctx: &egui::Context) {
        // 二级子菜单（最近档案 / 文件列表）
        if let Some((owner, items)) = &self.submenu {
            let owner = *owner;
            let items: Vec<(MenuItem, Act)> = items.clone();
            let labels: Vec<MenuItem> = items.iter().map(|(m, _)| m.clone()).collect();
            let geom = w::menu_geom_ui(ctx, &labels);
            let anchor = self.menu_anchor(owner);
            let pos = pos2(anchor.right() - 10.0, anchor.bottom());
            let id = egui::Id::unique("submenu_popup");
            let mut clicked: Option<Act> = None;
            let mut hover: Option<usize> = None;
            let rect = w::popup_panel(ctx, id, pos, vec2(geom.width.max(180.0), geom.height), |_, _r| {});
            let _ = rect;
            // 在面板上画条目
            let panel = egui::Rect::from_min_size(pos, vec2(geom.width.max(180.0), geom.height));
            let hot = ctx.input(|i| i.pointer.hover_pos()).and_then(|hp| {
                if !panel.contains(hp) {
                    return None;
                }
                let rel = (hp.y - panel.top() - 2.0).max(0.0);
                Some((rel / MENU_POPUP_ITEM_H) as usize)
            });
            let _ = &mut hover;
            egui::Area::new(egui::Id::unique("submenu_items"))
                .order(egui::Order::Foreground)
                .fade_in(false)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    ui.set_clip_rect(panel.expand(4.0));
                    ui.allocate_space(panel.size());
                    if let Some(i) = w::menu_popup_owned(ui, panel, &labels, hot) {
                        if let Some((_, a)) = items.get(i) {
                            clicked = Some(*a);
                        }
                    }
                });
            if let Some(a) = clicked {
                self.submenu = None;
                self.menu_open = None;
                self.on_act(a);
            }
            // 点击面板外关闭
            if let Some(c) = w::any_click(ctx) {
                if !panel.expand(4.0).contains(c) {
                    self.submenu = None;
                }
            }
            return;
        }

        let Some(idx) = self.menu_open else { return };
        let Some(def) = self.menu_model.get(idx) else { return };
        let labels: Vec<MenuItem> = def.items.iter().map(|(m, _)| m.clone()).collect();
        let geom = w::menu_geom_ui(ctx, &labels);
        let anchor = self.menu_anchor(idx);
        let pos = pos2(anchor.left(), anchor.bottom());
        let panel = Rect::from_min_size(pos, vec2(geom.width, geom.height));
        let hot = ctx.input(|i| i.pointer.hover_pos()).and_then(|hp| {
            if !panel.contains(hp) {
                return None;
            }
            let rel = (hp.y - panel.top() - 2.0).max(0.0);
            Some((rel / MENU_POPUP_ITEM_H) as usize)
        });
        let mut clicked: Option<usize> = None;
        egui::Area::new(egui::Id::unique("menubar_popup"))
            .order(egui::Order::Foreground)
                .fade_in(false)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_clip_rect(panel.expand(4.0));
                ui.allocate_space(panel.size());
                let p = ui.painter().with_clip_rect(panel.expand(4.0));
                p.rect_filled(panel.translate(vec2(2.0, 2.0)), egui::CornerRadius::ZERO, Color32::from_black_alpha(48));
                p.rect_filled(panel, egui::CornerRadius::ZERO, FACE);
                p.rect_stroke(
                    panel,
                    egui::CornerRadius::ZERO,
                    Stroke::new(1.0, SHADOW),
                    StrokeKind::Inside,
                );
                clicked = w::menu_popup_compact(ui, panel, &labels, hot);
            });

        if let Some(i) = clicked {
            if let Some((item, act)) = def.items.get(i) {
                if item.submenu {
                    let sub = match *act {
                        Act::Recent(_) => menus::recent_menu(self),
                        _ => menus::filelist_menu(self),
                    };
                    self.submenu = Some((idx, sub));
                    return;
                }
                let act = *act;
                self.menu_open = None;
                self.on_act(act);
            }
        }
        // 点外部关闭
        if let Some(c) = w::any_click(ctx) {
            let in_bar = self.menu_bar_rect_gap(c);
            if !panel.expand(2.0).contains(c) && !in_bar {
                self.menu_open = None;
            }
        }
        // Esc 关闭
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.menu_open = None;
            self.submenu = None;
        }
    }

    /// 右键上下文菜单（列表）
    fn draw_ctx_menu(&mut self, ctx: &egui::Context) {
        let Some((pos, _row)) = self.ctx_menu else { return };
        let in_arc = self.archive.is_some();
        let has_sel = !self.list.sel.is_empty();
        let rows = self.selected_rows();
        let is_archive_file = rows
            .iter()
            .any(|r| !r.is_dir && lnzip_ui::icons::looks_like_archive(&r.name));
        let can_extract = in_arc || is_archive_file;
        let can_test = in_arc || is_archive_file;

        let mut items: Vec<(MenuItem, Option<Act>)> = Vec::new();
        items.push((MenuItem::item("解压到…", "Alt+X"), Some(Act::TbExtract)));
        let mut here = MenuItem::item("解压到当前文件夹", "");
        if !can_extract {
            here = here.off();
        }
        items.push((here, Some(Act::ExtractHere)));
        let mut test = MenuItem::item("测试压缩文件", "Alt+T");
        if !can_test {
            test = test.off();
        }
        items.push((test, Some(Act::TbTest)));
        items.push((MenuItem::item("查看", "Alt+V"), Some(Act::TbView)));
        items.push((MenuItem::sep(), None));
        items.push((MenuItem::item("添加到压缩文件…", "Alt+A"), Some(Act::TbAdd)));
        // 压缩软件不提供删除接口（事故后的硬规矩）
        let mut cp = MenuItem::item("复制路径", "");
        if !has_sel {
            cp = cp.off();
        }
        items.push((cp, Some(Act::CopyPath)));
        items.push((MenuItem::item("信息…", "Ctrl+I"), Some(Act::TbInfo)));
        items.push((MenuItem::item("打开所在文件夹", ""), Some(Act::OpenInFolder)));

        let labels: Vec<MenuItem> = items.iter().map(|(m, _)| m.clone()).collect();
        let geom = w::menu_geom_compact(ctx, &labels);
        let panel = Rect::from_min_size(pos, vec2(geom.width, geom.height));
        let hot = ctx.input(|i| i.pointer.hover_pos()).and_then(|hp| {
            if !panel.contains(hp) {
                return None;
            }
            Some(((hp.y - panel.top() - 2.0).max(0.0) / MENU_POPUP_ITEM_H) as usize)
        });
        let mut picked: Option<usize> = None;
        egui::Area::new(egui::Id::unique("ctx_menu"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_clip_rect(panel.expand(6.0));
                ui.allocate_space(panel.size());
                let p = ui.painter().with_clip_rect(panel.expand(6.0));
                p.rect_filled(panel.translate(vec2(2.0, 2.0)), egui::CornerRadius::ZERO, Color32::from_black_alpha(48));
                p.rect_filled(panel, egui::CornerRadius::ZERO, FACE);
                p.rect_stroke(
                    panel,
                    egui::CornerRadius::ZERO,
                    Stroke::new(1.0, SHADOW),
                    StrokeKind::Inside,
                );
                picked = w::menu_popup_compact(ui, panel, &labels, hot);
            });

        if let Some(i) = picked {
            self.ctx_menu = None;
            if let Some((_, Some(act))) = items.get(i) {
                let act = *act;
                self.on_act(act);
            }
        } else if let Some(c) = w::any_click(ctx) {
            if !panel.expand(2.0).contains(c) {
                self.ctx_menu = None;
            }
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.ctx_menu = None;
        }
    }

    /// 菜单栏锚点（用于定位弹出层）
    fn menu_anchor(&self, idx: usize) -> Rect {
        let full = self.window_rect;
        let y = full.top() + TITLEBAR_H;
        let mut x = full.left() + 4.0;
        let font = font();
        for (i, m) in self.menu_model.iter().enumerate() {
            let wdt = text_measure(m.title, font.clone()) + MENU_ITEM_PAD_X * 2.0;
            if i == idx {
                return Rect::from_min_size(pos2(x, y), vec2(wdt, MENUBAR_H));
            }
            x += wdt;
        }
        Rect::from_min_size(pos2(x, y), vec2(60.0, MENUBAR_H))
    }

    fn menu_bar_rect_gap(&self, pos: egui::Pos2) -> bool {
        let full = self.window_rect;
        Rect::from_min_size(pos2(full.left(), full.top() + TITLEBAR_H), vec2(full.width(), MENUBAR_H))
            .contains(pos)
    }

    // ---------------------------------------------------------------
    // 路径下拉（历史）
    // ---------------------------------------------------------------

    fn draw_path_popup(&mut self, ctx: &egui::Context) {
        if !self.path_popup_open {
            return;
        }
        let full = self.window_rect;
        let y = full.top() + TITLEBAR_H + MENUBAR_H
            + if self.settings.show_toolbar { TOOLBAR_H } else { 0.0 };
        let _ = y;
        // 与地址栏控件严格对齐：左边界 = 输入框左边，宽度 = 整行（含箭头）
        let row = self.path_combo_rect;
        let pos = pos2(row.left(), row.bottom() + 1.0);
        let items: Vec<PathBuf> = self
            .history
            .iter()
            .rev()
            .take(12)
            .cloned()
            .collect();
        let mut labels: Vec<MenuItem> = items
            .iter()
            .map(|p| MenuItem::item(p.display().to_string(), ""))
            .collect();
        if labels.is_empty() {
            labels.push(MenuItem::disabled("（空）"));
        }
        // 无勾号场景：用 compact 版，左边不留 22px 的勾号空档
        let geom = w::menu_geom_compact(ctx, &labels);
        let width = if row.width() > 40.0 { row.width() } else { 260.0 };
        let panel = Rect::from_min_size(pos, vec2(width, geom.height));
        let hot = ctx.input(|i| i.pointer.hover_pos()).and_then(|hp| {
            if !panel.contains(hp) {
                return None;
            }
            Some(((hp.y - panel.top() - 2.0).max(0.0) / MENU_POPUP_ITEM_H) as usize)
        });
        let mut clicked = None;
        egui::Area::new(egui::Id::unique("path_popup"))
            .order(egui::Order::Foreground)
                .fade_in(false)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_clip_rect(panel.expand(4.0));
                ui.allocate_space(panel.size());
                let names: Vec<String> = labels.iter().map(|l| l.label.clone()).collect();
                clicked = w::popup_list(ui, panel, &names, hot);
            });
        if let Some(i) = clicked {
            if let Some(p) = items.get(i).cloned() {
                self.navigate_to(p);
            }
            self.path_popup_open = false;
        }
        if let Some(c) = w::any_click(ctx) {
            // 打开它的那一下点击本身就在外面 —— 必须排除地址栏控件区域，
            // 否则弹层刚打开就被自己关掉（用户看到的是"一闪"）。
            if !panel.expand(2.0).contains(c) && !self.path_combo_rect.contains(c) {
                self.path_popup_open = false;
            }
        }
    }

    // ---------------------------------------------------------------
    // 对话框栈
    // ---------------------------------------------------------------

    fn draw_dialogs(&mut self, ctx: &egui::Context) {
        // 点击命中诊断（LNZIP_CLICK_DEBUG=1 时生效）：打印每次点击落在哪一层，
        // 用来判断"对话框点不动"是被谁挡住了。
        if std::env::var_os("LNZIP_CLICK_DEBUG").is_some() {
            if let Some(p) = ctx.input(|i| i.pointer.interact_pos()) {
                if ctx.input(|i| i.pointer.any_click()) {
                    eprintln!(
                        "[click] ({:.0},{:.0}) layer={:?} dialogs={}",
                        p.x,
                        p.y,
                        ctx.layer_id_at(p),
                        self.dialogs.len()
                    );
                }
            }
        }
        // 先清掉占位空对话框：绘制循环用 `mem::replace(..., Dialog::None)` 占位，
        // 一旦某帧中途出岔子（push 新对话框后又提前 return 等），栈里会残留
        // 一个 Dialog::None —— 它会一直占着 `has_modal()`（快捷键全禁用），
        // 遮挡层又把输入全吃掉：表现为「密码框粘贴不了、路径下拉一闪就没、
        // 输入框打不进字」（用户实测）。
        if self.dialogs.iter().any(|d| matches!(d, Dialog::None)) {
            if std::env::var_os("LNZIP_DEBUG").is_some() {
                eprintln!("[dialogs] 发现空对话框占位，已清理（栈深 {}）", self.dialogs.len());
            }
            self.dialogs.retain(|d| !matches!(d, Dialog::None));
        }
        if self.dialogs.is_empty() {
            return;
        }
        if !self.compact {
            // 非紧凑模式：每个对话框是独立的 OS 窗口（模块见 dlgwin.rs）
            crate::dlgwin::show_all(self, ctx);
            return;
        }
        let full = self.window_rect;
        let n = self.dialogs.len();
        // 底部遮罩，让被覆盖的主窗口变暗（WinRAR 模态对话框不暗化，此处保持一致：不暗化）
        // 关闭时**要按索引弹**，不能 pop 最后一个：对话框在自己的 draw 里可能
        // 又 push 一个对话框（例如解压框点确定 → 推「覆盖确认」），此时栈深已变，
        // pop() 会弹掉刚推入的那个，原对话框留在栈里 —— 用户看到的就是
        // 「点确定毫无反应」（实测于 RAR 解压到冲突目录）。
        let mut close_idx: Option<usize> = None;
        if std::env::var_os("LNZIP_DEBUG").is_some() {
            let names: Vec<&str> = self.dialogs.iter().map(|d| d.title()).collect();
            eprintln!("[dialogs] n={n} {names:?}");
        }
        for i in 0..n {
            let is_top = i + 1 == n;
            let mut dlg = std::mem::replace(&mut self.dialogs[i], Dialog::None);
            // 窗口比对话框还小时按窗口缩，否则右下的按钮会跑到窗外点不到
            let mut size = dlg.size();
            size.x = size.x.min(full.width() - 8.0).max(200.0);
            size.y = size.y.min(full.height() - 8.0).max(120.0);
            let stack_off = (n - 1 - i) as f32 * 18.0;
            let base = pos2(
                full.center().x - size.x / 2.0 + stack_off,
                full.center().y - size.y / 2.0 + stack_off,
            );

            // 拖动对话框标题条：**先更新偏移、后算位置**。
            // 之前是"先画、后改"，画面永远慢指针一帧，快速拖动看起来就是闪。
            if is_top {
                let active_id = egui::Id::unique(("dlg-drag-active", self.dialog_gen));
                let pointer0_id = egui::Id::unique(("dlg-drag-ptr0", self.dialog_gen));
                let offset0_id = egui::Id::unique(("dlg-drag-off0", self.dialog_gen));
                let (pressed, down, ptr) = ctx.input(|i| {
                    (
                        i.pointer.primary_pressed(),
                        i.pointer.primary_down(),
                        // interact_pos() 在某些帧返回 None（指针在窗口外/合成器中间态），
                        // 用 latest_pos() 兜底，否则那一帧对话框停在原地、下一帧再跳 → 看起来在闪。
                        i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()),
                    )
                });
                let active: bool = ctx.data(|d| d.get_temp(active_id).unwrap_or(false));
                let cur_off = crate::dialogs::dlg_offset(ctx);
                let cap = Rect::from_min_size(
                    pos2(base.x + cur_off.x, base.y + cur_off.y),
                    vec2(size.x, crate::dialogs::DLG_CAPTION_H),
                );
                let on_close = ptr.map(|p| p.x > cap.right() - 34.0).unwrap_or(true);

                if !down {
                    ctx.data_mut(|d| d.remove_temp::<bool>(active_id));
                } else if pressed && !active {
                    if let Some(p) = ptr {
                        if cap.contains(p) && !on_close {
                            ctx.data_mut(|d| {
                                d.insert_temp(active_id, true);
                                d.insert_temp(pointer0_id, p);
                                d.insert_temp(offset0_id, cur_off);
                            });
                        }
                    }
                } else if active {
                    #[cfg(debug_assertions)]
                    {}
                    // 用固定节拍（约 120Hz 上限）而不是"立刻再画"：
                    // request_repaint() 会形成不受控的高频重绘循环，
                    // 把画面以杂乱节奏推给合成器，移动中看起来就是闪。
                    ctx.request_repaint_after(std::time::Duration::from_millis(8));
                    let st = ctx
                        .data(|d| d.get_temp::<egui::Pos2>(pointer0_id))
                        .zip(ctx.data(|d| d.get_temp::<egui::Vec2>(offset0_id)));
                    if let (Some((p0, off0)), Some(p)) = (st, ptr) {
                        let want = off0 + (p - p0);
                        // 夹进窗口：纯函数（同样指针位置 → 同样偏移），不会来回弹
                        let clamped = egui::Vec2::new(
                            (base.x + want.x)
                                .clamp(full.left(), (full.right() - size.x).max(full.left()))
                                - base.x,
                            (base.y + want.y)
                                .clamp(full.top(), (full.bottom() - size.y).max(full.top()))
                                - base.y,
                        );
                        if std::env::var_os("LNZIP_DEBUG").is_some() {
                            eprintln!(
                                "[dlg-drag] gen={} ptr=({:.0},{:.0}) off=({:.0},{:.0})",
                                self.dialog_gen, p.x, p.y, clamped.x, clamped.y
                            );
                        }
                        let clamped = egui::Vec2::new(clamped.x.round(), clamped.y.round());
                        crate::dialogs::set_dlg_offset(ctx, clamped);
                    }
                }
            }

            // 用**最新**偏移算位置：同一帧到位，没有一帧延迟
            let drag_off = if is_top {
                crate::dialogs::dlg_offset(ctx)
            } else {
                egui::Vec2::ZERO
            };
            let pos = pos2(base.x + drag_off.x, base.y + drag_off.y);
            // 取整到整数像素：小数位置会让每帧的文字/边框抗锯齿都不一样，
            // 看上去就是"文字在闪"，而截屏每一帧都正常（用户实测：截屏抓不到）。
            let clamped = pos2(
                pos
                    .x
                    .clamp(full.left(), (full.right() - size.x).max(full.left()))
                    .round(),
                pos
                    .y
                    .clamp(full.top(), (full.bottom() - size.y).max(full.top()))
                    .round(),
            );
            let rect = Rect::from_min_size(clamped, size);

            // 紧凑模式窗口里只有对话框，不需要遮挡层（遮挡层会抢输入）
            let compact = self.compact;
            let closed = crate::dialogs::draw(self, ctx, &mut dlg, rect, is_top, compact);
            self.dialogs[i] = dlg;
            if closed {
                close_idx = Some(i);
            }
        }
        if let Some(i) = close_idx {
            if i < self.dialogs.len() {
                self.dialogs.remove(i);
            }
        }
    }

    // ---------------------------------------------------------------
    // 进度对话框
    // ---------------------------------------------------------------

    fn draw_progress(&mut self, ctx: &egui::Context) {
        let Some(task) = &self.task else { return };
        if task.backgrounded {
            return;
        }
        let full = self.window_rect;
        let size = vec2(440.0, 168.0);
        let pos = pos2(full.center().x - size.x / 2.0, full.center().y - size.y / 2.0);
        let rect = Rect::from_min_size(pos, size);

        // 同样只挡标题栏以下：解压/压缩进行中也要能拖窗口
        let block = Rect::from_min_max(
            pos2(full.left(), full.top() + lnzip_ui::theme::TITLEBAR_H),
            full.max,
        );
        egui::Area::new(egui::Id::unique("progress_blocker"))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(block.min)
            .show(ctx, |ui| {
                ui.allocate_rect(block, Sense::click_and_drag());
            });

        let title = format!("{} {}", task.title, task.target);
        let pct = task.pct;
        let item = task.item.clone();
        let elapsed = task.elapsed();
        let total_hint = task.total_hint;
        let log = task.log.last().cloned().unwrap_or_default();

        let mut do_cancel = false;
        let mut do_background = false;

        egui::Area::new(egui::Id::unique("progress_dlg"))
            .order(egui::Order::Foreground)
                .fade_in(false)
            .fixed_pos(pos)
            .show(ctx, |ui| {
                ui.set_clip_rect(rect.expand(6.0));
                ui.allocate_space(size);
                let p = ui.painter().with_clip_rect(rect.expand(6.0));
                // 投影 + 面板
                p.rect_filled(rect.translate(vec2(3.0, 3.0)), egui::CornerRadius::ZERO, Color32::from_black_alpha(60));
                w::raised(&p, rect, FACE);
                // 标题条
                let cap = Rect::from_min_size(rect.min, vec2(rect.width(), DLG_CAPTION_H));
                p.rect_filled(cap, egui::CornerRadius::ZERO, CAPTION_BG);
                w::hline(&p, cap.left(), cap.right(), cap.bottom() - 1.0, SHADOW);
                p.text(
                    pos2(cap.left() + 8.0, cap.center().y),
                    Align2::LEFT_CENTER,
                    w::ellipsize(ui, &title, font(), cap.width() - 16.0),
                    font(),
                    TEXT,
                );
                // 当前条目（WinRAR 的解压进度框就是一行文件名，没有黑底块；
                // 黑底是另一个"命令输出"窗口的东西，别混进来）
                p.text(
                    pos2(rect.left() + 12.0, rect.top() + DLG_CAPTION_H + 14.0),
                    Align2::LEFT_CENTER,
                    w::ellipsize(ui, &item, font(), rect.width() - 24.0),
                    font(),
                    TEXT,
                );
                // 进度条
                let bar = Rect::from_min_size(
                    pos2(rect.left() + 12.0, rect.top() + DLG_CAPTION_H + 30.0),
                    vec2(rect.width() - 24.0, 16.0),
                );
                w::progress(&p, bar, pct as f32 / 100.0);
                p.text(
                    bar.center(),
                    Align2::CENTER_CENTER,
                    format!("{pct}%"),
                    font(),
                    Color32::from_rgb(0x20, 0x20, 0x20),
                );
                // 统计行
                let done_bytes = total_hint * pct as u64 / 100;
                let speed = if elapsed > 0.3 { done_bytes as f64 / elapsed as f64 } else { 0.0 };
                let eta = if speed > 1.0 {
                    let rest = total_hint.saturating_sub(done_bytes) as f64 / speed;
                    format!("{}:{:02}", (rest as u64) / 60, (rest as u64) % 60)
                } else {
                    "--:--".to_string()
                };
                let stat = format!(
                    "已处理 {} / {}     速度 {}/秒     剩余 {}",
                    lnzip_core::model::format_bytes_compact(done_bytes),
                    lnzip_core::model::format_bytes_compact(total_hint),
                    lnzip_core::model::format_bytes_compact(speed as u64),
                    eta
                );
                p.text(
                    pos2(rect.left() + 12.0, bar.bottom() + 12.0),
                    Align2::LEFT_CENTER,
                    stat,
                    font(),
                    TEXT,
                );
                if !log.is_empty() {
                    p.text(
                        pos2(rect.left() + 12.0, bar.bottom() + 30.0),
                        Align2::LEFT_CENTER,
                        w::ellipsize(ui, &log, font(), rect.width() - 24.0),
                        font(),
                        TEXT_DISABLED,
                    );
                }
                // 按钮
                let by = rect.bottom() - 8.0 - DLG_BTN_H;
                let bg = w::button(
                    ui,
                    Rect::from_min_size(pos2(rect.left() + 12.0, by), vec2(90.0, DLG_BTN_H)),
                    "后台",
                    true,
                    false,
                );
                if bg.clicked() {
                    do_background = true;
                }
                let cg = w::button(
                    ui,
                    Rect::from_min_size(pos2(rect.right() - 12.0 - DLG_BTN_W, by), vec2(DLG_BTN_W, DLG_BTN_H)),
                    "取消",
                    true,
                    false,
                );
                if cg.clicked() {
                    do_cancel = true;
                }
            });

        if do_background {
            if let Some(t) = &mut self.task {
                t.backgrounded = true;
            }
        }
        if do_cancel {
            if let Some(t) = &self.task {
                t.cancel.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            self.cancel_requested_at = Some(std::time::Instant::now());
        }
    }

    // ---------------------------------------------------------------
    // 窗口缩放（无系统装饰时手动实现）
    // ---------------------------------------------------------------

    fn resize_handles(&mut self, ui: &mut Ui, full: Rect) {
        let m = 5.0;
        let zones: [(Rect, egui::viewport::ResizeDirection, egui::CursorIcon); 8] = [
            (
                Rect::from_min_max(full.left_top(), pos2(full.right(), full.top() + m)),
                egui::viewport::ResizeDirection::North,
                egui::CursorIcon::ResizeVertical,
            ),
            (
                Rect::from_min_max(pos2(full.left(), full.bottom() - m), full.right_bottom()),
                egui::viewport::ResizeDirection::South,
                egui::CursorIcon::ResizeVertical,
            ),
            (
                Rect::from_min_max(full.left_top(), pos2(full.left() + m, full.bottom())),
                egui::viewport::ResizeDirection::West,
                egui::CursorIcon::ResizeHorizontal,
            ),
            (
                Rect::from_min_max(pos2(full.right() - m, full.top()), full.right_bottom()),
                egui::viewport::ResizeDirection::East,
                egui::CursorIcon::ResizeHorizontal,
            ),
            (
                Rect::from_min_max(full.left_top(), pos2(full.left() + m, full.top() + m)),
                egui::viewport::ResizeDirection::NorthWest,
                egui::CursorIcon::ResizeNwSe,
            ),
            (
                Rect::from_min_max(pos2(full.right() - m, full.top()), pos2(full.right(), full.top() + m)),
                egui::viewport::ResizeDirection::NorthEast,
                egui::CursorIcon::ResizeNeSw,
            ),
            (
                Rect::from_min_max(pos2(full.left(), full.bottom() - m), pos2(full.left() + m, full.bottom())),
                egui::viewport::ResizeDirection::SouthWest,
                egui::CursorIcon::ResizeNeSw,
            ),
            (
                Rect::from_min_max(pos2(full.right() - m, full.bottom() - m), full.right_bottom()),
                egui::viewport::ResizeDirection::SouthEast,
                egui::CursorIcon::ResizeNwSe,
            ),
        ];
        for (i, (r, dir, cur)) in zones.iter().enumerate() {
            let id = ui.make_persistent_id(("resize", i));
            let resp = ui.interact(*r, id, Sense::drag());
            if resp.hovered() {
                ui.ctx().set_cursor_icon(*cur);
            }
            if resp.drag_started() {
                ui.ctx()
                    .send_viewport_cmd(egui::ViewportCommand::BeginResize(*dir));
            }
        }
    }

    // ---------------------------------------------------------------
    // 快捷键
    // ---------------------------------------------------------------

    fn shortcuts(&mut self, ctx: &egui::Context) {
        // 逐事件取修饰键：帧级 `i.modifiers` 在快速敲击时会落后于事件本身，
        // 用事件自带的 modifiers 才不会漏掉 Alt+字母。
        let mut keys: Vec<(egui::Key, bool, bool)> = Vec::new();
        ctx.input(|i| {
            for e in &i.events {
                if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
                    keys.push((*key, modifiers.ctrl, modifiers.alt));
                }
            }
        });
        let mut acts: Vec<Act> = Vec::new();
        for (key, ctrl, alt) in keys {
            use egui::Key;
            match key {
                Key::F5 => acts.push(Act::Refresh),
                Key::Backspace if !ctrl => acts.push(Act::Up),
                Key::Delete => acts.push(Act::TbDelete),
                Key::Enter => acts.push(Act::OpenSelected),
                Key::Escape => {
                    self.menu_open = None;
                    self.submenu = None;
                    self.path_popup_open = false;
                }
                Key::O if ctrl => acts.push(Act::OpenArchive),
                Key::P if ctrl => acts.push(Act::SetPassword),
                Key::I if ctrl => acts.push(Act::Info),
                Key::F if ctrl => acts.push(Act::Find),
                Key::A if ctrl => acts.push(Act::SelectAll),
                Key::S if ctrl => acts.push(Act::Options),
                Key::Num2 if ctrl => acts.push(Act::ViewModeUi(lnzip_ui::listview::ViewMode::Details)),
                Key::Num3 if ctrl => acts.push(Act::ViewModeUi(lnzip_ui::listview::ViewMode::List)),
                Key::Num4 if ctrl => acts.push(Act::ViewModeUi(lnzip_ui::listview::ViewMode::Icons)),
                Key::A if alt => acts.push(Act::TbAdd),
                Key::X if alt => acts.push(Act::TbExtract),
                Key::T if alt => acts.push(Act::TbTest),
                Key::V if alt => acts.push(Act::TbView),
                Key::F if alt => acts.push(Act::TbFind),
                Key::W if alt => acts.push(Act::TbWizard),
                Key::I if alt => acts.push(Act::TbInfo),
                _ => {}
            }
        }
        for a in acts {
            self.on_act(a);
        }
        // 窗口尺寸记忆
        ctx.input(|i| {
            if let Some(r) = i.viewport().inner_rect {
                self.window_rect = r;
                self.settings.win = [r.width(), r.height()];
            }
        });
    }
}

/// 无 Ui 上下文时测量文本宽度（用于菜单锚点）
fn text_measure(text: &str, font: egui::FontId) -> f32 {
    // 12px 字号下中文按 12px、西文按 0.55*字号 估算——只用于菜单栏定位，
    // 精确值由 menubar 内部用 layout_no_wrap 计算
    let mut w = 0.0;
    for c in text.chars() {
        w += if (c as u32) > 0x2E80 { font.size } else { font.size * 0.58 };
    }
    w
}
