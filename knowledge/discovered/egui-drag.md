# 无边框窗口拖动（egui / winit / Deepin）—— 两次踩坑记录

目标：自绘标题栏的窗口要能像普通窗口一样拖动。

## 坑 1：`ViewportCommand::StartDrag` 在 Deepin 上几乎无效

`StartDrag` 走窗口管理器协议 `_NET_WM_MOVERESIZE`。实测 Deepin 25 下
只有极窄区域（左上角）能拖动，大部分标题栏拖动无响应。
用户反馈："只有最左上角一小个区域能拖动"。

## 坑 2：用「窗口内坐标 - 起点」算位移 → 乱闪 + 距离对不上

egui 的指针坐标是**窗口内**坐标。窗口一移动，同一屏幕点对应的窗口内坐标就反向变化。
若每帧都用 `outer_now + (local_now - local_start)` 平移窗口，会把「窗口已经移动的那部分」
再算一遍，结果是每帧都额外外推 → 窗口乱闪、位移是鼠标的几十倍。

实测：鼠标拖 100px，窗口跑了 3830px。

## 正解：只在指针真的动了的那帧，用本帧位移平移

```rust
if d.dragged() {
    let dlt = ui.input(|i| i.pointer.delta());      // 本帧指针位移（窗口内）
    if dlt.x.abs() >= 0.5 || dlt.y.abs() >= 0.5 {   // 没动就别发
        if let Some(outer) = ui.input(|i| i.viewport().outer_rect.map(|r| r.min)) {
            ui.ctx().send_viewport_cmd(ViewportCommand::OuterPosition(outer + dlt));
        }
    }
}
```

为什么对：`pointer.delta()` 只在有移动事件时非零，而此时窗口上一次的移动量已经从该
位移里抵掉（事件坐标是相对当前窗口原点算的），因此不会重复累加。

## 坑 3：每帧回读 `viewport.outer_rect` 当基准 → 越拖越偏

窗口管理器应用 `OuterPosition` 有延迟：这一帧读到的是上一帧（甚至更早）的位置。
拿它当基准累加，误差会一直累积，表现为"鼠标走了 100px，窗口只走了 80px"，而且飘。

正解：拖动开始时记一个**自己的虚拟窗口位置**，之后只做 `vpos += pointer.delta()`，
不再回读 `outer_rect`。WM 慢一拍也不会污染计算，落后时下一帧自然补上。

```rust
if d.drag_started() { store(viewport.outer_rect.min) }        // 只这一次读
if d.dragged() && pointer.delta() != 0 {
    vpos += pointer.delta();
    send_viewport_cmd(OuterPosition(vpos));
}
if d.drag_stopped() { drop(vpos) }
```

## 实测（xdotool 合成拖动，10 步 × 10px）

| 操作 | 期望 | 实测 |
|---|---|---|
| 主窗口右移 100 | +100 | +100 ✅ |
| 主窗口左移 80 | -80 | -80 ✅ |
| 主窗口下移 40 | +40 | +35（个别事件被合并，可接受） |
| 轻量面板右移 60 | +60 | +60 ✅ |
| 一步甩 200（大跨步） | +200 | +200 ✅ |
| 左拖 120 后右拖 120（往返） | 回到原位 | 回到原位 ✅ |
