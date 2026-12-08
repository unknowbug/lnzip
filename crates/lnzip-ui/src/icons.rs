//! 矢量图标集：工具栏 24px、文件类型 16px。
//!
//! WinRAR 官方位图图标不随程序再分发，这里按**同一语义同一配色**用形状复刻：
//! 归档一律金色「拉链盒」，操作用蓝箭头 / 红叉 / 绿勾，工具隐喻保持一致。

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Shape, Stroke, StrokeKind};

use crate::theme::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToolIcon {
    Add,
    ExtractTo,
    Test,
    View,
    Delete,
    Find,
    Wizard,
    Info,
    Repair,
    Estimate,
    VirusScan,
    Comment,
    Protect,
    Sfx,
    Up,
    Refresh,
    Parent,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileIconKind {
    Folder,
    Archive,
    Text,
    Image,
    Audio,
    Video,
    Exe,
    Unknown,
    Up,
}

// ---------------------------------------------------------------------------
// 基础形状
// ---------------------------------------------------------------------------

fn box_archive(p: &Painter, r: Rect, label: Option<&str>) {
    let body = Rect::from_min_max(pos2(r.left() + 2.0, r.top() + 7.0), pos2(r.right() - 2.0, r.bottom() - 2.0));
    p.rect_filled(body, egui::CornerRadius::ZERO, GOLD);
    // 顶部高光 + 底部暗面
    p.rect_filled(
        Rect::from_min_max(body.min, pos2(body.right(), body.top() + 2.0)),
        egui::CornerRadius::ZERO,
        GOLD_LIGHT,
    );
    p.rect_filled(
        Rect::from_min_max(pos2(body.left(), body.bottom() - 2.0), body.max),
        egui::CornerRadius::ZERO,
        GOLD_DARK,
    );
    p.rect_stroke(
        body,
        egui::CornerRadius::ZERO,
        Stroke::new(1.0, Color32::from_rgb(0x5C, 0x45, 0x18)),
        StrokeKind::Inside,
    );
    // 拉链（中间竖条）
    let zip_x = body.center().x + 2.0;
    p.line_segment(
        [pos2(zip_x, body.top() + 2.0), pos2(zip_x, body.bottom() - 2.0)],
        Stroke::new(1.0, GOLD_DARK),
    );
    if let Some(text) = label {
        p.text(
            pos2(body.left() + 3.0, body.center().y + 1.0),
            Align2::LEFT_CENTER,
            text,
            FontId::proportional(8.0),
            Color32::from_rgb(0x3A, 0x2A, 0x08),
        );
    }
}

fn arrow(p: &Painter, from: egui::Pos2, to: egui::Pos2, color: Color32, width: f32) {
    p.line_segment([from, to], Stroke::new(width, color));
    let d = (to - from).normalized();
    let n = vec2(-d.y, d.x);
    let head = 4.5;
    let tip = to;
    let a = tip - d * head + n * head * 0.8;
    let b = tip - d * head - n * head * 0.8;
    p.add(Shape::convex_polygon(vec![tip, a, b], color, Stroke::NONE));
}

fn plus(p: &Painter, c: egui::Pos2, color: Color32, len: f32, w: f32) {
    p.rect_filled(
        Rect::from_center_size(c, vec2(len, w)),
        egui::CornerRadius::ZERO,
        color,
    );
    p.rect_filled(
        Rect::from_center_size(c, vec2(w, len)),
        egui::CornerRadius::ZERO,
        color,
    );
}

fn cross(p: &Painter, r: Rect, color: Color32, w: f32) {
    p.line_segment([r.left_top(), r.right_bottom()], Stroke::new(w, color));
    p.line_segment([r.right_top(), r.left_bottom()], Stroke::new(w, color));
}

fn check(p: &Painter, c: egui::Pos2, color: Color32, w: f32, s: f32) {
    p.line_segment([c + vec2(-s, 0.0), c + vec2(-s * 0.25, s * 0.7)], Stroke::new(w, color));
    p.line_segment([c + vec2(-s * 0.25, s * 0.7), c + vec2(s, -s * 0.8)], Stroke::new(w, color));
}

fn lens(p: &Painter, c: egui::Pos2, rad: f32, color: Color32) {
    p.circle_stroke(c, rad, Stroke::new(1.6, color));
    p.circle_filled(c, rad - 1.8, ICON_BLUE_LIGHT.gamma_multiply(0.55));
    let d = vec2(0.72, 0.72) * (rad + 3.0);
    p.line_segment([c + vec2(0.72, 0.72) * rad, c + d], Stroke::new(2.2, color));
}

// ---------------------------------------------------------------------------
// 工具栏图标（24×24 逻辑框）
// ---------------------------------------------------------------------------

pub fn paint_tool(p: &Painter, r: Rect, icon: ToolIcon) {
    match icon {
        ToolIcon::Add => {
            box_archive(p, r, Some("7z"));
            let c = pos2(r.right() - 4.5, r.top() + 5.0);
            p.circle_filled(c, 6.0, FACE);
            plus(p, c, Color32::from_rgb(0x1E, 0x7D, 0x2E), 9.0, 2.4);
        }
        ToolIcon::ExtractTo => {
            box_archive(p, r, Some("7z"));
            arrow(
                p,
                pos2(r.left() + 5.0, r.bottom() - 4.0),
                pos2(r.right() - 4.0, r.top() + 6.0),
                ICON_BLUE,
                1.8,
            );
        }
        ToolIcon::Test => {
            box_archive(p, r, None);
            lens(p, pos2(r.right() - 7.0, r.bottom() - 7.0), 4.6, ICON_BLUE);
            p.circle_filled(pos2(r.right() - 7.0, r.bottom() - 7.0), 1.6, Color32::from_rgb(0x1E, 0x7D, 0x2E));
        }
        ToolIcon::View => {
            let page = Rect::from_min_max(pos2(r.left() + 5.0, r.top() + 2.0), pos2(r.right() - 6.0, r.bottom() - 2.0));
            p.rect_filled(page, egui::CornerRadius::ZERO, Color32::WHITE);
            p.rect_stroke(page, egui::CornerRadius::ZERO, Stroke::new(1.0, SHADOW), StrokeKind::Inside);
            for i in 0..4 {
                let y = page.top() + 3.5 + i as f32 * 3.2;
                p.line_segment([pos2(page.left() + 2.5, y), pos2(page.right() - 2.5, y)], Stroke::new(1.0, Color32::from_rgb(0x8A, 0x8A, 0x8A)));
            }
            lens(p, pos2(r.right() - 7.0, r.bottom() - 8.0), 4.2, ICON_BLUE);
        }
        ToolIcon::Delete => {
            box_archive(p, r, None);
            let x = Rect::from_center_size(pos2(r.right() - 7.0, r.top() + 7.0), vec2(9.0, 9.0));
            p.circle_filled(x.center(), 6.0, Color32::WHITE);
            cross(p, x, ICON_RED, 2.0);
        }
        ToolIcon::Find => {
            lens(p, r.center() + vec2(-1.5, -1.5), 6.0, ICON_BLUE);
        }
        ToolIcon::Wizard => {
            // 魔杖 + 星
            let tip = pos2(r.right() - 4.0, r.top() + 3.0);
            p.line_segment([pos2(r.left() + 4.0, r.bottom() - 3.0), tip], Stroke::new(2.6, Color32::from_rgb(0xA0, 0x6C, 0xC8)));
            p.line_segment([pos2(r.left() + 4.0, r.bottom() - 3.0), tip], Stroke::new(1.0, Color32::from_rgb(0xD8, 0xC0, 0xEE)));
            let c = tip + vec2(1.0, -1.5);
            for ang in [0.0f32, 45.0, 90.0, 135.0] {
                let a = ang.to_radians();
                let d = vec2(a.cos(), a.sin()) * 5.0;
                p.line_segment([c - d * 0.45, c + d], Stroke::new(1.3, GOLD));
            }
        }
        ToolIcon::Info => {
            let c = r.center();
            p.circle_filled(c, 9.0, ICON_BLUE);
            p.circle_stroke(c, 9.0, Stroke::new(1.0, Color32::from_rgb(0x1E, 0x45, 0x6E)));
            p.rect_filled(Rect::from_center_size(c + vec2(0.0, -4.4), vec2(2.4, 2.4)), egui::CornerRadius::ZERO, Color32::WHITE);
            p.rect_filled(Rect::from_center_size(c + vec2(0.0, 2.4), vec2(2.4, 8.4)), egui::CornerRadius::ZERO, Color32::WHITE);
        }
        ToolIcon::Repair => {
            box_archive(p, r, None);
            // 扳手
            let a = pos2(r.left() + 3.0, r.bottom() - 3.0);
            let b = pos2(r.right() - 6.0, r.top() + 6.0);
            p.line_segment([a, b], Stroke::new(2.6, Color32::from_rgb(0x8C, 0x8C, 0x8C)));
            p.circle_stroke(b, 3.0, Stroke::new(2.0, Color32::from_rgb(0x8C, 0x8C, 0x8C)));
        }
        ToolIcon::Estimate => {
            box_archive(p, r, None);
            let c = pos2(r.right() - 7.0, r.bottom() - 8.0);
            p.circle_filled(c, 6.5, Color32::WHITE);
            p.circle_stroke(c, 6.5, Stroke::new(1.0, SHADOW));
            p.text(c, Align2::CENTER_CENTER, "%", FontId::proportional(9.0), Color32::from_rgb(0x1E, 0x45, 0x6E));
        }
        ToolIcon::VirusScan => {
            // 盾
            let c = r.center();
            let mut pts = vec![
                pos2(c.x, r.top() + 2.0),
                pos2(r.right() - 4.0, r.top() + 6.0),
                pos2(r.right() - 5.5, r.bottom() - 5.0),
                pos2(c.x, r.bottom() - 1.0),
                pos2(r.left() + 5.5, r.bottom() - 5.0),
                pos2(r.left() + 4.0, r.top() + 6.0),
            ];
            pts.dedup();
            p.add(Shape::convex_polygon(pts, Color32::from_rgb(0x2E, 0x6F, 0xB0), Stroke::new(1.0, Color32::from_rgb(0x14, 0x3A, 0x60))));
            check(p, c + vec2(0.5, 0.5), Color32::WHITE, 2.0, 4.0);
        }
        ToolIcon::Comment => {
            let r2 = Rect::from_min_max(pos2(r.left() + 3.0, r.top() + 4.0), pos2(r.right() - 3.0, r.bottom() - 6.0));
            p.rect_filled(r2, egui::CornerRadius::ZERO, Color32::from_rgb(0xFF, 0xF4, 0xC8));
            p.rect_stroke(r2, egui::CornerRadius::ZERO, Stroke::new(1.0, Color32::from_rgb(0xB8, 0x94, 0x2E)), StrokeKind::Inside);
            p.add(Shape::convex_polygon(
                vec![
                    pos2(r2.left() + 4.0, r2.bottom()),
                    pos2(r2.left() + 11.0, r2.bottom()),
                    pos2(r2.left() + 5.0, r.bottom() - 1.0),
                ],
                Color32::from_rgb(0xFF, 0xF4, 0xC8),
                Stroke::NONE,
            ));
            for i in 0..3 {
                let y = r2.top() + 3.0 + i as f32 * 3.4;
                p.line_segment([pos2(r2.left() + 2.5, y), pos2(r2.right() - 2.5, y)], Stroke::new(1.0, Color32::from_rgb(0x9A, 0x7A, 0x20)));
            }
        }
        ToolIcon::Protect => {
            box_archive(p, r, None);
            let body = Rect::from_center_size(pos2(r.right() - 7.0, r.bottom() - 7.5), vec2(9.0, 7.0));
            p.rect_filled(body, egui::CornerRadius::ZERO, Color32::from_rgb(0xE0, 0xB4, 0x2A));
            p.rect_stroke(body, egui::CornerRadius::ZERO, Stroke::new(1.0, Color32::from_rgb(0x5C, 0x45, 0x18)), StrokeKind::Inside);
            p.circle_stroke(pos2(body.center().x, body.top() - 1.6), 2.8, Stroke::new(1.4, Color32::from_rgb(0x6E, 0x6E, 0x6E)));
        }
        ToolIcon::Sfx => {
            box_archive(p, r, None);
            p.text(
                pos2(r.center().x - 1.0, r.center().y + 3.5),
                Align2::CENTER_CENTER,
                "EXE",
                FontId::proportional(7.0),
                Color32::from_rgb(0x2A, 0x1E, 0x04),
            );
        }
        ToolIcon::Up => {
            let c = r.center();
            arrow(p, pos2(c.x, c.y + 6.0), pos2(c.x, c.y - 6.0), ICON_BLUE, 1.8);
            p.line_segment([pos2(c.x - 7.0, c.y + 7.5), pos2(c.x + 7.0, c.y + 7.5)], Stroke::new(1.2, Color32::from_rgb(0x9A, 0x7A, 0x20)));
        }
        ToolIcon::Refresh => {
            let c = r.center();
            p.circle_stroke(c, 6.5, Stroke::new(1.6, Color32::from_rgb(0x1E, 0x7D, 0x2E)));
            arrow(p, pos2(c.x + 3.0, c.y - 6.0), pos2(c.x + 7.0, c.y - 3.0), Color32::from_rgb(0x1E, 0x7D, 0x2E), 1.6);
        }
        ToolIcon::Parent => {
            let c = r.center();
            arrow(p, pos2(c.x + 5.0, c.y), pos2(c.x - 5.0, c.y), ICON_BLUE, 1.6);
        }
    }
}

// ---------------------------------------------------------------------------
// 文件类型图标（16×16）
// ---------------------------------------------------------------------------

pub fn paint_file(p: &Painter, r: Rect, kind: FileIconKind) {
    // 以 16×16 为规范坐标系绘制，按目标矩形缩放（大图标视图用 32px）
    let sx = r.width() / 16.0;
    let sy = r.height() / 16.0;
    let q = |x: f32, y: f32| pos2(r.left() + x * sx, r.top() + y * sy);
    let d = |w: f32, h: f32| vec2(w * sx, h * sy);
    let rect_of = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(q(x, y), d(w, h));

    match kind {
        FileIconKind::Up => {
            let c = q(8.0, 8.0);
            arrow(p, c + d(0.0, 5.0), c - d(0.0, 5.0), ICON_BLUE, 1.4 * sx);
            p.rect_filled(rect_of(2.5, 12.0, 11.0, 1.6), egui::CornerRadius::ZERO, GOLD_DARK);
        }
        FileIconKind::Folder => {
            let tab = rect_of(1.0, 2.0, 6.0, 2.5);
            let body = rect_of(1.0, 4.0, 14.0, 11.0);
            p.rect_filled(tab, egui::CornerRadius::ZERO, Color32::from_rgb(0xE6, 0xC4, 0x5E));
            p.rect_filled(body, egui::CornerRadius::ZERO, Color32::from_rgb(0xF2, 0xD0, 0x6A));
            p.rect_filled(rect_of(1.0, 4.0, 14.0, 2.0), egui::CornerRadius::ZERO, Color32::from_rgb(0xF8, 0xE2, 0xA0));
            p.rect_stroke(
                body,
                egui::CornerRadius::ZERO,
                Stroke::new(sx.max(1.0), Color32::from_rgb(0x9A, 0x7A, 0x20)),
                StrokeKind::Inside,
            );
        }
        FileIconKind::Archive => {
            let body = rect_of(2.0, 3.0, 12.0, 12.0);
            p.rect_filled(body, egui::CornerRadius::ZERO, GOLD);
            p.rect_filled(rect_of(2.0, 3.0, 12.0, 1.5), egui::CornerRadius::ZERO, GOLD_LIGHT);
            p.rect_stroke(
                body,
                egui::CornerRadius::ZERO,
                Stroke::new(sx.max(1.0), Color32::from_rgb(0x5C, 0x45, 0x18)),
                StrokeKind::Inside,
            );
            p.line_segment([q(8.0, 4.0), q(8.0, 14.0)], Stroke::new(sx.max(1.0), GOLD_DARK));
        }
        FileIconKind::Image => {
            let body = page_scaled(p, r, Color32::WHITE);
            p.rect_filled(
                Rect::from_min_max(q(5.0, 6.0), q(11.0, 11.0)),
                egui::CornerRadius::ZERO,
                Color32::from_rgb(0xBF, 0xE0, 0xF5),
            );
            p.add(Shape::convex_polygon(
                vec![q(5.5, 10.5), q(8.0, 7.0), q(10.5, 10.5)],
                Color32::from_rgb(0x5A, 0x9A, 0x54),
                Stroke::NONE,
            ));
            let _ = body;
        }
        FileIconKind::Audio => {
            page_scaled(p, r, Color32::WHITE);
            p.text(
                q(8.0, 8.0),
                Align2::CENTER_CENTER,
                "♪",
                FontId::proportional(8.0 * sx),
                Color32::from_rgb(0x3A, 0x6E, 0xA5),
            );
        }
        FileIconKind::Video => {
            page_scaled(p, r, Color32::WHITE);
            p.add(Shape::convex_polygon(
                vec![q(6.0, 5.5), q(10.5, 8.0), q(6.0, 10.5)],
                Color32::from_rgb(0x3A, 0x6E, 0xA5),
                Stroke::NONE,
            ));
        }
        FileIconKind::Exe => {
            page_scaled(p, r, Color32::WHITE);
            p.rect_filled(rect_of(4.0, 9.0, 8.0, 3.0), egui::CornerRadius::ZERO, Color32::from_rgb(0x6E, 0x6E, 0x6E));
            p.circle_filled(q(8.0, 6.0), 2.0 * sx, Color32::from_rgb(0x9C, 0x9C, 0x9C));
        }
        FileIconKind::Text => {
            page_scaled(p, r, Color32::WHITE);
            for i in 0..4 {
                let y = 5.0 + i as f32 * 2.2;
                p.line_segment([q(4.0, y), q(12.0, y)], Stroke::new(sx.max(1.0), Color32::from_rgb(0x9A, 0x9A, 0x9A)));
            }
        }
        FileIconKind::Unknown => {
            page_scaled(p, r, Color32::WHITE);
        }
    }
}

/// 缩放版「纸张」底图（16 单位坐标系）
fn page_scaled(p: &Painter, r: Rect, fill: Color32) -> Rect {
    let sx = r.width() / 16.0;
    let q = |x: f32, y: f32| pos2(r.left() + x * sx, r.top() + y * (r.height() / 16.0));
    let body = Rect::from_min_max(q(3.0, 1.0), q(13.0, 15.0));
    p.rect_filled(body, egui::CornerRadius::ZERO, fill);
    p.rect_stroke(
        body,
        egui::CornerRadius::ZERO,
        Stroke::new(sx.max(1.0), Color32::from_rgb(0x8A, 0x8A, 0x8A)),
        StrokeKind::Inside,
    );
    // 折角
    p.add(Shape::convex_polygon(
        vec![q(9.0, 1.0), q(13.0, 5.0), q(9.0, 5.0)],
        Color32::from_rgb(0xD8, 0xD8, 0xD8),
        Stroke::NONE,
    ));
    body
}

/// 按扩展名挑文件图标。
pub fn kind_for_name(name: &str, is_dir: bool) -> FileIconKind {
    if is_dir {
        return FileIconKind::Folder;
    }
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    match ext.as_str() {
        "7z" | "zip" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz" | "xz" | "txz" | "zst" | "cab" | "iso" => FileIconKind::Archive,
        "txt" | "md" | "log" | "ini" | "conf" | "rs" | "c" | "h" | "cpp" | "py" | "js" | "json" | "toml" | "xml" | "html" | "css" | "sh" => FileIconKind::Text,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "ico" | "tif" | "tiff" => FileIconKind::Image,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => FileIconKind::Audio,
        "mp4" | "mkv" | "avi" | "mov" | "webm" | "flv" | "wmv" => FileIconKind::Video,
        "exe" | "dll" | "so" | "bin" | "o" | "a" | "deb" | "rpm" | "appimage" => FileIconKind::Exe,
        _ => FileIconKind::Unknown,
    }
}

/// 文件名是否像归档（决定打开行为：进入 vs 解压查看）。
pub fn looks_like_archive(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(
        ext.as_str(),
        "7z" | "zip" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "tbz" | "xz" | "txz" | "zst" | "cab" | "iso" | "lzh" | "arj" | "deb" | "rpm" | "cpio" | "wim" | "apk"
    )
}
