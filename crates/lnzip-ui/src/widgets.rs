//! 自绘 Win32 classic 控件。所有控件都按「像素矩形 + 手绘 bevel + 手绘文字」实现，
//! 不使用 egui 默认视觉，唯 TextEdit 内部文本编辑复用 egui（输入法/光标/选区）。

use egui::{
    pos2, vec2, Align, Align2, Color32, Context, CornerRadius, FontId, Id, Painter, Pos2, Rect, Response,
    Sense, Stroke, StrokeKind, Ui, Vec2,
};

use crate::theme::*;

pub const CR: CornerRadius = CornerRadius::ZERO;

// ---------------------------------------------------------------------------
// 3D 边与基础绘制
// ---------------------------------------------------------------------------

/// 凸起（按钮 / 面板）
pub fn raised(p: &Painter, r: Rect, fill: Color32) {
    p.rect_filled(r, CR, fill);
    // 上/左高光
    p.line_segment([r.left_top(), r.right_top() + vec2(-1.0, 0.0)], Stroke::new(1.0, HILIGHT));
    p.line_segment([r.left_top(), r.left_bottom() + vec2(0.0, -1.0)], Stroke::new(1.0, HILIGHT));
    // 右/下暗边
    p.line_segment([r.right_top() + vec2(-1.0, 0.0), r.right_bottom() + vec2(-1.0, -1.0)], Stroke::new(1.0, DKSHADOW));
    p.line_segment([r.left_bottom() + vec2(0.0, -1.0), r.right_bottom() + vec2(-1.0, -1.0)], Stroke::new(1.0, DKSHADOW));
}

/// 按下态（凸起反转）
pub fn pressed(p: &Painter, r: Rect, fill: Color32) {
    p.rect_filled(r, CR, fill);
    p.line_segment([r.left_top(), r.right_top() + vec2(-1.0, 0.0)], Stroke::new(1.0, DKSHADOW));
    p.line_segment([r.left_top(), r.left_bottom() + vec2(0.0, -1.0)], Stroke::new(1.0, DKSHADOW));
    p.line_segment([r.right_top() + vec2(-1.0, 0.0), r.right_bottom() + vec2(-1.0, -1.0)], Stroke::new(1.0, HILIGHT));
    p.line_segment([r.left_bottom() + vec2(0.0, -1.0), r.right_bottom() + vec2(-1.0, -1.0)], Stroke::new(1.0, HILIGHT));
}

/// 凹陷（编辑框 / 列表框 / 进度条）
pub fn sunken(p: &Painter, r: Rect, fill: Color32) {
    p.rect_filled(r, CR, fill);
    p.line_segment([r.left_top(), r.right_top() + vec2(-1.0, 0.0)], Stroke::new(1.0, SUNKEN));
    p.line_segment([r.left_top(), r.left_bottom() + vec2(0.0, -1.0)], Stroke::new(1.0, SUNKEN));
    p.line_segment([r.right_top() + vec2(-1.0, 0.0), r.right_bottom() + vec2(-1.0, -1.0)], Stroke::new(1.0, HILIGHT));
    p.line_segment([r.left_bottom() + vec2(0.0, -1.0), r.right_bottom() + vec2(-1.0, -1.0)], Stroke::new(1.0, HILIGHT));
    p.line_segment(
        [r.left_top() + vec2(1.0, 1.0), r.right_top() + vec2(-1.0, 1.0)],
        Stroke::new(1.0, LIGHT),
    );
}

/// 蚀刻线（分组框边框）
pub fn etched(p: &Painter, r: Rect) {
    p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, SHADOW));
    p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, SHADOW));
    p.line_segment([r.left_top() + vec2(1.0, 1.0), r.right_top() + vec2(0.0, 1.0)], Stroke::new(1.0, HILIGHT));
    p.line_segment([r.left_top() + vec2(1.0, 1.0), r.left_bottom() + vec2(1.0, 0.0)], Stroke::new(1.0, HILIGHT));
}

pub fn hline(p: &Painter, x0: f32, x1: f32, y: f32, c: Color32) {
    p.line_segment([pos2(x0, y), pos2(x1, y)], Stroke::new(1.0, c));
}

pub fn vline(p: &Painter, x: f32, y0: f32, y1: f32, c: Color32) {
    p.line_segment([pos2(x, y0), pos2(x, y1)], Stroke::new(1.0, c));
}

/// 文本宽度
pub fn text_width(ui: &Ui, text: &str, font: FontId) -> f32 {
    ui.painter().layout_no_wrap(text.to_string(), font, TEXT).size().x
}

/// 截断到指定宽度（尾部加 …），用于列表列与按钮标签。
pub fn ellipsize(ui: &Ui, text: &str, font: FontId, max_w: f32) -> String {
    if max_w <= 2.0 {
        return String::new();
    }
    let full = text_width(ui, text, font.clone());
    if full <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let s: String = chars[..mid].iter().collect();
        if text_width(ui, &format!("{s}…"), font.clone()) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let s: String = chars[..lo].iter().collect();
    format!("{s}…")
}

// ---------------------------------------------------------------------------
// 按钮 / 复选 / 单选
// ---------------------------------------------------------------------------

/// 经典按钮。`default` 时加黑色外框（WinRAR 的「确定」）。
pub fn button(ui: &mut Ui, rect: Rect, label: &str, enabled: bool, default: bool) -> Response {
    let id = ui.make_persistent_id(("clsbtn", rect.left() as i32, rect.top() as i32, label));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, id, sense);
    let p = ui.painter().with_clip_rect(rect.expand(2.0));
    let down = enabled && resp.is_pointer_button_down_on();
    if down {
        pressed(&p, rect, FACE_PRESSED);
    } else {
        raised(&p, rect, FACE);
    }
    if default {
        p.rect_stroke(rect.expand(1.0), CR, Stroke::new(1.0, Color32::BLACK), StrokeKind::Outside);
    }
    let color = if enabled { TEXT } else { TEXT_DISABLED };
    let off = if down { vec2(1.0, 1.0) } else { Vec2::ZERO };
    p.text(rect.center() + off, Align2::CENTER_CENTER, label, font(), color);
    resp
}

pub fn checkbox(ui: &mut Ui, rect: Rect, label: &str, checked: bool, enabled: bool) -> Response {
    let id = ui.make_persistent_id(("clscheck", rect.left() as i32, rect.top() as i32, label));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, id, sense);
    let p = ui.painter().with_clip_rect(rect);
    let boxr = Rect::from_min_size(pos2(rect.left(), rect.center().y - 6.5), vec2(13.0, 13.0));
    sunken(&p, boxr, Color32::WHITE);
    if checked {
        let c = boxr.center();
        let col = if enabled { TEXT } else { TEXT_DISABLED };
        p.line_segment([c + vec2(-3.5, 0.0), c + vec2(-1.0, 3.0)], Stroke::new(1.6, col));
        p.line_segment([c + vec2(-1.0, 3.0), c + vec2(4.0, -3.0)], Stroke::new(1.6, col));
    }
    let color = if enabled { TEXT } else { TEXT_DISABLED };
    let tw = text_width(ui, label, font());
    p.text(
        pos2(boxr.right() + 5.0, rect.center().y),
        Align2::LEFT_CENTER,
        ellipsize(ui, label, font(), (rect.right() - boxr.right() - 5.0).max(0.0)),
        font(),
        color,
    );
    let _ = tw;
    resp
}

pub fn radio(ui: &mut Ui, rect: Rect, label: &str, selected: bool, enabled: bool) -> Response {
    let id = ui.make_persistent_id(("clsradio", rect.left() as i32, rect.top() as i32, label));
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let resp = ui.interact(rect, id, sense);
    let p = ui.painter().with_clip_rect(rect);
    let c = pos2(rect.left() + 6.5, rect.center().y);
    p.circle_filled(c, 6.5, Color32::WHITE);
    p.circle_stroke(c, 6.5, Stroke::new(1.0, SUNKEN));
    if selected {
        p.circle_filled(c, 2.6, if enabled { TEXT } else { TEXT_DISABLED });
    }
    let color = if enabled { TEXT } else { TEXT_DISABLED };
    p.text(
        pos2(c.x + 11.0, rect.center().y),
        Align2::LEFT_CENTER,
        ellipsize(ui, label, font(), (rect.right() - c.x - 12.0).max(0.0)),
        font(),
        color,
    );
    resp
}

// ---------------------------------------------------------------------------
// 编辑框（内部委托 egui TextEdit，外壳自绘）
// ---------------------------------------------------------------------------

pub struct EditStyle {
    pub password: bool,
    pub enabled: bool,
}

impl Default for EditStyle {
    fn default() -> Self {
        Self { password: false, enabled: true }
    }
}

/// 单行编辑框。返回 Response（含 lost_focus / 回车）。
pub fn edit(ui: &mut Ui, rect: Rect, id_salt: &str, text: &mut String, style: EditStyle) -> Response {
    let p = ui.painter().with_clip_rect(rect.expand(1.0));
    sunken(&p, rect, if style.enabled { Color32::WHITE } else { FACE });
    let inner = rect.shrink2(vec2(3.0, 1.0));
    let id = ui.make_persistent_id(("clsedit", id_salt));
    let mut te = egui::TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .font(font())
        .margin(egui::Margin::ZERO)
        .text_color(if style.enabled { TEXT } else { TEXT_DISABLED })
        .desired_width(inner.width());
    if style.password {
        te = te.password(true);
    }
    let mut resp = ui.put(inner, te);
    resp.rect = rect;
    resp
}

// ---------------------------------------------------------------------------
// 下拉框（闭合态）+ 弹出列表
// ---------------------------------------------------------------------------

/// 闭合态下拉框：返回箭头区域是否被点击。
pub fn combo(ui: &mut Ui, rect: Rect, text: &str, enabled: bool) -> Response {
    let arrow_w = 17.0;
    let id = ui.make_persistent_id(("clscombo", rect.left() as i32, rect.top() as i32));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter().with_clip_rect(rect.expand(1.0));
    let body = Rect::from_min_max(rect.min, pos2(rect.right() - arrow_w, rect.bottom()));
    let btn = Rect::from_min_max(pos2(rect.right() - arrow_w, rect.top()), rect.max);
    sunken(&p, body, if enabled { Color32::WHITE } else { FACE });
    if enabled && resp.is_pointer_button_down_on() {
        pressed(&p, btn, FACE_PRESSED);
    } else {
        raised(&p, btn, FACE);
    }
    let color = if enabled { TEXT } else { TEXT_DISABLED };
    p.text(
        pos2(body.left() + 3.0, body.center().y),
        Align2::LEFT_CENTER,
        ellipsize(ui, text, font(), body.width() - 6.0),
        font(),
        color,
    );
    // 小三角
    let c = btn.center();
    p.add(egui::Shape::convex_polygon(
        vec![pos2(c.x - 3.5, c.y - 2.0), pos2(c.x + 3.5, c.y - 2.0), pos2(c.x, c.y + 2.5)],
        Color32::BLACK,
        Stroke::NONE,
    ));
    resp
}

/// 真正的下拉框：点击弹出候选项列表，选中后返回下标。
///
/// 之前对话框里用的是"点一下切下一个"的偷懒实现，用户反馈不像下拉框，这里补成标准行为。
/// 展开状态存在 egui 记忆里（按 id + 位置区分），所以跨帧保持。
pub fn combo_box(
    ui: &mut Ui,
    rect: Rect,
    id_salt: &str,
    items: &[String],
    current: usize,
    enabled: bool,
) -> Option<usize> {
    combo_box_w(ui, rect, id_salt, items, current, enabled, None)
}

/// 同 `combo_box`，但可以指定弹出列表宽度（窄箭头按钮旁挂宽列表时用）。
pub fn combo_box_w(
    ui: &mut Ui,
    rect: Rect,
    id_salt: &str,
    items: &[String],
    current: usize,
    enabled: bool,
    popup_w: Option<f32>,
) -> Option<usize> {
    combo_box_at(ui, rect, id_salt, items, current, enabled, popup_w, None)
}

/// 同 `combo_box_w`，另外可以指定弹出列表的**左边界**（默认与控件左对齐）。
/// 用在「输入框 + 小箭头」这种组合控件上：列表应当对齐输入框左侧、覆盖整行宽度。
#[allow(clippy::too_many_arguments)] // 弹出位置/宽度都要能指定，拆结构体反而更难用
pub fn combo_box_at(
    ui: &mut Ui,
    rect: Rect,
    id_salt: &str,
    items: &[String],
    current: usize,
    enabled: bool,
    popup_w: Option<f32>,
    popup_left: Option<f32>,
) -> Option<usize> {
    let id = ui.make_persistent_id(("combo_box", id_salt, rect.left() as i32, rect.top() as i32));
    let mut open: bool = ui.data(|d| d.get_temp(id).unwrap_or(false));
    let shown = items.get(current).map(|s| s.as_str()).unwrap_or("");
    let resp = combo(ui, rect, shown, enabled);
    let mut just_opened = false;
    if resp.clicked() && enabled && !items.is_empty() {
        open = !open;
        just_opened = open;
        ui.data_mut(|d| d.insert_temp(id, open));
    }

    let mut picked: Option<usize> = None;
    if open && enabled {
        let item_h = MENU_POPUP_ITEM_H;
        let max_h = item_h * items.len().min(12) as f32 + 4.0;
        let panel = Rect::from_min_size(
            pos2(popup_left.unwrap_or(rect.left()), rect.bottom() + 1.0),
            vec2(popup_w.unwrap_or(rect.width()), max_h),
        );
        let hot = ui.input(|i| i.pointer.hover_pos()).and_then(|hp| {
            if !panel.contains(hp) {
                return None;
            }
            let idx = ((hp.y - panel.top() - 2.0).max(0.0) / item_h) as usize;
            if idx < items.len() {
                Some(idx)
            } else {
                None
            }
        });
        egui::Area::new(egui::Id::unique(("combobox-pop", id_salt, rect.left() as i32, rect.top() as i32)))
            .order(egui::Order::Foreground)
            .fade_in(false)
            .fixed_pos(panel.min)
            .show(ui.ctx(), |ui2| {
                ui2.set_clip_rect(panel.expand(6.0));
                ui2.allocate_space(panel.size());
                picked = popup_list(ui2, panel, items, hot);
            });
        if picked.is_some() {
            ui.data_mut(|d| d.insert_temp(id, false));
        } else if !just_opened {
            // 点面板外关闭
            if let Some(c) = any_click(ui.ctx()) {
                if !panel.expand(2.0).contains(c) {
                    ui.data_mut(|d| d.insert_temp(id, false));
                }
            }
            if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                ui.data_mut(|d| d.insert_temp(id, false));
            }
        }
    }
    picked
}

// ---------------------------------------------------------------------------
// 弹出面板
// ---------------------------------------------------------------------------

/// 在屏幕坐标 pos 处画一个自绘弹出面板，返回面板矩形。
pub fn popup_panel(
    ctx: &Context,
    id: Id,
    pos: Pos2,
    size: Vec2,
    draw: impl FnOnce(&Painter, Rect),
) -> Rect {
    let rect = Rect::from_min_size(pos, size);
    egui::Area::new(id)
        .order(egui::Order::Foreground)
                .fade_in(false)
        .fixed_pos(pos)
        .interactable(true)
        .show(ctx, |ui| {
            ui.set_clip_rect(rect.expand(4.0));
            ui.allocate_space(size);
            let p = ui.painter().with_clip_rect(rect.expand(4.0));
            p.rect_filled(rect.translate(vec2(2.0, 2.0)), CR, Color32::from_black_alpha(48));
            p.rect_filled(rect, CR, FACE);
            p.rect_stroke(rect, CR, Stroke::new(1.0, SHADOW), StrokeKind::Inside);
            draw(&p, rect);
        });
    rect
}

// ---------------------------------------------------------------------------
// 菜单
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct MenuItem {
    pub label: String,
    pub accel: String,
    pub enabled: bool,
    pub checked: bool,
    pub sep_before: bool,
    pub submenu: bool,
}

impl MenuItem {
    pub fn item(label: impl Into<String>, accel: impl Into<String>) -> Self {
        Self { label: label.into(), accel: accel.into(), enabled: true, checked: false, sep_before: false, submenu: false }
    }
    pub fn sep() -> Self {
        Self { label: String::new(), accel: String::new(), enabled: false, checked: false, sep_before: true, submenu: false }
    }
    pub fn disabled(label: impl Into<String>) -> Self {
        Self { label: label.into(), accel: String::new(), enabled: false, checked: false, sep_before: false, submenu: false }
    }
    pub fn checked(label: impl Into<String>, on: bool) -> Self {
        Self { label: label.into(), accel: String::new(), enabled: true, checked: on, sep_before: false, submenu: false }
    }
    pub fn with_accel(mut self, a: impl Into<String>) -> Self {
        self.accel = a.into();
        self
    }
    pub fn with_sep(mut self) -> Self {
        self.sep_before = true;
        self
    }
    pub fn sub(mut self) -> Self {
        self.submenu = true;
        self
    }
    pub fn off(mut self) -> Self {
        self.enabled = false;
        self
    }
}

pub struct MenuGeom {
    pub width: f32,
    pub height: f32,
}

pub fn menu_geom(ui: &Ui, items: &[MenuItem]) -> MenuGeom {
    let mut w: f32 = 120.0;
    let mut h: f32 = 4.0;
    for it in items {
        if it.sep_before {
            h += 7.0;
        }
        if it.label.is_empty() {
            continue;
        }
        h += MENU_POPUP_ITEM_H;
        let lw = text_width(ui, &it.label, font());
        let aw = if it.accel.is_empty() { 0.0 } else { text_width(ui, &it.accel, font()) + 24.0 };
        w = w.max(lw + aw + 46.0);
    }
    MenuGeom { width: w, height: h }
}

/// 基于 Context 的菜单尺寸测量（无 Ui 时使用）
pub fn menu_geom_ui(ctx: &Context, items: &[MenuItem]) -> MenuGeom {
    let measure = |text: &str| -> f32 {
        ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font(), TEXT).size().x)
    };
    let mut w: f32 = 120.0;
    let mut h: f32 = 4.0;
    for it in items {
        if it.sep_before {
            h += 7.0;
        }
        if it.label.is_empty() {
            continue;
        }
        h += MENU_POPUP_ITEM_H;
        let lw = measure(&it.label);
        let aw = if it.accel.is_empty() { 0.0 } else { measure(&it.accel) + 24.0 };
        w = w.max(lw + aw + 46.0);
    }
    MenuGeom { width: w, height: h }
}

/// 已持有 MenuItem 的弹出菜单绘制（语义同 `menu_popup`）
pub fn menu_popup_owned(ui: &mut Ui, rect: Rect, items: &[MenuItem], hot: Option<usize>) -> Option<usize> {
    menu_popup(ui, rect, items, hot)
}

/// 无勾号场景的尺寸测量（左边距 6，不留勾号位）
pub fn menu_geom_compact(ctx: &Context, items: &[MenuItem]) -> MenuGeom {
    let measure = |text: &str| -> f32 {
        ctx.fonts_mut(|f| f.layout_no_wrap(text.to_string(), font(), TEXT).size().x)
    };
    let mut w: f32 = 80.0;
    let mut h: f32 = 4.0;
    for it in items {
        if it.sep_before {
            h += 7.0;
        }
        if it.label.is_empty() {
            continue;
        }
        h += MENU_POPUP_ITEM_H;
        let aw = if it.accel.is_empty() { 0.0 } else { measure(&it.accel) + 24.0 };
        w = w.max(measure(&it.label) + aw + 20.0);
    }
    MenuGeom { width: w, height: h }
}

/// 无勾号场景（口令下拉、右键菜单等）：文字贴左边，不留 22px 空档
pub fn menu_popup_compact(ui: &mut Ui, rect: Rect, items: &[MenuItem], hot: Option<usize>) -> Option<usize> {
    menu_popup_with(ui, rect, items, hot, 6.0)
}

/// 带左边距参数的菜单绘制：`gutter` 是留给勾号的宽度
pub fn menu_popup_with(
    ui: &mut Ui,
    rect: Rect,
    items: &[MenuItem],
    hot: Option<usize>,
    gutter: f32,
) -> Option<usize> {
    let p = ui.painter().with_clip_rect(rect);
    let mut y = rect.top() + 2.0;
    let mut clicked = None;
    for (i, it) in items.iter().enumerate() {
        if it.sep_before {
            hline(&p, rect.left() + 4.0, rect.right() - 4.0, y + 3.0, SHADOW);
            hline(&p, rect.left() + 4.0, rect.right() - 4.0, y + 4.0, HILIGHT);
            y += 7.0;
        }
        if it.label.is_empty() {
            continue;
        }
        let row = Rect::from_min_size(pos2(rect.left() + 1.0, y), vec2(rect.width() - 2.0, MENU_POPUP_ITEM_H));
        let id = ui.make_persistent_id(("menuitem-c", rect.left() as i32, rect.top() as i32, i));
        let is_hot = hot == Some(i) && it.enabled;
        let resp = ui.interact(row, id, if it.enabled { Sense::click() } else { Sense::hover() });
        if is_hot {
            p.rect_filled(row, CR, HOT_BG);
        }
        if it.checked {
            let c = pos2(row.left() + 10.0, row.center().y);
            p.line_segment([c + vec2(-3.0, 0.0), c + vec2(-0.5, 2.6)], Stroke::new(1.4, TEXT));
            p.line_segment([c + vec2(-0.5, 2.6), c + vec2(3.6, -2.6)], Stroke::new(1.4, TEXT));
        }
        let color = if it.enabled { TEXT } else { TEXT_DISABLED };
        p.text(pos2(row.left() + gutter, row.center().y), Align2::LEFT_CENTER, it.label.clone(), font(), color);
        if !it.accel.is_empty() {
            p.text(pos2(row.right() - 8.0, row.center().y), Align2::RIGHT_CENTER, it.accel.clone(), font(), color);
        }
        if it.submenu {
            let c = pos2(row.right() - 8.0, row.center().y);
            p.add(egui::Shape::convex_polygon(
                vec![pos2(c.x - 2.0, c.y - 3.5), pos2(c.x + 2.5, c.y), pos2(c.x - 2.0, c.y + 3.5)],
                color,
                Stroke::NONE,
            ));
        }
        if resp.clicked() && it.enabled && !it.submenu {
            clicked = Some(i);
        }
        y += MENU_POPUP_ITEM_H;
    }
    clicked
}

/// 画菜单弹出层，返回被点中的项下标。
pub fn menu_popup(ui: &mut Ui, rect: Rect, items: &[MenuItem], hot: Option<usize>) -> Option<usize> {
    let p = ui.painter().with_clip_rect(rect);
    let mut y = rect.top() + 2.0;
    let mut clicked = None;
    for (i, it) in items.iter().enumerate() {
        if it.sep_before {
            hline(&p, rect.left() + 4.0, rect.right() - 4.0, y + 3.0, SHADOW);
            hline(&p, rect.left() + 4.0, rect.right() - 4.0, y + 4.0, HILIGHT);
            y += 7.0;
        }
        if it.label.is_empty() {
            continue;
        }
        let row = Rect::from_min_size(pos2(rect.left() + 1.0, y), vec2(rect.width() - 2.0, MENU_POPUP_ITEM_H));
        let id = ui.make_persistent_id(("menuitem", rect.left() as i32, i));
        let is_hot = hot == Some(i) && it.enabled;
        let resp = ui.interact(row, id, if it.enabled { Sense::click() } else { Sense::hover() });
        if is_hot {
            p.rect_filled(row, CR, HOT_BG);
        }
        if it.checked {
            let c = pos2(row.left() + 10.0, row.center().y);
            p.line_segment([c + vec2(-3.0, 0.0), c + vec2(-0.5, 2.6)], Stroke::new(1.4, TEXT));
            p.line_segment([c + vec2(-0.5, 2.6), c + vec2(3.6, -2.6)], Stroke::new(1.4, TEXT));
        }
        let color = if it.enabled { TEXT } else { TEXT_DISABLED };
        p.text(pos2(row.left() + 22.0, row.center().y), Align2::LEFT_CENTER, it.label.clone(), font(), color);
        if !it.accel.is_empty() {
            p.text(pos2(row.right() - 8.0, row.center().y), Align2::RIGHT_CENTER, it.accel.clone(), font(), color);
        }
        if it.submenu {
            let c = pos2(row.right() - 8.0, row.center().y);
            p.add(egui::Shape::convex_polygon(
                vec![pos2(c.x - 2.0, c.y - 3.5), pos2(c.x + 2.5, c.y), pos2(c.x - 2.0, c.y + 3.5)],
                color,
                Stroke::NONE,
            ));
        }
        if resp.clicked() && it.enabled && !it.submenu {
            clicked = Some(i);
        }
        y += MENU_POPUP_ITEM_H;
    }
    clicked
}

/// 菜单栏，返回新的展开菜单下标。
pub fn menubar(ui: &mut Ui, rect: Rect, titles: &[&'static str], open: Option<usize>) -> Option<usize> {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CR, FACE);
    let mut x = rect.left() + 4.0;
    let mut new_open = open;
    for (i, t) in titles.iter().enumerate() {
        let w = text_width(ui, t, font()) + MENU_ITEM_PAD_X * 2.0;
        let item = Rect::from_min_size(pos2(x, rect.top() + 1.0), vec2(w, rect.height() - 2.0));
        let id = ui.make_persistent_id(("menubar", i));
        let resp = ui.interact(item, id, Sense::click());
        let hot = resp.hovered() || open == Some(i);
        if hot {
            p.rect_filled(item, CR, HOT_BG);
        }
        p.text(item.center(), Align2::CENTER_CENTER, t, font(), TEXT);
        if resp.clicked() {
            new_open = if open == Some(i) { None } else { Some(i) };
        } else if resp.hovered() && open.is_some() && open != Some(i) {
            new_open = Some(i);
        }
        x += w;
    }
    new_open
}

// ---------------------------------------------------------------------------
// 工具栏
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct ToolButton {
    pub icon: crate::icons::ToolIcon,
    pub label: &'static str,
    pub enabled: bool,
    pub sep_before: bool,
}

impl ToolButton {
    pub fn new(icon: crate::icons::ToolIcon, label: &'static str) -> Self {
        Self { icon, label, enabled: true, sep_before: false }
    }
    pub fn sep(mut self) -> Self {
        self.sep_before = true;
        self
    }
    pub fn off(mut self) -> Self {
        self.enabled = false;
        self
    }
}

/// 大图标工具栏（图标在上、文字在下），返回被点中的按钮下标。
pub fn toolbar(ui: &mut Ui, rect: Rect, buttons: &[ToolButton]) -> Option<usize> {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CR, FACE);
    hline(&p, rect.left(), rect.right(), rect.bottom() - 1.0, SHADOW);
    hline(&p, rect.left(), rect.right(), rect.bottom(), HILIGHT);

    let mut x = rect.left() + 2.0;
    let top = rect.top() + 3.0;
    let mut clicked = None;
    for (i, b) in buttons.iter().enumerate() {
        if b.sep_before {
            vline(&p, x + 3.0, rect.top() + 4.0, rect.bottom() - 6.0, SHADOW);
            vline(&p, x + 4.0, rect.top() + 4.0, rect.bottom() - 6.0, HILIGHT);
            x += 8.0;
        }
        let label_w = text_width(ui, b.label, font());
        let w = (label_w + 10.0).max(30.0).ceil();
        let br = Rect::from_min_size(pos2(x, top), vec2(w, TOOLBAR_BTN_H));
        let id = ui.make_persistent_id(("toolbtn", i));
        let resp = ui.interact(br, id, if b.enabled { Sense::click() } else { Sense::hover() });
        let hot = resp.hovered() && b.enabled;
        let down = b.enabled && resp.is_pointer_button_down_on();
        if down {
            pressed(&p, br, FACE_PRESSED);
        } else if hot {
            raised(&p, br, HOT_BG);
        }
        let icon_r = Rect::from_center_size(pos2(br.center().x, br.top() + 3.0 + TOOLBAR_ICON / 2.0), vec2(TOOLBAR_ICON, TOOLBAR_ICON));
        let ip = p.with_clip_rect(icon_r);
        crate::icons::paint_tool(&ip, icon_r, b.icon);
        if !b.enabled {
            ip.rect_filled(icon_r, CR, Color32::from_white_alpha(150));
        }
        let color = if b.enabled { TEXT } else { TEXT_DISABLED };
        let off = if down { vec2(1.0, 1.0) } else { Vec2::ZERO };
        p.text(
            pos2(br.center().x, br.bottom() - 9.0) + off,
            Align2::CENTER_CENTER,
            ellipsize(ui, b.label, font(), w - 4.0),
            font(),
            color,
        );
        if resp.clicked() && b.enabled {
            clicked = Some(i);
        }
        x += w;
    }
    clicked
}

// ---------------------------------------------------------------------------
// 进度条 / 状态栏 / 分组框
// ---------------------------------------------------------------------------

/// 经典进度条（绿色平滑填充，与 Win10 系统进度条一致）。
pub fn progress(p: &Painter, rect: Rect, pct: f32) {
    sunken(p, rect, PROGRESS_BG);
    let inner = rect.shrink(1.0);
    let w = (inner.width() * pct.clamp(0.0, 1.0)).round();
    if w >= 1.0 {
        let fill = Rect::from_min_size(inner.min, vec2(w, inner.height()));
        p.rect_filled(fill, CR, Color32::from_rgb(0x06, 0xB0, 0x25));
        p.line_segment([fill.left_top(), fill.right_top()], Stroke::new(1.0, Color32::from_rgb(0x0A, 0xD0, 0x2C)));
    }
}

pub fn statusbar(ui: &mut Ui, rect: Rect, parts: &[(&str, f32)]) {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CR, FACE);
    hline(&p, rect.left(), rect.right(), rect.top(), HILIGHT);
    hline(&p, rect.left(), rect.right(), rect.top() + 1.0, SHADOW);
    let mut x = rect.left();
    let y = rect.top() + 2.0;
    let h = rect.height() - 3.0;
    // 固定宽度段先算，剩余给最后一段
    let fixed: f32 = parts.iter().filter(|(_, w)| w.is_finite()).map(|(_, w)| *w).sum();
    let flex_n = parts.iter().filter(|(_, w)| !w.is_finite()).count().max(1) as f32;
    let flex_w = ((rect.width() - fixed) / flex_n).max(10.0);
    let last = parts.len() - 1;
    for (i, (text, w)) in parts.iter().enumerate() {
        let ww = if w.is_finite() { *w } else { flex_w };
        let seg = Rect::from_min_size(pos2(x, y), vec2(ww, h));
        if i > 0 {
            vline(&p, x, y + 1.0, y + h - 1.0, SHADOW);
            vline(&p, x + 1.0, y + 1.0, y + h - 1.0, HILIGHT);
        }
        p.text(
            pos2(seg.left() + 4.0, seg.center().y),
            Align2::LEFT_CENTER,
            ellipsize(ui, text, font(), seg.width() - 7.0),
            font(),
            TEXT,
        );
        x += ww;
        if i == last {
            break;
        }
    }
    // 右下角抓手纹
    let c = rect.right_bottom();
    for k in 0..3 {
        let y0 = c.y - 2.0 - k as f32 * 3.0;
        p.line_segment([pos2(c.x - 2.0 - k as f32 * 3.0, y0), pos2(c.x - 2.0, y0 - k as f32 * 0.0)], Stroke::new(1.0, SHADOW));
    }
}

/// 分组框（左上角标题嵌在蚀刻边框里）。
pub fn groupbox(ui: &mut Ui, rect: Rect, title: &str) {
    let p = ui.painter().with_clip_rect(rect);
    let tw = if title.is_empty() { 0.0 } else { text_width(ui, title, font()) + 6.0 };
    let top = rect.top() + 6.0;
    if title.is_empty() {
        etched(&p, rect);
        return;
    }
    hline(&p, rect.left(), rect.left() + 7.0, top, SHADOW);
    hline(&p, rect.left() + 7.0 + tw, rect.right(), top, SHADOW);
    hline(&p, rect.left(), rect.left() + 7.0, top + 1.0, HILIGHT);
    hline(&p, rect.left() + 7.0 + tw, rect.right(), top + 1.0, HILIGHT);
    vline(&p, rect.left(), top, rect.bottom(), SHADOW);
    vline(&p, rect.left() + 1.0, top, rect.bottom(), HILIGHT);
    vline(&p, rect.right(), top, rect.bottom(), HILIGHT);
    p.line_segment(
        [pos2(rect.right(), top), pos2(rect.right(), rect.bottom())],
        Stroke::new(1.0, HILIGHT),
    );
    p.line_segment(
        [pos2(rect.left(), rect.bottom()), pos2(rect.right(), rect.bottom())],
        Stroke::new(1.0, HILIGHT),
    );
    p.text(pos2(rect.left() + 10.0, top), Align2::LEFT_CENTER, title, font(), TEXT);
}

/// 竖直滚动条（经典 16px）。返回偏移量是否被改变。
pub fn scrollbar_v(ui: &mut Ui, rect: Rect, content_h: f32, view_h: f32, offset: &mut f32) -> bool {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CR, FACE);
    vline(&p, rect.left(), rect.top(), rect.bottom(), HILIGHT);
    let track = rect.shrink2(vec2(1.0, 0.0));
    // 上下箭头按钮
    let btn = 16.0_f32.min(track.height() / 2.0);
    let up = Rect::from_min_size(track.min, vec2(track.width(), btn));
    let down = Rect::from_min_size(pos2(track.left(), track.bottom() - btn), vec2(track.width(), btn));
    raised(&p, up, FACE);
    raised(&p, down, FACE);
    let c1 = up.center();
    let c2 = down.center();
    p.add(egui::Shape::convex_polygon(
        vec![pos2(c1.x - 3.5, c1.y + 2.0), pos2(c1.x + 3.5, c1.y + 2.0), pos2(c1.x, c1.y - 2.5)],
        Color32::BLACK,
        Stroke::NONE,
    ));
    p.add(egui::Shape::convex_polygon(
        vec![pos2(c2.x - 3.5, c2.y - 2.0), pos2(c2.x + 3.5, c2.y - 2.0), pos2(c2.x, c2.y + 2.5)],
        Color32::BLACK,
        Stroke::NONE,
    ));

    let area = Rect::from_min_max(pos2(track.left(), track.top() + btn), pos2(track.right(), track.bottom() - btn));
    let max_off = (content_h - view_h).max(0.0);
    let changed = false;
    if max_off <= 0.0 {
        return changed;
    }
    let thumb_h = (area.height() * (view_h / content_h)).max(16.0).min(area.height());
    let t = (*offset / max_off).clamp(0.0, 1.0);
    let ty = area.top() + (area.height() - thumb_h) * t;
    let thumb = Rect::from_min_size(pos2(area.left(), ty), vec2(area.width(), thumb_h));
    raised(&p, thumb, Color32::from_rgb(0xCD, 0xCD, 0xCD));

    let id = ui.make_persistent_id(("sb", rect.left() as i32, rect.top() as i32));
    let resp = ui.interact(area, id, Sense::click_and_drag());
    if resp.dragged() {
        let dy = resp.drag_delta().y;
        let scale = max_off / (area.height() - thumb_h).max(1.0);
        *offset = (*offset + dy * scale).clamp(0.0, max_off);
        return true;
    }
    if resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let page = view_h * 0.9;
            if pos.y < ty {
                *offset = (*offset - page).max(0.0);
            } else if pos.y > ty + thumb_h {
                *offset = (*offset + page).min(max_off);
            }
            return true;
        }
    }
    changed
}

// ---------------------------------------------------------------------------
// 标题栏（窗口 + 对话框共用）
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CaptionHit {
    None,
    Close,
    Min,
    Max,
    Drag,
}

impl CaptionHit {
    pub fn clicked(self) -> bool {
        matches!(self, CaptionHit::Close | CaptionHit::Min | CaptionHit::Max)
    }
}

/// 画标题栏。`dlg=true` 时高度取 DLG_CAPTION_H、只显示关闭按钮。
/// 画标题栏。`ptr_global` 提供**屏幕绝对**指针坐标（物理像素）；返回 None 时
/// 退化为窗口内坐标（会有跟手误差，仅作兜底）。
pub fn caption(
    ui: &mut Ui,
    rect: Rect,
    title: &str,
    icon: Option<&egui::TextureHandle>,
    dlg: bool,
    maximized: bool,
) -> CaptionHit {
    caption_with_pointer(ui, rect, title, icon, dlg, maximized, &|| None)
}

pub fn caption_with_pointer(
    ui: &mut Ui,
    rect: Rect,
    title: &str,
    icon: Option<&egui::TextureHandle>,
    dlg: bool,
    maximized: bool,
    _ptr_global: &dyn Fn() -> Option<(f32, f32)>,
) -> CaptionHit {
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CR, CAPTION_BG);
    hline(&p, rect.left(), rect.right(), rect.bottom() - 1.0, SHADOW);

    let n_btn = if dlg { 1 } else { 3 };
    let bw = if dlg { 32.0 } else { TITLE_BTN_W };
    let mut hit = CaptionHit::None;
    let mut x = rect.right() - bw * n_btn as f32;
    let mut glyphs: Vec<(Rect, u8)> = Vec::new();
    // 顺序：最小化、最大化、关闭
    if !dlg {
        glyphs.push((Rect::from_min_size(pos2(x, rect.top()), vec2(bw, rect.height())), 0));
        x += bw;
        glyphs.push((Rect::from_min_size(pos2(x, rect.top()), vec2(bw, rect.height())), 1));
        x += bw;
    }
    glyphs.push((Rect::from_min_size(pos2(x, rect.top()), vec2(bw, rect.height())), 2));

    for (r, kind) in glyphs {
        let id = ui.make_persistent_id(("capbtn", r.left() as i32, dlg));
        let resp = ui.interact(r, id, Sense::click());
        let hot = resp.hovered();
        if hot {
            let bg = match kind {
                2 => CLOSE_HOT,
                _ => Color32::from_rgb(0xE5, 0xE5, 0xE5),
            };
            p.rect_filled(r, CR, bg);
            let fg = if kind == 2 { Color32::WHITE } else { Color32::BLACK };
            draw_glyph(&p, r, kind, fg);
        } else {
            draw_glyph(&p, r, kind, Color32::BLACK);
        }
        if resp.clicked() {
            hit = match kind {
                0 => CaptionHit::Min,
                1 => CaptionHit::Max,
                _ => CaptionHit::Close,
            };
        }
    }

    // 图标 + 标题
    let mut tx = rect.left() + 8.0;
    if let Some(tex) = icon {
        let ir = Rect::from_center_size(pos2(rect.left() + 16.0, rect.center().y), vec2(16.0, 16.0));
        p.image(tex.id(), ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        tx = ir.right() + 6.0;
    }
    let avail = x - tx - 6.0;
    p.text(
        pos2(tx, rect.center().y),
        Align2::LEFT_CENTER,
        ellipsize(ui, title, FontId::proportional(12.0), avail),
        FontId::proportional(12.0),
        TEXT,
    );

    // 拖动区：标题文字与按钮之间
    let drag = Rect::from_min_max(rect.min, pos2(x - 1.0, rect.bottom()));
    let id = ui.make_persistent_id(("captiondrag", rect.left() as i32, rect.top() as i32));
    let d = ui.interact(drag, id, Sense::click_and_drag());
    if std::env::var_os("LNZIP_DEBUG").is_some() && (d.hovered() || d.drag_started() || d.clicked()) {
        eprintln!(
            "[cap] drag={drag:?} ptr={:?} hovered={} drag_started={} clip={:?}",
            ui.input(|i| i.pointer.interact_pos()),
            d.hovered(),
            d.drag_started(),
            ui.clip_rect()
        );
    }

    // 拖动不在这里做：见 `caption_drag()`。标题栏可能被进度框/对话框的遮挡层
    // 盖住（用户实测：进度条一出来窗口就动不了），所以拖动必须放在**最上层**的
    // 独立热区里，而不是跟着背景层一起画。
    let _ = &d;
    if d.double_clicked() {
        hit = CaptionHit::Max;
    }
    // 最大化时右上角按钮图标要反映状态
    if maximized {
        let r = Rect::from_min_size(pos2(rect.right() - bw * 2.0, rect.top()), vec2(bw, rect.height()));
        draw_glyph(&p, r, 3, Color32::BLACK);
    }
    hit
}

fn draw_glyph(p: &Painter, r: Rect, kind: u8, fg: Color32) {
    let c = r.center();
    match kind {
        0 => {
            // 最小化
            p.line_segment([pos2(c.x - 5.0, c.y + 4.0), pos2(c.x + 5.0, c.y + 4.0)], Stroke::new(1.2, fg));
        }
        1 => {
            // 最大化
            p.rect_stroke(
                Rect::from_center_size(c, vec2(9.0, 9.0)),
                CR,
                Stroke::new(1.2, fg),
                StrokeKind::Inside,
            );
        }
        3 => {
            // 还原
            p.rect_stroke(
                Rect::from_center_size(c + vec2(-1.0, 1.0), vec2(8.0, 8.0)),
                CR,
                Stroke::new(1.2, fg),
                StrokeKind::Inside,
            );
            p.line_segment(
                [pos2(c.x - 2.0, c.y - 4.0), pos2(c.x + 4.0, c.y - 4.0)],
                Stroke::new(1.2, fg),
            );
        }
        _ => {
            let d = 4.5;
            p.line_segment([pos2(c.x - d, c.y - d), pos2(c.x + d, c.y + d)], Stroke::new(1.4, fg));
            p.line_segment([pos2(c.x + d, c.y - d), pos2(c.x - d, c.y + d)], Stroke::new(1.4, fg));
        }
    }
}

// ---------------------------------------------------------------------------
// 页签（对话框：常规 / 高级 / 选项 …）
// ---------------------------------------------------------------------------

/// 画页签条，返回被点中的页签下标。
pub fn tabs(ui: &mut Ui, rect: Rect, titles: &[&str], current: usize) -> Option<usize> {
    let p = ui.painter().with_clip_rect(rect.expand(2.0));
    let mut x = rect.left() + 2.0;
    let mut clicked = None;
    for (i, t) in titles.iter().enumerate() {
        let w = text_width(ui, t, font()) + 14.0;
        let h = if i == current { rect.height() + 2.0 } else { rect.height() - 2.0 };
        let r = Rect::from_min_size(pos2(x, rect.bottom() - h), vec2(w, h));
        let id = ui.make_persistent_id(("tab", i));
        let resp = ui.interact(r, id, Sense::click());
        // 页签体
        let face = if i == current { FACE } else { Color32::from_rgb(0xE4, 0xE4, 0xE4) };
        p.rect_filled(r, CR, face);
        p.line_segment([r.left_top(), r.right_top()], Stroke::new(1.0, HILIGHT));
        p.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.0, HILIGHT));
        p.line_segment([r.right_top(), r.right_bottom()], Stroke::new(1.0, SHADOW));
        if i != current {
            p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1.0, SHADOW));
        }
        p.text(r.center() + vec2(0.0, -1.0), Align2::CENTER_CENTER, t, font(), TEXT);
        if i == current {
            // 抹掉与内容区之间的分隔
            p.line_segment([pos2(r.left() + 1.0, r.bottom()), pos2(r.right() - 1.0, r.bottom())], Stroke::new(1.0, face));
        }
        if resp.clicked() {
            clicked = Some(i);
        }
        x += w + 2.0;
    }
    // 页签条下方的横线
    let ty = rect.bottom();
    let start = x;
    if start < rect.right() {
        hline(&p, start, rect.right(), ty, SHADOW);
        hline(&p, start, rect.right(), ty + 1.0, HILIGHT);
    }
    clicked
}

/// 简单树节点绘制（解压对话框的目标目录树）。
pub fn tree_row(ui: &mut Ui, rect: Rect, depth: usize, label: &str, selected: bool, has_children: bool, expanded: bool) -> Response {
    let id = ui.make_persistent_id(("tree", rect.top() as i32, depth, label));
    let resp = ui.interact(rect, id, Sense::click());
    let p = ui.painter().with_clip_rect(rect);
    if selected {
        p.rect_filled(rect, CR, SEL_BG);
    }
    let x = rect.left() + 4.0 + depth as f32 * 14.0;
    if has_children {
        let c = pos2(x + 5.0, rect.center().y);
        let col = if selected { SEL_TEXT } else { TEXT };
        if expanded {
            p.add(egui::Shape::convex_polygon(
                vec![pos2(c.x - 3.5, c.y - 2.0), pos2(c.x + 3.5, c.y - 2.0), pos2(c.x, c.y + 2.5)],
                col,
                Stroke::NONE,
            ));
        } else {
            p.add(egui::Shape::convex_polygon(
                vec![pos2(c.x - 2.0, c.y - 3.5), pos2(c.x + 2.5, c.y), pos2(c.x - 2.0, c.y + 3.5)],
                col,
                Stroke::NONE,
            ));
        }
    }
    let icon_r = Rect::from_center_size(pos2(x + 18.0, rect.center().y), vec2(ICON16, ICON16));
    crate::icons::paint_file(&p.with_clip_rect(icon_r), icon_r, crate::icons::FileIconKind::Folder);
    let color = if selected { SEL_TEXT } else { TEXT };
    p.text(
        pos2(icon_r.right() + 4.0, rect.center().y),
        Align2::LEFT_CENTER,
        ellipsize(ui, label, font(), rect.right() - icon_r.right() - 8.0),
        font(),
        color,
    );
    resp
}

/// 用于点击外部关闭弹出层：返回指针是否落在 rect 内。
pub fn pointer_inside(ctx: &Context, rect: Rect) -> bool {
    ctx.input(|i| i.pointer.hover_pos().map(|p| rect.contains(p)).unwrap_or(false))
}

/// 本帧是否有左键点击（用于弹出层外部关闭判定）。
pub fn any_click(ctx: &Context) -> Option<Pos2> {
    ctx.input(|i| {
        if i.pointer.any_click() {
            i.pointer.interact_pos()
        } else {
            None
        }
    })
}

/// 垂直居中的单行文本。
pub fn label(ui: &mut Ui, rect: Rect, text: &str, color: Color32, align: Align) {
    let p = ui.painter().with_clip_rect(rect);
    let pos = match align {
        Align::Min => pos2(rect.left(), rect.center().y),
        Align::Center => rect.center(),
        Align::Max => pos2(rect.right(), rect.center().y),
    };
    let a2 = match align {
        Align::Min => Align2::LEFT_CENTER,
        Align::Center => Align2::CENTER_CENTER,
        Align::Max => Align2::RIGHT_CENTER,
    };
    p.text(pos, a2, text, font(), color);
}

/// 标题栏拖动热区（最上层）。
///
/// 为什么单独一个 Area：主窗口的标题栏是背景层画的，任何 Foreground 的遮挡层
/// （模态遮挡、进度框遮挡）都会抢走它的输入。把"可拖动"做成 Foreground 的
/// 独立热区，就不受这些层影响。
pub fn caption_drag(
    ctx: &egui::Context,
    rect: Rect,
    id_salt: &str,
    maximized: bool,
    ptr_global: &dyn Fn() -> Option<(f32, f32)>,
) -> bool {
    if maximized || rect.width() < 20.0 {
        return false;
    }
    let mut toggled = false;
    egui::Area::new(egui::Id::unique(("capdrag-overlay", id_salt)))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let resp = ui.interact(rect, ui.scope_id().with("drag"), Sense::click_and_drag());
            if std::env::var_os("LNZIP_DEBUG").is_some()
                && (resp.hovered() || resp.drag_started() || resp.dragged())
            {
                eprintln!(
                    "[ovl] id={id_salt} rect={rect:?} ptr={:?} hovered={} started={} dragged={}",
                    ctx.input(|i| i.pointer.interact_pos()),
                    resp.hovered(),
                    resp.drag_started(),
                    resp.dragged()
                );
            }
            let ppp = ctx.pixels_per_point().max(0.1);
            let vpos_id = ui.scope_id().with("vpos");
            let start_id = ui.scope_id().with("start");
            if resp.drag_started() {
                let outer = ctx.input(|i| i.viewport().outer_rect.map(|r| r.min));
                let g = ptr_global()
                    .map(|(x, y)| egui::pos2(x / ppp, y / ppp))
                    .or_else(|| ctx.input(|i| i.pointer.interact_pos()));
                if let (Some(outer), Some(g)) = (outer, g) {
                    ui.data_mut(|m| {
                        m.insert_temp(vpos_id, outer);
                        m.insert_temp(start_id, g);
                    });
                }
            }
            if resp.dragged() {
                let st = ui
                    .data(|m| m.get_temp::<egui::Pos2>(start_id))
                    .zip(ui.data(|m| m.get_temp::<egui::Pos2>(vpos_id)));
                let g_now = ptr_global()
                    .map(|(x, y)| egui::pos2(x / ppp, y / ppp))
                    .or_else(|| ctx.input(|i| i.pointer.interact_pos()));
                if let (Some((g0, v0)), Some(g1)) = (st, g_now) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(v0 + (g1 - g0)));
                }
            }
            if resp.drag_stopped() {
                ui.data_mut(|m| {
                    m.remove_temp::<egui::Pos2>(vpos_id);
                    m.remove_temp::<egui::Pos2>(start_id);
                });
            }
            if resp.double_clicked() {
                toggled = true;
            }
        });
    toggled
}

/// 统一的"下拉列表"外观：白底 + 1px 边框 + 轻微投影 + 悬停整行高亮，
/// 文字左边距 4（不留菜单那种勾号空档）。
///
/// 所有下拉（格式/级别/覆盖方式/口令/地址栏历史…）都必须走这里，
/// 避免像以前那样各画一套、灰底白底混着来。
pub fn popup_list(ui: &mut Ui, panel: Rect, items: &[String], hot: Option<usize>) -> Option<usize> {
    let item_h = MENU_POPUP_ITEM_H;
    let p = ui.painter().with_clip_rect(panel.expand(6.0));
    p.rect_filled(panel.translate(vec2(2.0, 2.0)), egui::CornerRadius::ZERO, Color32::from_black_alpha(48));
    p.rect_filled(panel, egui::CornerRadius::ZERO, LIST_BG);
    p.rect_stroke(
        panel,
        egui::CornerRadius::ZERO,
        Stroke::new(1.0, SHADOW),
        StrokeKind::Inside,
    );
    let mut picked = None;
    for (i, it) in items.iter().enumerate() {
        let row = Rect::from_min_size(
            pos2(panel.left() + 1.0, panel.top() + 2.0 + i as f32 * item_h),
            vec2((panel.width() - 2.0).max(1.0), item_h),
        );
        if row.bottom() > panel.bottom() {
            break;
        }
        let rid = ui.make_persistent_id(("popup-list-row", panel.left() as i32, i));
        let resp = ui.interact(row, rid, Sense::click());
        if hot == Some(i) || resp.hovered() {
            p.rect_filled(row, egui::CornerRadius::ZERO, HOT_BG);
        }
        p.text(
            pos2(row.left() + 4.0, row.center().y),
            Align2::LEFT_CENTER,
            ellipsize(ui, it, font(), row.width() - 8.0),
            font(),
            TEXT,
        );
        if resp.clicked() {
            picked = Some(i);
        }
    }
    picked
}
