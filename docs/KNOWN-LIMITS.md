# 已知边界（2.1.0）

解压后端换成 7-Zip 26.06 SDK 之后，格式覆盖与 7-Zip 本体一致（60 种 handler）。
以下是当前**明确未做**的部分，都是"没实现"，不是"用文件操作绕过去"：

| 项 | 现状 | 说明 |
|---|---|---|
| 符号链接条目 | 能识别 `kpidSymLink`；能建就建链接，建不出来退回普通文件 | 7z 需 `-snl` 才存链接；tar 里的链接会尽量还原 |
| 硬链接条目 | 按普通文件解出（内容正确，只是不共享 inode） | `kpidHardLink` 未处理 |
| 多卷 `.001` | ✅ 可用（7-Zip 的 Split handler 自己读后续卷） | 实测 `split.zip.001` 可列出并解压 |
| 多卷 `.partN.rar` | 未实现 `IArchiveOpenVolumeCallback` | 需要把兄弟卷喂给 handler，属内存回调，不涉及文件操作 |
| 档案内时间戳/权限 | ✅ 已实现，且是**解压对话框里的可选项「还原文件时间戳与权限」，默认勾选** | 来自 `kpidMTime` / `kpidPosixAttrib`；关掉则用当前时间与默认权限 |
| unrar 第二解码器 | 未接（当前 RAR 由 7-Zip 解码，含加密 RAR5） | 若日后需要，只用 `unrar p` 流式输出，禁止 `unrar x -o<dir>` |
| 取消解压 | 只在条目边界生效；已写的半成品文件保留 | 与"不删除"原则一致 |

## 与事故相关的硬约束（不会回退）

- 解压路径上没有任何删除、搬移、暂存目录：`docs/ARCHITECTURE-RULES.md`
- 产品代码禁止出现 `fs::rename/copy/remove_*`、`env::temp_dir`：由
  `crates/lnzip-core/tests/architecture.rs::no_filesystem_as_scratchpad` 强制
