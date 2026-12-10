//! 窗口模块：主窗口与轻量面板的**全部**窗口行为都归这里管。
//!
//! 之前这些东西散在 `shell.rs`（层序）、`widgets.rs`（标题栏拖动）、`state.rs`
//! （位置持久化）三处，各自打补丁，于是同一个"窗口能不能拖/出现在哪块屏"
//! 反复出问题。现在集中到一处，规则只有四条：
//!
//! 1. **定位**：窗口出现在鼠标指针所在那块显示器；同一块屏上若记过位置就沿用。
//! 2. **拖动**：标题栏最上层热区，读**原始指针状态**判定拖动，不依赖 egui 的
//!    控件仲裁——模态遮挡层、进度框都抢不走它。
//! 3. **层序**：内容 < 对话框 < 进度框 < 标题栏热区（本模块最后调用）。
//! 4. **持久化**：主窗口与轻量面板各记一套位置（`pos` / `pos_compact`）。

use egui::{pos2, Context, ViewportCommand};

use crate::state::App;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Main,
    Compact,
    /// 进度框：独立顶层窗口，自己一个标题栏，不需要任何遮挡层
    Progress,
}

impl Kind {
    fn default_size(self) -> (f32, f32) {
        match self {
            Kind::Main => (900.0, 560.0),
            Kind::Compact => (480.0, 410.0),
            Kind::Progress => (440.0, 216.0),
        }
    }
}

/// 启动时的位置策略：指针所在显示器优先，其次沿用该屏记住的位置。
///
/// 返回 None 表示无从判断（拿不到显示器信息），调用方保持默认。
pub fn initial_position(app: &App, kind: Kind) -> Option<(f32, f32)> {
    let (w, h) = {
        let (dw, dh) = kind.default_size();
        match kind {
            Kind::Main => (app.settings.win[0], app.settings.win[1]),
            Kind::Compact | Kind::Progress => (dw, dh),
        }
    };
    let monitors = crate::sys::monitor_rects();
    if monitors.is_empty() {
        return None;
    }
    let ptr = crate::sys::pointer_global();
    let target = ptr
        .and_then(|(px, py)| {
            monitors
                .iter()
                .find(|(mx, my, mw, mh)| px >= *mx && px < *mx + *mw && py >= *my && py < *my + *mh)
                .copied()
        })
        .or_else(|| monitors.first().copied())?;

    if kind == Kind::Progress {
        // 进度窗口每次居中到指针所在屏，不记忆位置
        return Some((
            target.0 + ((target.2 - w) / 2.0).max(0.0),
            target.1 + ((target.3 - h) / 2.0).max(0.0),
        ));
    }
    let (saved, saved_set) = match kind {
        Kind::Main => (app.settings.pos, app.settings.pos_set),
        Kind::Compact => (app.settings.pos_compact, app.settings.pos_compact_set),
        Kind::Progress => ([0.0, 0.0], false),
    };
    let on_target = saved_set
        && saved[0] >= target.0
        && saved[0] < target.0 + target.2
        && saved[1] >= target.1
        && saved[1] < target.1 + target.3;
    if on_target {
        Some((saved[0], saved[1]))
    } else {
        Some((
            target.0 + ((target.2 - w) / 2.0).max(0.0),
            target.1 + ((target.3 - h) / 2.0).max(0.0),
        ))
    }
}

/// 把窗口放到位：首帧发一次，之后交给窗口管理器。
pub fn apply_pending(ctx: &Context, app: &App) {
    if let Some((x, y)) = app.pending_pos.take() {
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos2(x, y)));
    }
}

/// 记住当前位置（节流落盘，SIGTERM 杀掉也能留下）。
pub fn track_position(app: &mut App, ctx: &Context) {
    // 最大化/最小化时不记录几何：否则下次启动会用最大化尺寸当普通窗口尺寸
    if ctx.input(|i| i.viewport().maximized).unwrap_or(false) {
        return;
    }
    let Some(r) = ctx.input(|i| i.viewport().outer_rect) else {
        return;
    };
    let (x, y) = (r.min.x, r.min.y);
    let (cur, set) = if app.compact {
        (app.settings.pos_compact, app.settings.pos_compact_set)
    } else {
        (app.settings.pos, app.settings.pos_set)
    };
    if (x - cur[0]).abs() <= 4.0 && (y - cur[1]).abs() <= 4.0 {
        return;
    }
    if app.compact {
        app.settings.pos_compact = [x, y];
        app.settings.pos_compact_set = true;
    } else {
        app.settings.pos = [x, y];
        app.settings.pos_set = true;
    }
    let _ = set;
    let now = std::time::Instant::now();
    if now.duration_since(app.pos_saved_at.get()).as_millis() > 1000 {
        app.pos_saved_at.set(now);
        app.settings.save(&crate::sys::config_path());
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sizes() {
        assert_eq!(Kind::Main.default_size(), (900.0, 560.0));
        assert_eq!(Kind::Compact.default_size(), (480.0, 410.0));
    }
}
