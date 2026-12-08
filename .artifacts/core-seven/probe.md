# core-seven 行为探针结论（7z 26.02 实测）

状态: candidate（证据：本机实测命令输出，见下）
产出者: lead（inline 探针，成本 <1 轮，未单列 worker）

## 探针列表

| # | 命令 | 结论 |
|---|---|---|
| P1 | `LC_ALL=C 7z l -slt t.7z` | 键名锁定英文；`Attributes = D drwxrwxr-x` 的 D 是目录位 |
| P2 | `7z l -slt -p"" enc.7z` | 空口令立刻失败并给出 `Cannot open encrypted archive. Wrong password?`（可识别） |
| P3 | `7z a -p enc …` | 空 `-p` 转交互式 → `Break signaled`，档案未生成（必须省略该开关） |
| P4 | `7z x -bsp1 -bso0 -bse1` | 进度在 stdout，分隔符 `\r`/`\n`/`\x08` 混用 |
| P5 | `7z x … -- a.7z -aoa` | `-aoa` 被当文件名，退出码 0 且零解压（静默失败） |
| P6 | `cd /tmp/<演示目录> && 7z a -r -- rar.7z /tmp/<演示目录>` | 源路径 == cwd 时 7z 递归整个上级目录 |
| P7 | `7z d -p -- a.7z x` | 同上，`d` 也禁止空 `-p` |
| P8 | `7z i` | 仅 `7zCon.sfx` 可用（控制台 SFX） |

## 已落地的规避

`crates/lnzip-core/src/seven.rs`:
- `pw_arg()` 仅用于 l/t/x；`add()`/`delete()` 有口令才拼 `-p<pass>`
- 所有命令统一 `开关… → -- → 档案 → 条目`
- `relativize()`：源 == 工作目录时给 `.`，且源路径一律相对化
- `log_argv()`：`LNZIP_DEBUG=1` 时打印每次 argv（动作审计）

## 待补

- `d` 在固实块上的耗时曲线（大档案）未测
- 分卷 `-v` + `-mhe=on` 组合未测
