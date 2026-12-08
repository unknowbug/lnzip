# 对 reviews/r3.md 的回应（Lead）

## B4（阻断，已修）

r3 结论成立且关键：`-up1q1r2x1y1z1` 的 `y1` = **保留档内旧条目**，文件内容不变。
已改 `-up1q1r2x1y**2**z1`，并补行为级回归（不只是开关合法）：

```
seven::tests::update_mode_really_updates
  建 want/a.txt=AAA → 压缩 → 改 BBB + 新增 c.txt → 以 update=1 再压 → 解出 want/a.txt
  断言：c.txt 入档；解出内容 == "BBB"
```
`cargo test -p lnzip-core` → 17 passed（含该用例）。

## 附带项（已修）

`UPDATE_SWITCHES` 缩到 len=2 后，`(opts.update as usize).min(3)` 在 `update=2/3` 时越界 panic。
已改 `.min(UPDATE_SWITCHES.len() - 1)`，并同步注释。

## N1 / I2

r3 已判定闭合，无改动。

## 仍未闭合（诚实记录，与 r2 一致）

zip 的 `-up` 未测；「估计」未接线；「向导」仅入口；无 `@anchor` / regression-record；
T1/T2 缺 WinRAR 6.24 实测基准转录。
