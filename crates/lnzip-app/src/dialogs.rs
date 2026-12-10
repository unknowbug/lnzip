//! 对话框公共外框与总调度。

use egui::{pos2, vec2, Align2, Color32, Rect, Sense, Stroke, Ui};
use lnzip_ui::theme::*;
use lnzip_ui::widgets as w;

use crate::state::{App, Dialog};

/// 画对话框外框，返回 (内容区, 是否请求关闭)
/// 紧凑模式标记：对话框直接长在窗口里，不再自带标题条与阴影
/// （用户要的"独立窗口"——WinRAR 的解压窗口就是一个窗口，不是窗口套窗口）。
/// 当前对话框实例的代次：用来让对话框内部的临时状态（如下拉展开标记）
/// 不跨实例残留——否则「展开下拉 → 取消 → 重新打开」会把展开状态带回来，
/// 盖住对话框，看起来像「点什么都点不了」。
/// 对话框标题条高度（供拖动命中用）
pub const DLG_CAPTION_H: f32 = 22.0;

pub fn dlg_gen(ctx: &egui::Context) -> u32 {
    ctx.data(|d| d.get_temp::<u32>(egui::Id::unique("dlg-gen")).unwrap_or(0))
}

pub fn set_frameless(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("dlg-frameless"), on));
}

fn frameless(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::unique("dlg-frameless")).unwrap_or(false))
}

/// 当前对话框的拖动偏移（每个对话框实例独立，按代次区分）
pub fn dlg_offset(ctx: &egui::Context) -> egui::Vec2 {
    let gen = dlg_gen(ctx);
    ctx.data(|d| d.get_temp::<egui::Vec2>(egui::Id::unique(("dlg-off", gen))))
        .unwrap_or(egui::Vec2::ZERO)
}

pub fn add_dlg_offset(ctx: &egui::Context, delta: egui::Vec2) {
    let gen = dlg_gen(ctx);
    let id = egui::Id::unique(("dlg-off", gen));
    let cur = ctx.data(|d| d.get_temp::<egui::Vec2>(id)).unwrap_or(egui::Vec2::ZERO);
    ctx.data_mut(|d| d.insert_temp(id, cur + delta));
}

pub fn frame(ui: &mut Ui, rect: Rect, title: &str) -> (Rect, bool) {
    // 紧凑窗口里对话框就是窗口本身：不画阴影、不画自己的标题条，
    // 省下的空间直接给内容（WinRAR 的解压窗口就是一个窗口）。
    if frameless(ui.ctx()) {
        let p = ui.painter().with_clip_rect(rect.expand(2.0));
        p.rect_filled(rect, egui::CornerRadius::ZERO, FACE);
        p.rect_stroke(
            rect,
            egui::CornerRadius::ZERO,
            Stroke::new(1.0, SHADOW),
            egui::StrokeKind::Inside,
        );
        let body = Rect::from_min_max(
            pos2(rect.left() + DLG_PAD, rect.top() + DLG_PAD),
            pos2(rect.right() - DLG_PAD, rect.bottom() - 8.0),
        );
        return (body, false);
    }
    let p = ui.painter().with_clip_rect(rect.expand(8.0));
    p.rect_filled(
        rect.translate(vec2(3.0, 3.0)),
        egui::CornerRadius::ZERO,
        Color32::from_black_alpha(60),
    );
    w::raised(&p, rect, FACE);

    let cap = Rect::from_min_size(rect.min, vec2(rect.width(), DLG_CAPTION_H));
    p.rect_filled(cap, egui::CornerRadius::ZERO, CAPTION_BG);
    w::hline(&p, cap.left(), cap.right(), cap.bottom() - 1.0, SHADOW);
    p.text(pos2(cap.left() + 8.0, cap.center().y), Align2::LEFT_CENTER, title, font(), TEXT);

    // 关闭按钮（WinRAR 模态对话框无关闭钮，这里保留以符合现代窗口习惯；点击=取消）
    let cb = Rect::from_min_size(
        pos2(cap.right() - 32.0, cap.top() + 3.0),
        vec2(26.0, DLG_CAPTION_H - 6.0),
    );
    let id = ui.make_persistent_id(("dlgclose", rect.left() as i32, rect.top() as i32));
    let resp = ui.interact(cb, id, Sense::click());
    if resp.hovered() {
        p.rect_filled(cb, egui::CornerRadius::ZERO, CLOSE_HOT);
        let c = cb.center();
        let d = 4.0;
        p.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], Stroke::new(1.4, Color32::WHITE));
        p.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], Stroke::new(1.4, Color32::WHITE));
    } else {
        let c = cb.center();
        let d = 4.0;
        p.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], Stroke::new(1.2, TEXT));
        p.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], Stroke::new(1.2, TEXT));
    }

    let body = Rect::from_min_max(
        pos2(rect.left() + DLG_PAD, cap.bottom() + 8.0),
        pos2(rect.right() - DLG_PAD, rect.bottom() - 8.0),
    );
    (body, resp.clicked())
}

/// 底部按钮行（右对齐）：返回被点中的下标。`default_idx` 加黑框。
pub fn buttons(ui: &mut Ui, row: Rect, labels: &[&str], default_idx: Option<usize>) -> Option<usize> {
    let mut clicked = None;
    let mut x = row.right() - DLG_BTN_W;
    for (i, l) in labels.iter().enumerate().rev() {
        let r = Rect::from_min_size(pos2(x, row.top()), vec2(DLG_BTN_W, DLG_BTN_H));
        let resp = w::button(ui, r, l, true, default_idx == Some(i));
        if resp.clicked() {
            clicked = Some(i);
        }
        x -= DLG_BTN_W + 6.0;
    }
    clicked
}

/// 对话框内容区底部按钮行的 y 位置
pub fn button_row_rect(rect: Rect) -> Rect {
    Rect::from_min_size(
        pos2(rect.left() + DLG_PAD, rect.bottom() - 8.0 - DLG_BTN_H),
        vec2(rect.width() - DLG_PAD * 2.0, DLG_BTN_H),
    )
}

/// 总调度：画一个对话框。返回是否关闭。
pub fn draw(
    app: &mut App,
    ctx: &egui::Context,
    dlg: &mut Dialog,
    rect: Rect,
    top: bool,
    compact: bool,
) -> bool {
    if !top {
        // 被遮挡的对话框只画外框（保持栈的视觉层次）
        let mut dummy_ui = egui::Ui::new(
            ctx.clone(),
            egui::Id::unique(("dlg", rect.left() as i32, rect.top() as i32)),
            egui::UiBuilder::new().max_rect(rect),
        );
        frame(&mut dummy_ui, rect, dlg.title());
        return false;
    }
    // Esc = 取消（与 WinRAR 一致）。注意先于具体对话框处理，避免各自漏判。
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
        return true;
    }
    // 只有「确定/关闭」这一种结果的对话框，Enter 也应当能关掉，
    // 避免按钮点不中时把人困在对话框里（用户实测踩过）。
    if ctx.input(|i| i.key_pressed(egui::Key::Enter))
        && matches!(dlg, Dialog::About | Dialog::Message(_) | Dialog::Info(_))
    {
        return true;
    }
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("dlg-gen"), app.dialog_gen));
    set_frameless(ctx, compact);
    match dlg {
        Dialog::Add(d) => crate::dialogs_add::draw(app, ctx, d, rect),
        Dialog::Extract(d) => crate::dialogs_extract::draw(app, ctx, d, rect),
        Dialog::EnterPassword(d) => crate::dialogs_password::draw_enter(app, ctx, d, rect),
        Dialog::SetPassword(d) => crate::dialogs_password::draw_set(app, ctx, d, rect),
        Dialog::PasswordManager(d) => crate::dialogs_password::draw_manager(app, ctx, d, rect),
        Dialog::PasswordEdit(d) => crate::dialogs_password::draw_edit(app, ctx, d, rect),
        Dialog::Info(d) => crate::dialogs_misc::draw_info(app, ctx, d, rect),
        Dialog::Estimate(d) => crate::dialogs_misc::draw_estimate(app, ctx, d, rect),
        Dialog::About => crate::dialogs_misc::draw_about(app, ctx, rect),
        Dialog::Overwrite(d) => crate::dialogs_misc::draw_overwrite(app, ctx, d, rect),
        Dialog::Options(d) => crate::dialogs_misc::draw_options(app, ctx, d, rect),
        Dialog::Find(d) => crate::dialogs_misc::draw_find(app, ctx, d, rect),
        Dialog::Message(d) => crate::dialogs_misc::draw_message(app, ctx, d, rect),
        Dialog::None => true,
    }
}

/// 在给定区域内放置一个交互层。
///
/// 关键点：必须用 `Area`(Order::Foreground) 承载，否则裸 `Ui` 的控件层序低于
/// 遮挡层（blocker），对话框里的按钮收不到点击。
pub fn ui_at(ctx: &egui::Context, id: egui::Id, rect: Rect, f: impl FnOnce(&mut Ui)) {
    egui::Area::new(id)
        .order(egui::Order::Foreground)
                .fade_in(false)
        .fixed_pos(rect.min)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_clip_rect(rect.expand(10.0));
            ui.allocate_space(rect.size());
            f(ui);
        });
}

/// 水平分隔线（1px 凹槽）
pub fn hline_ui(ui: &Ui, x0: f32, x1: f32, y: f32) {
    let p = ui.painter();
    p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, SHADOW));
    p.line_segment([pos2(x0, y + 1.0), pos2(x1, y + 1.0)], Stroke::new(1.0, HILIGHT));
}

/// 标签文本
pub fn label(ui: &mut Ui, pos: egui::Pos2, text: &str, color: Color32) {
    let clip = Rect::from_min_size(pos2(pos.x, pos.y - 10.0), vec2(600.0, 20.0));
    ui.painter()
        .with_clip_rect(clip)
        .text(pos, Align2::LEFT_CENTER, text, font(), color);
}

/// 需要多行文本的绘制（按行切分）
pub fn label_lines(ui: &mut Ui, rect: Rect, text: &str, color: Color32) {
    let p = ui.painter().with_clip_rect(rect);
    let mut y = rect.top() + 8.0;
    for line in text.lines() {
        p.text(pos2(rect.left(), y), Align2::LEFT_TOP, line, font(), color);
        y += 16.0;
    }
}
