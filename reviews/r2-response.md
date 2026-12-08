# 对 reviews/r2.md 的回应（Lead）

## N1（阻断，已修）

`add_args()` **不再发 `-r`**。实测依据（同 r2 结论）：

```
cd /tmp/<演示目录> && 7z a -y -r -- n1.7z want   → 额外收入 sub1/want/、sub2/deep/want/
cd /tmp/<演示目录> && 7z a -y -- n2.7z want      → 只有 want/
cd /tmp/<演示目录> && 7z a -y -r0 -- n3.7z want  → 只有 want/
```
所以「包含子文件夹」= 不加开关，「不含子文件夹」= `-r0`。回归测试 `argv_no_bare_r_switch`。
端到端（应用内选中 `want` 后压缩）argv：
`7z a -t7z -mx5 -y … -ms=on -m0=LZMA2:d=16m -- /tmp/<演示目录>/want.7z want`
归档内容仅 `want/ want/a.txt want/inner want/inner/i.txt` ✅

## B4（部分闭合 → 改口径）

「刷新现有文件 / 同步档案内容」在 7z 上**无法忠实实现**：受控实验（改 `a.txt` + 新增 `c.txt`，
逐个试 `-uq0` / `-uq0r2x1y1z0` / `-up1q0r2x1y1z0` / `-up0q0r2x2y2z2`）显示 `c.txt` 仍被加入档。

处理：下拉收敛为两档真成立的语义——
- 添加并替换文件 = 无开关
- 添加并更新文件 = `-up1q1r2x1y1z1`（实测能更新已改文件、也收新文件）

README 已写明这条边界，不再宣称四档。

## I2（部分闭合，已修）

`dialogs_password.rs` 的 `Retry::Extract` 分支改为读 `pending_extract.open_after`，
不再硬编码 `true`。

## 仍未闭合（诚实记录）

- zip 的 `-up` 未测（7z 上已验证两档）。
- 「估计」未接线；「向导」仅入口。
- 无 `@anchor` 标注 / regression-record（按框架 §9 记降级声明，单测即回归）。
- T1/T2 缺 WinRAR 6.24 实测基准转录文件。
