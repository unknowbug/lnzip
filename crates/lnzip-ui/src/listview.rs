//! 文件列表控件（详细信息 / 列表 / 大图标 三视图）。
//!
//! 全部自绘：表头、列宽拖拽、排序箭头、行选中、框选、键盘导航、经典滚动条。

use egui::{pos2, vec2, Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke, Ui};
use lnzip_core::model::{format_bytes_grouped, SortKey, COLUMN_WIDTHS, COLUMNS};

use crate::icons::{paint_file, FileIconKind};
use crate::theme::*;
use crate::widgets::{ellipsize, raised, sunken, text_width, CR};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViewMode {
    Details,
    List,
    Icons,
}

impl ViewMode {
    pub fn label(self) -> &'static str {
        match self {
            ViewMode::Details => "详细信息",
            ViewMode::List => "列表",
            ViewMode::Icons => "大图标",
        }
    }
}

/// 列表一行（由 app 侧从文件系统或归档条目填充）。
#[derive(Clone, Debug, Default)]
pub struct ListRow {
    pub name: String,
    pub icon: Option<FileIconKind>,
    pub is_dir: bool,
    pub size: u64,
    /// 目录 / 未知尺寸时为 false，单元格留空
    pub size_known: bool,
    pub packed: u64,
    pub packed_known: bool,
    pub kind: String,
    pub modified: String,
    pub crc: String,
    pub attrs: String,
}

#[derive(Clone, Debug)]
pub struct ListState {
    pub sel: std::collections::BTreeSet<usize>,
    pub focus: usize,
    pub anchor: usize,
    pub scroll: f32,
    pub sort_key: SortKey,
    pub sort_asc: bool,
    pub cols: [f32; 7],
    pub view: ViewMode,
}

impl Default for ListState {
    fn default() -> Self {
        Self {
            sel: Default::default(),
            focus: 0,
            anchor: 0,
            scroll: 0.0,
            sort_key: SortKey::Name,
            sort_asc: true,
            cols: COLUMN_WIDTHS,
            view: ViewMode::Details,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ListOut {
    pub clicked: bool,
    pub double_clicked: bool,
    /// 回车 / 双击触发的「打开」目标
    pub activated: Option<usize>,
    /// 右键选中的行（用于上下文菜单 / 属性）
    pub context: Option<usize>,
    pub sort_changed: bool,
    pub selection_changed: bool,
    pub cols_changed: bool,
    /// 键盘导航产生（用于 app 做滚动跟随）
    pub navigated: bool,
}

fn row_rect(body: Rect, i: usize, scroll: f32) -> Rect {
    let y = body.top() + i as f32 * ROW_H - scroll;
    Rect::from_min_size(pos2(body.left(), y), vec2(body.width(), ROW_H))
}

/// 列左边界
pub fn col_x(cols: &[f32; 7], i: usize) -> f32 {
    cols[..i].iter().sum()
}

/// 画列表。`rows` 已排序，`parent_row` 为 true 时第 0 行是「..」。
pub fn listview(
    ui: &mut Ui,
    area: Rect,
    rows: &[ListRow],
    st: &mut ListState,
    parent_row: bool,
) -> ListOut {
    let mut out = ListOut::default();
    // 行数上限修正
    if st.sel.iter().any(|&i| i >= rows.len()) {
        let keep: std::collections::BTreeSet<usize> = st.sel.iter().copied().filter(|&i| i < rows.len()).collect();
        st.sel = keep;
        out.selection_changed = true;
    }
    st.focus = st.focus.min(rows.len().saturating_sub(1));

    // 吸附滚动位置到行边界（鼠标滚轮是像素级的，列表按行对齐）
    let rowh = ROW_H;
    st.scroll = (st.scroll / rowh).round() * rowh;

    match st.view {
        ViewMode::Details => list_details(ui, area, rows, st, &mut out),
        ViewMode::List => list_simple(ui, area, rows, st, &mut out),
        ViewMode::Icons => list_icons(ui, area, rows, st, &mut out),
    }
    let _ = parent_row;
    out
}

// ---------------------------------------------------------------------------
// 详细信息视图
// ---------------------------------------------------------------------------

fn header_area(area: Rect) -> Rect {
    Rect::from_min_size(area.min, vec2(area.width(), HEADER_H))
}

/// 按列内容算自适应宽度（表头标题 + 所有行里最宽的那个 + 内边距）
fn fit_col_width(ui: &mut Ui, col: usize, rows: &[ListRow]) -> f32 {
    let f = font();
    let mut widest = text_width(ui, COLUMNS[col], f.clone());
    for r in rows {
        let text = match col {
            0 => r.name.clone(),
            1 => {
                if r.size_known {
                    format_bytes_grouped(r.size)
                } else {
                    String::new()
                }
            }
            2 => {
                if r.packed_known {
                    format_bytes_grouped(r.packed)
                } else {
                    String::new()
                }
            }
            3 => r.kind.clone(),
            4 => r.modified.clone(),
            5 => r.crc.clone(),
            _ => r.attrs.clone(),
        };
        if !text.is_empty() {
            widest = widest.max(text_width(ui, &text, f.clone()));
        }
    }
    (widest + 18.0).clamp(40.0, 900.0)
}

fn list_details(ui: &mut Ui, area: Rect, rows: &[ListRow], st: &mut ListState, out: &mut ListOut) {
    let head = header_area(area);
    let body = Rect::from_min_max(pos2(area.left(), area.top() + HEADER_H), area.max);
    let sb_w = SCROLLBAR_W;

    // ---- 表头 ----
    let hp = ui.painter().with_clip_rect(head.expand(2.0));
    raised(&hp, head, FACE);
    let mut x = head.left();
    let total: f32 = st.cols.iter().sum();
    for (i, title) in COLUMNS.iter().enumerate() {
        let w = if i == 6 { (head.width() - sb_w - col_x(&st.cols, 6)).max(40.0) } else { st.cols[i] };
        let cr = Rect::from_min_size(pos2(x, head.top()), vec2(w, head.height() - 2.0));
        // ---- 列分隔线：只在 ±3px 内可拖动 / 双击自适应 ----
        let mut sep_hover = false;
        if i > 0 {
            let sep = Rect::from_min_max(
                pos2(x - 3.0, head.top() + 1.0),
                pos2(x + 3.0, head.bottom() - 2.0),
            );
            let sid = ui.make_persistent_id(("hdr-sep", i));
            let sresp = ui.interact(sep, sid, Sense::click_and_drag());
            sep_hover = sresp.hovered() || sresp.dragged();
            if sep_hover {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if sresp.double_clicked() {
                // 双击分隔线 = 按内容自适应前一列宽度
                st.cols[i - 1] = fit_col_width(ui, i - 1, rows);
                out.cols_changed = true;
            } else if sresp.dragged() {
                st.cols[i - 1] = (st.cols[i - 1] + sresp.drag_delta().x).clamp(40.0, 900.0);
                out.cols_changed = true;
            }
        }
        // 分隔线
        if i > 0 {
            crate::widgets::vline(&hp, x, head.top() + 2.0, head.bottom() - 3.0, SHADOW);
            crate::widgets::vline(&hp, x + 1.0, head.top() + 2.0, head.bottom() - 3.0, HILIGHT);
        }
        let lit = *title == st.sort_key.to_string();
        let tw = text_width(ui, title, font());
        let tx = match i {
            1 | 2 => cr.right() - 6.0 - tw,
            _ => cr.left() + 4.0,
        };
        let a2 = Align2::LEFT_CENTER;
        hp.text(pos2(tx, cr.center().y), a2, *title, font(), TEXT);
        if lit {
            let ax = if i == 1 || i == 2 { cr.left() + 3.0 } else { cr.left() + 6.0 + tw };
            let c = pos2(ax, cr.center().y);
            if st.sort_asc {
                hp.add(egui::Shape::convex_polygon(
                    vec![pos2(c.x - 3.0, c.y + 2.0), pos2(c.x + 3.0, c.y + 2.0), pos2(c.x, c.y - 2.5)],
                    TEXT,
                    Stroke::NONE,
                ));
            } else {
                hp.add(egui::Shape::convex_polygon(
                    vec![pos2(c.x - 3.0, c.y - 2.0), pos2(c.x + 3.0, c.y - 2.0), pos2(c.x, c.y + 2.5)],
                    TEXT,
                    Stroke::NONE,
                ));
            }
        }
        // 标题点击只负责排序（原来整格都能拖动列宽，导致"随便一拖列就变宽"）
        let id = ui.make_persistent_id(("hdr", i));
        let resp = ui.interact(cr, id, Sense::click());
        if resp.clicked() && !sep_hover {
            let key = SortKey::from_index(i);
            if st.sort_key == key {
                st.sort_asc = !st.sort_asc;
            } else {
                st.sort_key = key;
                st.sort_asc = true;
            }
            out.sort_changed = true;
        }
        x += w;
        if x > head.right() {
            break;
        }
    }
    let _ = total;

    // ---- 主体 ----
    sunken(ui.painter(), body, LIST_BG);
    let view_w = body.width() - sb_w - 2.0;
    let view_h = body.height() - 2.0;
    let content_h = rows.len() as f32 * ROW_H;
    let max_scroll = (content_h - view_h).max(0.0);
    st.scroll = st.scroll.clamp(0.0, max_scroll);

    let clip = Rect::from_min_size(pos2(body.left() + 1.0, body.top() + 1.0), vec2(view_w, view_h));
    let p = ui.painter().with_clip_rect(clip);

    let first = ((st.scroll / ROW_H).floor() as usize).saturating_sub(1);
    let last = (((st.scroll + view_h) / ROW_H).ceil() as usize + 1).min(rows.len());
    for i in first..last {
        draw_detail_row(ui, &p, clip, body, i, rows, st, clip.width());
    }

    // 焦点虚线框
    if !st.sel.is_empty() && st.focus < rows.len() {
        let r = row_rect(clip, st.focus, st.scroll);
        if r.bottom() > clip.top() && r.top() < clip.bottom() {
            dotted_rect(&p, r.shrink(1.0), Color32::WHITE);
        }
    }

    // ---- 交互：鼠标 ----
    let id = ui.make_persistent_id("listbody");
    let resp = ui.interact(clip, id, Sense::click_and_drag());
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.clicked() || resp.secondary_clicked() {
            let row = ((pos.y - clip.top() + st.scroll) / ROW_H).floor();
            if row >= 0.0 && (row as usize) < rows.len() {
                let i = row as usize;
                if resp.secondary_clicked() {
                    if !st.sel.contains(&i) {
                        st.sel.clear();
                        st.sel.insert(i);
                        st.focus = i;
                        st.anchor = i;
                        out.selection_changed = true;
                    }
                    out.context = Some(i);
                } else {
                    let (ctrl, shift) = ui.input(|inp| (inp.modifiers.ctrl, inp.modifiers.shift));
                    if shift {
                        let (a, b) = if st.anchor <= i { (st.anchor, i) } else { (i, st.anchor) };
                        st.sel.clear();
                        for k in a..=b {
                            st.sel.insert(k);
                        }
                        st.focus = i;
                        out.selection_changed = true;
                    } else if ctrl {
                        if !st.sel.remove(&i) {
                            st.sel.insert(i);
                        }
                        st.focus = i;
                        st.anchor = i;
                        out.selection_changed = true;
                    } else {
                        st.sel.clear();
                        st.sel.insert(i);
                        st.focus = i;
                        st.anchor = i;
                        out.selection_changed = true;
                    }
                    out.clicked = true;
                }
                if resp.double_clicked() {
                    out.double_clicked = true;
                    out.activated = Some(i);
                }
            } else {
                // 空白区：取消选择
                let ctrl_now = ui.input(|inp| inp.modifiers.ctrl);
                if !ctrl_now && !st.sel.is_empty() {
                    st.sel.clear();
                    out.selection_changed = true;
                }
                out.clicked = true;
            }
        }
    }

    // ---- 滚动 ----
    if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy.abs() > 0.0 {
            st.scroll = (st.scroll - dy).clamp(0.0, max_scroll);
        }
    }

    // ---- 键盘 ----
    keyboard(ui, rows, st, out, max_scroll, view_h);

    // ---- 滚动条 ----
    let sbr = Rect::from_min_size(pos2(body.right() - sb_w - 1.0, body.top() + 1.0), vec2(sb_w, view_h));
    if content_h > view_h {
        crate::widgets::scrollbar_v(ui, sbr, content_h, view_h, &mut st.scroll);
    }
}

#[allow(clippy::too_many_arguments)] // 明细行需要一堆列宽/状态，拆结构体反而更绕
fn draw_detail_row(
    ui: &Ui,
    p: &egui::Painter,
    clip: Rect,
    body: Rect,
    i: usize,
    rows: &[ListRow],
    st: &ListState,
    view_w: f32,
) {
    let Some(row) = rows.get(i) else { return };
    let r = row_rect(Rect::from_min_size(clip.min, vec2(view_w, clip.height())), i, st.scroll);
    if r.bottom() < clip.top() || r.top() > clip.bottom() {
        return;
    }
    let selected = st.sel.contains(&i);
    if selected {
        p.rect_filled(stripe(r, clip), CR, SEL_BG);
    }
    let color = if selected { SEL_TEXT } else { TEXT };
    let fontd = font();

    // 图标
    let icon_r = Rect::from_min_size(pos2(r.left() + LIST_ICON_DX, r.center().y - ICON16 / 2.0), vec2(ICON16, ICON16));
    if icon_r.right() < clip.right() {
        if let Some(k) = row.icon {
            paint_file(&p.with_clip_rect(icon_r), icon_r, k);
        }
    }

    // 名称
    let name_r = Rect::from_min_size(pos2(r.left(), r.top()), vec2(st.cols[0] - 2.0, r.height()));
    let name_clip = name_r.intersect(clip);
    if name_clip.width() > 4.0 {
        let np = p.with_clip_rect(name_clip);
        np.text(
            pos2(name_r.left() + LIST_TEXT_DX, name_r.center().y),
            Align2::LEFT_CENTER,
            ellipsize(ui, &row.name, fontd.clone(), st.cols[0] - LIST_TEXT_DX - 4.0),
            fontd.clone(),
            color,
        );
    }

    let mut x = body.left() + col_x(&st.cols, 1);
    // 大小 / 压缩后（右对齐）
    for (k, (w, known, val)) in [
        (st.cols[1], row.size_known, row.size),
        (st.cols[2], row.packed_known, row.packed),
    ]
    .iter()
    .enumerate()
    {
        let cell = Rect::from_min_size(pos2(x, r.top()), vec2(*w, r.height()));
        let cc = cell.intersect(clip);
        if cc.width() > 4.0 && *known {
            let cp = p.with_clip_rect(cc);
            cp.text(
                pos2(cell.right() - 6.0, cell.center().y),
                Align2::RIGHT_CENTER,
                format_bytes_grouped(*val),
                fontd.clone(),
                color,
            );
        }
        x += *w;
        let _ = k;
    }
    // 类型 / 修改时间 / CRC32 / 属性
    for (idx, text) in [
        (3usize, &row.kind),
        (4, &row.modified),
        (5, &row.crc),
        (6, &row.attrs),
    ] {
        let w = if idx == 6 { (body.width() - SCROLLBAR_W - 2.0 - x).max(30.0) } else { st.cols[idx] };
        let cell = Rect::from_min_size(pos2(x, r.top()), vec2(w, r.height()));
        let cc = cell.intersect(clip);
        if cc.width() > 4.0 {
            let cp = p.with_clip_rect(cc);
            cp.text(
                pos2(cell.left() + 4.0, cell.center().y),
                Align2::LEFT_CENTER,
                ellipsize(ui, text, fontd.clone(), w - 7.0),
                fontd.clone(),
                color,
            );
        }
        x += w;
    }
}

/// 把行矩形裁到裁剪区（避免选中色溢出上下边）
fn stripe(r: Rect, clip: Rect) -> Rect {
    Rect::from_min_max(pos2(r.left(), r.top().max(clip.top())), pos2(r.right(), r.bottom().min(clip.bottom())))
}

fn dotted_rect(p: &egui::Painter, r: Rect, color: Color32) {
    let mut x = r.left();
    while x < r.right() {
        let x2 = (x + 2.0).min(r.right());
        p.line_segment([pos2(x, r.top()), pos2(x2, r.top())], Stroke::new(1.0, color));
        p.line_segment([pos2(x, r.bottom()), pos2(x2, r.bottom())], Stroke::new(1.0, color));
        x += 4.0;
    }
    let mut y = r.top();
    while y < r.bottom() {
        let y2 = (y + 2.0).min(r.bottom());
        p.line_segment([pos2(r.left(), y), pos2(r.left(), y2)], Stroke::new(1.0, color));
        p.line_segment([pos2(r.right(), y), pos2(r.right(), y2)], Stroke::new(1.0, color));
        y += 4.0;
    }
}

// ---------------------------------------------------------------------------
// 列表视图（单列）
// ---------------------------------------------------------------------------

fn list_simple(ui: &mut Ui, area: Rect, rows: &[ListRow], st: &mut ListState, out: &mut ListOut) {
    let body = area;
    let sb_w = SCROLLBAR_W;
    sunken(ui.painter(), body, LIST_BG);
    let view_w = body.width() - sb_w - 2.0;
    let view_h = body.height() - 2.0;
    let content_h = rows.len() as f32 * ROW_H;
    let max_scroll = (content_h - view_h).max(0.0);
    st.scroll = st.scroll.clamp(0.0, max_scroll);
    let clip = Rect::from_min_size(pos2(body.left() + 1.0, body.top() + 1.0), vec2(view_w, view_h));
    let p = ui.painter().with_clip_rect(clip);
    let first = ((st.scroll / ROW_H).floor() as usize).saturating_sub(1);
    let last = (((st.scroll + view_h) / ROW_H).ceil() as usize + 1).min(rows.len());
    for (i, row) in rows.iter().enumerate().take(last).skip(first) {
        let r = row_rect(clip, i, st.scroll);
        if r.bottom() < clip.top() || r.top() > clip.bottom() {
            continue;
        }
        let selected = st.sel.contains(&i);
        if selected {
            p.rect_filled(stripe(r, clip), CR, SEL_BG);
        }
        let color = if selected { SEL_TEXT } else { TEXT };
        let icon_r = Rect::from_min_size(pos2(r.left() + LIST_ICON_DX, r.center().y - ICON16 / 2.0), vec2(ICON16, ICON16));
        if let Some(k) = row.icon {
            paint_file(&p.with_clip_rect(icon_r), icon_r, k);
        }
        p.text(
            pos2(icon_r.right() + 4.0, r.center().y),
            Align2::LEFT_CENTER,
            ellipsize(ui, &row.name, font(), clip.width() - 30.0),
            font(),
            color,
        );
    }
    let id = ui.make_persistent_id("listsimple");
    let resp = ui.interact(clip, id, Sense::click_and_drag());
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.clicked() || resp.secondary_clicked() {
            let row = ((pos.y - clip.top() + st.scroll) / ROW_H).floor();
            if row >= 0.0 && (row as usize) < rows.len() {
                let i = row as usize;
                if resp.secondary_clicked() {
                    if !st.sel.contains(&i) {
                        st.sel.clear();
                        st.sel.insert(i);
                        st.focus = i;
                    }
                    out.context = Some(i);
                } else {
                    let (ctrl, shift) = ui.input(|inp| (inp.modifiers.ctrl, inp.modifiers.shift));
                    if shift {
                        let (a, b) = if st.anchor <= i { (st.anchor, i) } else { (i, st.anchor) };
                        st.sel.clear();
                        for k in a..=b {
                            st.sel.insert(k);
                        }
                        st.focus = i;
                    } else if ctrl {
                        if !st.sel.remove(&i) {
                            st.sel.insert(i);
                        }
                        st.focus = i;
                        st.anchor = i;
                    } else {
                        st.sel.clear();
                        st.sel.insert(i);
                        st.focus = i;
                        st.anchor = i;
                    }
                    out.selection_changed = true;
                    out.clicked = true;
                }
                if resp.double_clicked() {
                    out.double_clicked = true;
                    out.activated = Some(i);
                }
            }
        }
    }
    if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy.abs() > 0.0 {
            st.scroll = (st.scroll - dy).clamp(0.0, max_scroll);
        }
    }
    keyboard(ui, rows, st, out, max_scroll, view_h);
    let sbr = Rect::from_min_size(pos2(body.right() - sb_w - 1.0, body.top() + 1.0), vec2(sb_w, view_h));
    if content_h > view_h {
        crate::widgets::scrollbar_v(ui, sbr, content_h, view_h, &mut st.scroll);
    }
}

// ---------------------------------------------------------------------------
// 大图标视图
// ---------------------------------------------------------------------------

const TILE_W: f32 = 96.0;
const TILE_H: f32 = 62.0;

fn list_icons(ui: &mut Ui, area: Rect, rows: &[ListRow], st: &mut ListState, out: &mut ListOut) {
    let body = area;
    let sb_w = SCROLLBAR_W;
    sunken(ui.painter(), body, LIST_BG);
    let view_w = body.width() - sb_w - 2.0;
    let view_h = body.height() - 2.0;
    let cols = ((view_w / TILE_W).floor() as usize).max(1);
    let nrows = (rows.len() + cols - 1) / cols.max(1);
    let content_h = nrows as f32 * TILE_H;
    let max_scroll = (content_h - view_h).max(0.0);
    st.scroll = st.scroll.clamp(0.0, max_scroll);
    let clip = Rect::from_min_size(pos2(body.left() + 1.0, body.top() + 1.0), vec2(view_w, view_h));
    let p = ui.painter().with_clip_rect(clip);
    let first_row = ((st.scroll / TILE_H).floor() as usize).saturating_sub(1);
    for vr in first_row..nrows {
        let y = clip.top() + vr as f32 * TILE_H - st.scroll;
        if y > clip.bottom() {
            break;
        }
        for c in 0..cols {
            let i = vr * cols + c;
            if i >= rows.len() {
                break;
            }
            let x = clip.left() + c as f32 * TILE_W;
            let r = Rect::from_min_size(pos2(x, y), vec2(TILE_W, TILE_H));
            if st.sel.contains(&i) {
                p.rect_filled(r.shrink(1.0), CR, SEL_BG);
            }
            let color = if st.sel.contains(&i) { SEL_TEXT } else { TEXT };
            let icon_r = Rect::from_center_size(pos2(r.center().x, r.top() + 20.0), vec2(32.0, 32.0));
            if let Some(k) = rows[i].icon {
                paint_file(&p.with_clip_rect(icon_r), icon_r, k);
            }
            let name = ellipsize(ui, &rows[i].name, font(), TILE_W - 8.0);
            p.text(pos2(r.center().x, r.top() + 42.0), Align2::CENTER_CENTER, name, font(), color);
        }
    }
    let id = ui.make_persistent_id("listicons");
    let resp = ui.interact(clip, id, Sense::click_and_drag());
    if let Some(pos) = resp.interact_pointer_pos() {
        if resp.clicked() || resp.secondary_clicked() {
            let vr = ((pos.y - clip.top() + st.scroll) / TILE_H).floor();
            let c = ((pos.x - clip.left()) / TILE_W).floor();
            if vr >= 0.0 && c >= 0.0 {
                let i = vr as usize * cols + c as usize;
                if i < rows.len() {
                    if resp.secondary_clicked() {
                        if !st.sel.contains(&i) {
                            st.sel.clear();
                            st.sel.insert(i);
                            st.focus = i;
                        }
                        out.context = Some(i);
                    } else {
                        let (ctrl, shift) = ui.input(|inp| (inp.modifiers.ctrl, inp.modifiers.shift));
                        if ctrl {
                            if !st.sel.remove(&i) {
                                st.sel.insert(i);
                            }
                        } else if shift {
                            let (a, b) = if st.anchor <= i { (st.anchor, i) } else { (i, st.anchor) };
                            st.sel.clear();
                            for k in a..=b {
                                st.sel.insert(k);
                            }
                        } else {
                            st.sel.clear();
                            st.sel.insert(i);
                            st.anchor = i;
                        }
                        st.focus = i;
                        out.selection_changed = true;
                        out.clicked = true;
                        if resp.double_clicked() {
                            out.double_clicked = true;
                            out.activated = Some(i);
                        }
                    }
                }
            }
        }
    }
    if resp.hovered() {
        let dy = ui.input(|i| i.smooth_scroll_delta.y);
        if dy.abs() > 0.0 {
            st.scroll = (st.scroll - dy).clamp(0.0, max_scroll);
        }
    }
    keyboard(ui, rows, st, out, max_scroll, view_h);
    let sbr = Rect::from_min_size(pos2(body.right() - sb_w - 1.0, body.top() + 1.0), vec2(sb_w, view_h));
    if content_h > view_h {
        crate::widgets::scrollbar_v(ui, sbr, content_h, view_h, &mut st.scroll);
    }
}

// ---------------------------------------------------------------------------
// 键盘导航（列表有焦点且无编辑框占用时生效）
// ---------------------------------------------------------------------------

fn keyboard(ui: &mut Ui, rows: &[ListRow], st: &mut ListState, out: &mut ListOut, max_scroll: f32, view_h: f32) {
    if rows.is_empty() {
        return;
    }
    let editing = ui.memory(|m| m.focused().is_some());
    if editing {
        return;
    }
    let page = ((view_h / ROW_H).floor() as usize).max(1);
    let mut moved = false;
    let mut target: Option<usize> = None;
    let (up, down, pgup, pgdn, home, end, ctrl, shift, enter) = ui.input(|i| {
        (
            i.key_pressed(egui::Key::ArrowUp),
            i.key_pressed(egui::Key::ArrowDown),
            i.key_pressed(egui::Key::PageUp),
            i.key_pressed(egui::Key::PageDown),
            i.key_pressed(egui::Key::Home),
            i.key_pressed(egui::Key::End),
            i.modifiers.ctrl,
            i.modifiers.shift,
            i.key_pressed(egui::Key::Enter),
        )
    });
    let last = rows.len() - 1;
    if up {
        target = Some(st.focus.saturating_sub(1));
        moved = true;
    }
    if down {
        target = Some((st.focus + 1).min(last));
        moved = true;
    }
    if pgup {
        target = Some(st.focus.saturating_sub(page));
        moved = true;
    }
    if pgdn {
        target = Some((st.focus + page).min(last));
        moved = true;
    }
    if home {
        target = Some(0);
        moved = true;
    }
    if end {
        target = Some(last);
        moved = true;
    }
    if ctrl && ui.input(|i| i.key_pressed(egui::Key::A)) {
        st.sel = (0..rows.len()).collect();
        out.selection_changed = true;
    }
    if let Some(t) = target {
        if shift {
            let (a, b) = if st.anchor <= t { (st.anchor, t) } else { (t, st.anchor) };
            st.sel.clear();
            for k in a..=b {
                st.sel.insert(k);
            }
        } else {
            st.sel.clear();
            st.sel.insert(t);
            st.anchor = t;
        }
        st.focus = t;
        out.selection_changed = true;
        // 滚动跟随
        let top = t as f32 * ROW_H;
        let bottom = top + ROW_H;
        if top < st.scroll {
            st.scroll = top;
        } else if bottom > st.scroll + view_h {
            st.scroll = bottom - view_h;
        }
        st.scroll = st.scroll.clamp(0.0, max_scroll);
        out.navigated = true;
    }
    let _ = moved;
    if enter {
        out.activated = Some(st.focus);
    }
}

/// 计算当前选中项（有序）
pub fn selected_indices(st: &ListState) -> Vec<usize> {
    st.sel.iter().copied().collect()
}

/// 折叠同一行内重复绘制用：命中测试（供 app 做 tooltip）
pub fn hit_row(area: Rect, scroll: f32, pos: Pos2) -> Option<usize> {
    if pos.y < area.top() + HEADER_H {
        return None;
    }
    let rel = pos.y - area.top() - HEADER_H + scroll;
    if rel < 0.0 {
        return None;
    }
    Some((rel / ROW_H) as usize)
}

/// 表头排序箭头外框（供截图比对时定位）
pub fn header_rect(area: Rect) -> Rect {
    Rect::from_min_size(area.min, vec2(area.width(), HEADER_H))
}

/// 供 app 初始化列宽
pub fn default_cols() -> [f32; 7] {
    COLUMN_WIDTHS
}

/// 单行高度（供 app 计算窗口最小高度）
pub const fn row_height() -> f32 {
    ROW_H
}

/// 绘制空列表提示（WinRAR 在空目录时留白，不显示提示，此处保留 hook）
pub fn draw_empty_hint(_p: &egui::Painter, _r: Rect) {}

/// 供占位：避免未使用告警
pub fn touch(_: Id, _: FontId, _: &egui::Painter) {}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2, Rect};

    fn area() -> Rect {
        Rect::from_min_size(pos2(0.0, 0.0), vec2(900.0, 500.0))
    }

    #[test]
    fn col_x_is_prefix_sum() {
        let cols = [10.0f32, 20.0, 30.0, 40.0, 50.0, 60.0, 70.0];
        assert_eq!(col_x(&cols, 0), 0.0);
        assert_eq!(col_x(&cols, 1), 10.0);
        assert_eq!(col_x(&cols, 3), 60.0);
        assert_eq!(col_x(&cols, 7), 280.0);
    }

    #[test]
    fn row_rect_tracks_scroll() {
        let a = area();
        let r0 = row_rect(a, 0, 0.0);
        assert_eq!(r0.top(), a.top());
        assert_eq!(r0.height(), ROW_H);
        // 滚动 3 行后，第 3 行的 top 应回到列表顶部
        let r3 = row_rect(a, 3, 3.0 * ROW_H);
        assert!((r3.top() - a.top()).abs() < 0.01);
        // 滚动为零时第 4 行在下三行之后
        let r4 = row_rect(a, 4, 0.0);
        assert!((r4.top() - (a.top() + 4.0 * ROW_H)).abs() < 0.01);
    }

    #[test]
    fn hit_row_respects_header_and_scroll() {
        let a = area();
        // 表头区域内不命中
        assert_eq!(hit_row(a, 0.0, pos2(10.0, a.top() + HEADER_H * 0.5)), None);
        // 表头下方第一行
        assert_eq!(hit_row(a, 0.0, pos2(10.0, a.top() + HEADER_H + 1.0)), Some(0));
        // 第 3 行
        assert_eq!(
            hit_row(a, 0.0, pos2(10.0, a.top() + HEADER_H + 2.5 * ROW_H)),
            Some(2)
        );
        // 滚动一行后，同一屏幕位置应指向下一行
        assert_eq!(
            hit_row(a, ROW_H, pos2(10.0, a.top() + HEADER_H + 1.0)),
            Some(1)
        );
    }

    #[test]
    fn header_rect_spans_full_width() {
        let a = area();
        let h = header_rect(a);
        assert_eq!(h.width(), a.width());
        assert_eq!(h.height(), HEADER_H);
        assert_eq!(h.top(), a.top());
    }

    #[test]
    fn selected_indices_is_sorted_by_set_order() {
        use std::collections::BTreeSet;
        let st = ListState {
            sel: BTreeSet::from([5usize, 1, 3]),
            ..Default::default()
        };
        assert_eq!(selected_indices(&st), vec![1, 3, 5]);
    }
}
