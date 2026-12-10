//! 对话框窗口托管：每个对话框 = 一个独立 OS 窗口（egui immediate viewport）。
//!
//! 结构约定（与 WinRAR / 7-Zip 的"一个窗口一个功能"对齐）：
//! * **窗口的创建/定位/关闭**只在本模块处理；
//! * **窗口内容**由 `dialogs_*` 各自的 `draw` 负责；
//! * `shell.rs` 只负责决定"要不要显示对话框"，不关心怎么摆。
//!
//! 拖动、缩放、关闭按钮全部交给窗口管理器——这也是"伪窗口"改"真窗口"的原因：
//! 自绘窗口拖动要每帧重排，和合成器帧调度抢时序，表现为闪烁。

use crate::state::{App, Dialog};

/// 首次显示标记（每个对话框代次只请求一次焦点）
fn appear_id_used(ctx: &egui::Context, gen: u32) -> bool {
    let id = egui::Id::unique(("dlg-focused", gen));
    let seen: bool = ctx.data(|d| d.get_temp(id).unwrap_or(false));
    ctx.data_mut(|d| d.insert_temp(id, true));
    !seen
}
use egui::{pos2, Rect, Sense};

    /// 每个对话框作为**独立 OS 窗口**渲染（egui immediate viewport）。
    ///
    /// 为什么这么做：之前是"在主窗口里自绘一个伪窗口"，拖动时每帧改变自绘矩形，
    /// 和合成器的帧调度抢时序 → 用户看到闪；而且标题栏不能像真窗口那样拖。
    /// 真窗口后拖动交给窗口管理器，天然不闪。
pub fn show_all(app: &mut App, ctx: &egui::Context) {
        let n = app.dialogs.len();
        if n == 0 {
            return;
        }
        // 模态：主窗口除标题栏外不吃输入（真窗口在系统层独立，不会被它挡住）
        let full = app.window_rect;
        let block = Rect::from_min_max(
            pos2(full.left(), full.top() + lnzip_ui::theme::TITLEBAR_H),
            full.max,
        );
        egui::Area::new(egui::Id::unique("dlg_blocker"))
            .order(egui::Order::Middle)
            .fade_in(false)
            .fixed_pos(block.min)
            .show(ctx, |ui| {
                ui.allocate_rect(block, Sense::click_and_drag());
            });

        let mut close_idx: Option<usize> = None;
        for i in 0..n {
            let is_top = i + 1 == n;
            let mut dlg = std::mem::replace(&mut app.dialogs[i], Dialog::None);
            let vid = egui::ViewportId::from_hash_of(("lnzip-dlg", app.dialog_gen, i));
            let size = dlg.size();
            let mut builder = egui::ViewportBuilder::default()
                .with_title(dlg.title())
                .with_inner_size(size)
                .with_decorations(true)   // 系统标题栏：可拖、可缩放，交给 WM
                .with_resizable(false)
                .with_taskbar(false);
            // 不置顶：WinRAR/7-Zip 的对话框都是普通窗口，靠模态规则约束，
            // 置顶会让它压在其他程序之上（用户实测：不该默认置顶）。
            let _ = is_top;
            // 首次出现时居中到主窗口；之后位置由 WM 管（用户拖过就记住）
            if !app.dlg_positioned.contains(&app.dialog_gen) {
                if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
                    builder = builder.with_position(pos2(
                        r.center().x - size.x / 2.0,
                        r.center().y - size.y / 2.0,
                    ));
                    app.dlg_positioned.insert(app.dialog_gen);
                }
            }

            let app_ptr = app as *mut App;
            let closed = ctx.show_viewport_immediate(vid, builder, |ui, _class| {
                // 内容不带自绘标题条（系统已给），与紧凑模式同一套布局
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::unique("dlg-frameless"), true)
                });
                // SAFETY: 闭包在本次调用内同步执行，app 指针不会逃逸，也不会与
                // app.dialogs 的借用重叠（dlg 已被取出）。
                let app = unsafe { &mut *app_ptr };
                if ui.ctx().input(|i| i.viewport().close_requested()) {
                    return true; // 系统关闭按钮 = 取消
                }
                // 首次显示时抢焦点：新窗口不聚焦的话，用户敲键盘打到主窗口去了
                if ui.ctx().input(|i| i.viewport().focused) != Some(true)
                    && appear_id_used(ui.ctx(), app.dialog_gen)
                {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                let rect = ui.max_rect();
                crate::dialogs::draw(app, ui.ctx(), &mut dlg, rect, is_top, true)
            });
            app.dialogs[i] = dlg;
            if closed {
                close_idx = Some(i);
            }
        }
        if let Some(i) = close_idx {
            if i < app.dialogs.len() {
                app.dialogs.remove(i);
            }
            app.dlg_positioned.remove(&app.dialog_gen);
        }
    }


