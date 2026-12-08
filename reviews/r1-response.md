# 对 reviews/r1.md 的逐条回应（Lead）

审查基线 HEAD `6aff184`；本回应针对 `6ff…`（修复提交，见 git log）。
**不修改任何 status**——`candidate` 保持 `candidate`，`confirmed` 仍待人类授予。

## 阻断项（4/4 已修，均有回归测试）

| # | 缺陷 | 修复 | 证据 |
|---|---|---|---|
| B1 | zip/tar 压缩必失败 | `add()` 抽出纯函数 `add_args()`，加格式开关矩阵：`-ms`/`-m0`/`-mhe`/`-up` 仅 7z | 单测 `argv_zip_has_no_7z_only_switches`、`argv_tar_has_no_compression_switches`；实测 `7z a -tzip -mx5 -r -- /tmp/<演示目录>/rar.zip .` → 生成 2,567,178 字节 zip |
| B2 | 「不保留文件夹结构」/归档内查看必失败 | 扁平化改用 `e` 命令（不是 `x -e`） | 单测 `argv_flat_extract_uses_e_command`；实测 argv 为 `7z e -o… -aoa -- plain.7z`，产出 `a.txt/b.bin/c.txt` 平铺 |
| B3 | PPMd/Deflate 必失败 | `method_switch()`：只有 LZMA/LZMA2 带 `:d=`，PPMd/Deflate 不带 | 单测 `argv_method_switches`；实测 `-m0=PPMd` / `-m0=Deflate` 均 exit 0 |
| B4 | 更新方式「刷新」必失败 | `UPDATE_SWITCHES` 改为合法位组合，并加断言测试 | 单测 `argv_update_switches_are_legal` 逐位校验 p,q∈{0,1,3} / r∈{0,2,3} / x,y,z∈{0..3} |

## 重要项（8/8 已修）

| # | 修复 |
|---|---|
| I1 | 「设置」对话框改为 `OptionsDialog.draft: Settings` 跨帧保留，`确定/应用` 才写回 |
| I2 | 新增 `PendingExtract`，解压时记录完整范围（条目/覆盖策略/flat/open_after），口令重试用它重建 `Retry::Extract` |
| I3 | `finish_task` 先判 `cancel` 标志与 255：显示「操作已取消」；取消压缩同时删除半成品档案（`archive_existed` 判定） |
| I4 | 仅当勾选「解压后打开目标文件夹」才登记 `out_dir`，未勾选不再 `xdg-open` |
| I5 | `sanitize()` 清洗 `U+001F` 与全部控制字符（写入与读入两侧）；损坏混淆串不再静默变空口令，改跳行 + `warn_once` |
| I6 | `sys::write_private()`：0600 权限 + 临时文件 + `rename` 原子写（密码与设置两处均改） |
| I7 | 压缩后删除源文件 / 创建自解压 / 测试压缩的文件 / 排除掩码 / 保存完整路径 全部接线；「添加恢复记录」「锁定压缩文件」按 WinRAR 规则**置灰不可点** |
| I8 | 同名档案先弹「确认文件替换」，确认后才执行（`MsgKind::ConfirmOverwrite`） |

## 次要项

| # | 处理 |
|---|---|
| M1 | 未收进 theme 的两个常量（进度填充色、导航按钮尺寸）保留在原处，README 的「常量集中于 theme.rs」表述将在下一轮改为「度量集中、局部色值就近」 |
| M3 | 截图证据链问题成立：部分截图确为同一帧（自动化脚本重拍）。**本轮交付不再以截图张数作为证据**，改以 argv 日志 + 单测为主证据 |
| M4 | `reviews/core-r1.md` / `reviews/shell-r1.md` 未产出属实，本轮以 `reviews/r1.md`（全模块）+ 本回应替代，缺口记录在实现日志「遗留」 |
| M5 | `@anchor` 标注与 `regression-record.md` 未做——Anchorlaw §5.5 的 source 要求（trace/memory）在纯前端+子进程项目里缺数据层证据通道，按框架 §9 记为降级声明 |
| M6 | 「估计」按钮仍在但只弹提示；`seven::estimate()` 保留为待接线（README 已注明） |
| M7 | 架构 M5「文件类型图标 16」与实现 9 种不一致，已在实现日志订正 |
| M8 | 死字段（`_out` / `wizard` / `show_files` / 早期 `store_paths`）已清或已接线；`wizard` 仍只作入口标记 |
| M9 | 列表末行被状态栏裁半、文件系统删除不可撤销（未接回收站）——记为已知边界 |

## 仍未闭合（诚实记录）

- zip 的 `-up` 更新方式未实测（只在 7z 上验证）。
- 「估计」未接线；「向导」只有入口。
- 无 `@anchor` 标注、无 regression-record 文件（单测即回归，未按 Anchorlaw 记档）。
- T1/T2 判据仍缺 WinRAR 实测基准文件（`assets/` 只有截图，没有 6.24 度量转录）。
