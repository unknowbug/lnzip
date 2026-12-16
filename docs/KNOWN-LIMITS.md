# 已知边界（2.1.0）

解压后端换成 7-Zip 26.06 SDK 之后，格式覆盖与 7-Zip 本体一致（60 种 handler）。
以下是当前**明确未做**的部分，都是"没实现"，不是"用文件操作绕过去"：

| 项 | 现状 | 说明 |
|---|---|---|
| 符号链接条目 | tar 的 `S_IFLNK` 条目（链接目标即数据流）在 kOK 时建链接；建不出来退回普通文件 | 7z 需 `-snl` 才存链接；父目录会按需补建 |
| 硬链接条目 | 按普通文件解出（内容正确，只是不共享 inode） | `kpidHardLink` 未处理 |
| 多卷 `.001` | ✅ 可用（`seven_shim.cpp` 在打开阶段按 `.001/.002…` 顺序把各卷拼成连续 `IInStream`） | 适用于 7-Zip CLI `-v` 产生的字节分卷（如 `.7z.001`）；回归测试 `split_7z_volumes_open_and_extract` |
| 多卷 `.partN.rar` / 多卷 CAB 续卷 / 标准多盘 ZIP | 未实现 `IArchiveOpenVolumeCallback` | 需要把兄弟卷喂给 handler，属内存回调，不涉及文件操作。副作用：CVE-2026-125742 这类"续卷"漏洞在本项目不可达 |
| 档案内时间戳/权限 | ✅ 已实现，且是**解压对话框里的可选项「还原文件时间戳与权限」，默认勾选** | 来自 `kpidMTime` / `kpidPosixAttrib`；关掉则用当前时间与默认权限 |
| unrar 第二解码器 | 未接（当前 RAR 由 7-Zip 解码，含加密 RAR5） | 若日后需要，只用 `unrar p` 流式输出，禁止 `unrar x -o<dir>` |
| 取消解压 | 只在条目边界生效；已写的半成品文件保留 | 与"不删除"原则一致 |

## 口令：怎么判断"要不要密码"和"密码对不对"

| 场景 | 手段 | 成本 |
|---|---|---|
| 要不要口令 | `sdk::needs_password()` 读档案头的 `kpidEncrypted`（条目级 `Entry.encrypted` 一并拿到） | 只读头部，微秒级 |
| 头部加密（7z `-mhe` / RAR `-hp`） | 连 `open` 都失败 → 直接判定需要口令 | 打开即知 |
| 密码对不对 | 不预判：直接解压，`SetOperationResult` 报 `kWrongPassword`/数据错时再提示重输 | 零额外开销 |
| `sdk::verify_password()` | **可选**校验（`IArchive::Extract(testMode=1)` 挑**最小**非空条目解一遍判 CRC）。主流程不用它 | 会完整解一个条目 |

`verify_password` 的内存特征（仅在主动调用时才有）：

| 项 | 实际情况 |
|---|---|
| 数据落在哪 | `lib7z.so` 内部解码缓冲区（进程堆），`DiscardStream::Write` 只计数、立即返回，不落盘、不留副本 |
| 解码器字典 | 按档案自身设置分配（deflate 32KB；LZMA/7z 的 `-md` 可能几百 MB）——7-Zip 解码器固有开销 |

## 失败时不在目标盘留东西

* 目录条目、文件父目录都**延后**到"第一份数据写成功"才创建；整体成功后再补建空目录
* 口令错/中途失败 → 目标目录保持原样（有回归测试 `wrong_password_leaves_nothing_on_disk`）
* 已写了一半的文件会保留（与"不删除用户数据"一致），不会被清理

## 与事故相关的硬约束（不会回退）

- 解压路径上没有任何删除、搬移、暂存目录：`docs/ARCHITECTURE-RULES.md`
- 产品代码禁止出现 `fs::rename/copy/remove_*`、`env::temp_dir`：由
  `crates/lnzip-core/tests/architecture.rs::no_filesystem_as_scratchpad` 强制
