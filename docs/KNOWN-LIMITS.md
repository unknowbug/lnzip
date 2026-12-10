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

## 口令探测（verify_password）的内存与耗时

加密档案在落盘前会用 `IArchive::Extract(testMode=1)` 试解一个条目来确认口令。

| 项 | 实际情况 |
|---|---|
| 数据落在哪 | 在 **lib7z.so 内部的解码缓冲区**（进程堆），我们的 `DiscardStream::Write` 只计数、立即返回，不落盘、不留副本 |
| 为什么不能更省 | testMode 会解完该条目才能判 CRC；只能"挑最小的条目"把开销压到最低 |
| 解码器字典 | 按档案自身设置分配（deflate 32KB；LZMA/7z 的 `-md` 可能几百 MB；RAR5/zstd 同理）——这是 7-Zip 解码器的固有开销，正式解压时同样存在 |
| 我们挑哪个条目 | **最小的非空文件条目**（`min_by_key(size)`），不是第一个 |
| solid 档案 | 解小条目可能要连带解它前面的块，仍受块大小限制 |

## 与事故相关的硬约束（不会回退）

- 解压路径上没有任何删除、搬移、暂存目录：`docs/ARCHITECTURE-RULES.md`
- 产品代码禁止出现 `fs::rename/copy/remove_*`、`env::temp_dir`：由
  `crates/lnzip-core/tests/architecture.rs::no_filesystem_as_scratchpad` 强制
