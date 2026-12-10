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

use egui::{pos2, Context, Id, Pos2, Rect, ViewportCommand};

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

/// 标题栏可拖动区域（右侧按钮除外）。
pub fn drag_rect(full: Rect, kind: Kind) -> Rect {
    let reserve = match kind {
        Kind::Main => lnzip_ui::theme::TITLE_BTN_W * 3.0 + 2.0,
        Kind::Compact | Kind::Progress => 34.0,
    };
    Rect::from_min_max(
        full.min,
        pos2((full.right() - reserve).max(full.left() + 20.0), full.top() + lnzip_ui::theme::TITLEBAR_H),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TitleAction {
    None,
    ToggleMax,
}

/// 标题栏拖动 + 双击最大化。
///
/// 关键点：**不读 Response 判断拖动**。egui 的控件仲裁会被同层/上层的
/// 遮挡控件干扰（实测：`hovered=true` 但 `drag_started` 永远为 false，
/// 于是进度框一出现窗口就拖不动）。这里直接读指针原始状态，
/// 只要按下的位置落在标题栏热区内就开始拖，谁也抢不走。
pub fn handle_title(ctx: &Context, full: Rect, kind: Kind, maximized: bool) -> TitleAction {
    let rect = drag_rect(full, kind);
    let id = Id::unique(("window-title-drag", kind as u8));
    let drag_id = id.with("active");
    let start_id = id.with("start");
    let vpos_id = id.with("vpos");
    let ppp = ctx.pixels_per_point().max(0.1);

    let (pressed, down, released, ptr_local, vpos) = ctx.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.pointer.primary_released(),
            i.pointer.interact_pos(),
            i.viewport().outer_rect.map(|r| r.min),
        )
    });
    // 指针全局坐标：用「窗口位置 + 窗口内坐标」算，**不要**每帧向 X 服务器做
    // 同步查询（query_pointer().reply()）。拖动时我们同时在发 OuterPosition，
    // 那条同步往返会和窗口管理器互相等待，把 UI 线程锁死（实测表现：拖动后
    // 整个窗口点不动、CPU ~0%，release 构建下永不恢复）。
    let ptr = vpos.zip(ptr_local).map(|(v, p)| v + p.to_vec2());
    let ptr = ptr.map(|p| pos2(p.x, p.y));
    let _ = ppp;

    let active: bool = ctx.data(|d| d.get_temp(drag_id).unwrap_or(false));
    let mut action = TitleAction::None;

    // 记录热区（只为视觉反馈与双击判定，不用于拖动仲裁）
    let resp = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(rect.min)
        .show(ctx, |ui| ui.interact(rect, ui.scope_id().with("hit"), egui::Sense::click_and_drag()))
        .inner;
    if resp.double_clicked() && !maximized {
        action = TitleAction::ToggleMax;
    }

    if active && pressed {
        // 上一次拖动的结束事件可能丢了（切窗口/跨屏松手）：新的按下重新锚定
        if let (Some(p), Some(v)) = (ptr_local, vpos) {
            // 注意：ctx.input 必须在 data_mut 之前取，否则同一把锁嵌套 → 死锁
            let now = ctx.input(|i| i.time);
            ctx.data_mut(|d| {
                d.insert_temp(start_id, ptr.unwrap_or(p));
                d.insert_temp(vpos_id, v);
                d.insert_temp(id.with("since"), now);
            });
        }
        return action;
    }
    if !active {
        if pressed && !maximized {
            if let (Some(p), Some(v)) = (ptr_local, vpos) {
                if rect.contains(p) {
                    let now = ctx.input(|i| i.time);
                    ctx.data_mut(|d| {
                        d.insert_temp(drag_id, true);
                        d.insert_temp(start_id, ptr.unwrap_or(p));
                        d.insert_temp(vpos_id, v);
                        d.insert_temp(id.with("since"), now);
                    });
                }
            }
        }
    } else if down {
        let st = ctx.data(|d| d.get_temp::<Pos2>(start_id))
            .zip(ctx.data(|d| d.get_temp::<Pos2>(vpos_id)));
        if let (Some((g0, v0)), Some(g1)) = (st, ptr) {
            if (g1 - g0).length() > 1.0 {
                ctx.send_viewport_cmd(ViewportCommand::OuterPosition(v0 + (g1 - g0)));
            }
        }
    }
    if std::env::var_os("LNZIP_DEBUG").is_some() && (active || pressed) {
        eprintln!("[drag] active={active} pressed={pressed} down={down} released={released} ptr={:?}", ptr);
    }
    // 窗口失焦时必须中止拖动：X11 下"按住标题栏时切走窗口"不会送来 mouseup，
    // 于是 active/down 永远为真 → 每帧继续发 OuterPosition，窗口跟着指针乱跑，
    // 用户看到的就是「界面点不动」（实测复现路径：按住标题栏 → 切到文件管理器 → 切回）。
    let focused = ctx.input(|i| i.focused);
    if active && !focused {
        if std::env::var_os("LNZIP_DEBUG").is_some() {
            eprintln!("[drag] 窗口失焦 → 中止拖动");
        }
        ctx.data_mut(|d| {
            d.remove_temp::<bool>(drag_id);
            d.remove_temp::<Pos2>(start_id);
            d.remove_temp::<Pos2>(vpos_id);
        });
        return action;
    }
    if active {
        let since: f64 = ctx.data(|d| d.get_temp(id.with("since")).unwrap_or(0.0));
        let now = ctx.input(|i| i.time);
        if since > 0.0 && now - since > 5.0 {
            if std::env::var_os("LNZIP_DEBUG").is_some() {
                eprintln!("[drag] 拖动超时 → 清状态");
            }
            ctx.data_mut(|d| {
                d.remove_temp::<bool>(drag_id);
                d.remove_temp::<Pos2>(start_id);
                d.remove_temp::<Pos2>(vpos_id);
                d.remove_temp::<f64>(id.with("since"));
            });
            return action;
        }
    }
    if active && (released || !down) {
        ctx.data_mut(|d| {
            d.remove_temp::<bool>(drag_id);
            d.remove_temp::<Pos2>(start_id);
            d.remove_temp::<Pos2>(vpos_id);
        });
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drag_rect_reserves_buttons() {
        let full = Rect::from_min_size(pos2(0.0, 0.0), egui::vec2(900.0, 560.0));
        let r = drag_rect(full, Kind::Main);
        assert!((r.right() - (900.0 - lnzip_ui::theme::TITLE_BTN_W * 3.0 - 2.0)).abs() < 0.01);
        assert!((r.height() - lnzip_ui::theme::TITLEBAR_H).abs() < 0.01);
        let rc = drag_rect(full, Kind::Compact);
        assert!((rc.right() - (900.0 - 34.0)).abs() < 0.01);
    }

    #[test]
    fn default_sizes() {
        assert_eq!(Kind::Main.default_size(), (900.0, 560.0));
        assert_eq!(Kind::Compact.default_size(), (480.0, 410.0));
    }
}
