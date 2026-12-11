# Lnzip

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.75%2B-orange.svg)](Cargo.toml)
[![Tests](https://img.shields.io/badge/tests-96%20passing-brightgreen.svg)](crates)

**WinRAR 界面 1:1 复刻的归档管理器**：Rust + 自绘 Win32 classic 控件，压缩内核完全委托系统 `7z`
（`/usr/bin/7z`）子进程**做压缩**；**解压走 7-Zip 官方 SDK**（随包分发 `lib7z.so`，
装到 `/usr/lib/lnzip/`），条目落盘路径由程序改写，因此"选中的目录作为解压根"
不需要任何暂存与搬移。支持的格式即 7-Zip 26.06 本身（60 种，含 RAR5 / 加密 7z / ZIP-AES）。

## ⚠ 安全公告（务必先读）

**1.5.x 及更早版本的「文件操作逻辑」存在隐患。**
早期实现用"临时目录暂存 + 搬移"来达成"选中项提根"，该路径曾导致目标目录被误删
（v1.4.5–1.4.22 实测造成过一次 1.1 TB 数据损失）。

* **所有 2.1.0 之前的 Release 已全部下架**，源码与 tag 保留在仓库里仅供对照；
* **2.1.0 起，解压路径上不存在任何删除、搬移、暂存目录**：落盘路径由 7-Zip SDK 的
  `GetStream` 回调直接决定，唯一的文件系统出口集中在 `safe_fs`；
* 产品**不提供任何删除能力**（没有删除按钮/菜单/快捷键），由静态闸门
  `tests/{safety,architecture}.rs` 防回流；
* 如果你曾在 1.4.5 – 1.4.22 上把某个目录当作解压目标，**请先检查该目录内容**。

![主窗口](docs/screenshots/main.png)

| 右键菜单 | 口令框（历史下拉 + 管理） | 密码管理器 |
|---|---|---|
| ![](docs/screenshots/context-menu.png) | ![](docs/screenshots/password-prompt.png) | ![](docs/screenshots/password-manager.png) |

| 压缩对话框 | 解压对话框 | 估计压缩 |
|---|---|---|
| ![](docs/screenshots/add-dialog.png) | ![](docs/screenshots/extract-dialog.png) | ![](docs/screenshots/estimate.png) |

![关于](docs/screenshots/about.png)

```
crates/
  lnzip-core/   sdk.rs     解压后端：dlopen lib7z.so，IArchive + GetStream 逐条目落盘
                seven.rs   压缩后端：组装 7z 命令行（压缩仍用系统 7z）
                zipfix.rs  拼接/伪装 ZIP 识别与修复；selection/model/safe_fs 等零依赖工具
  lnzip-ui/     Win32 classic 主题 + 自绘控件 + 列表视图 + 矢量图标（egui 0.38）
  lnzip-app/    主程序：六横带主窗口、菜单、密码管理器、对话框（每个 = 一个独立窗口）、动作层
```

## 安装

### deb 包（Deepin / Debian / Ubuntu 系）

从 [Releases](https://github.com/unknowbug/lnzip/releases/latest) 下载 `lnzip_2.1.0-1_amd64.deb`：

```bash
sudo dpkg -i lnzip_2.1.0-1_amd64.deb     # 缺依赖时：sudo apt -f install
```

也可本地打包：`bash scripts/build-deb.sh` → `dist/`。

包内容：`/usr/bin/lnzip`、`/usr/lib/lnzip/lib7z.so`（解压后端）、两个 desktop 条目
（主程序 + 文件管理器右键「Lnzip 解压」）、hicolor 图标（16→256 + svg）、`man lnzip`、
`/usr/share/doc/lnzip/`。

### 源码构建

```bash
cargo build --release          # 产物 target/release/lnzip
cargo test                     # 96 条单测
./target/release/lnzip [路径或档案]
bash scripts/build-deb.sh      # 打 deb → dist/
```

依赖：Rust ≥ 1.75、X11/Wayland + OpenGL、fontconfig、可选 `zenity`（文件选择框）。
解压不需要系统 7z（后端是随包分发的 `lib7z.so`）；**压缩**仍调用系统 `7z`（p7zip 或 7-Zip ≥ 21）。

调试开关：
```bash
LNZIP_DEBUG=1 ./target/release/lnzip        # 打印 7z 调用 argv / SDK 打开细节 / 对话框拖动偏移
LNZIP_DEBUG_KEYS=1 ./target/release/lnzip   # 打印按键事件
LNZIP_CLICK_DEBUG=1 ./target/release/lnzip  # 打印点击命中的图层（排查"对话框点不动"）
```

配置文件：`~/.config/lnzip/lnzip.ini`（`[Settings]` 界面设置 + `[Passwords]` 密码管理器条目）。

## 界面 1:1 口径

「1:1」= **版面级等价**（结构 / 度量 / 文案三项判据），不做逐像素纹样复刻。

### T1 度量（px @96DPI）

| 元素 | 值 | 说明 |
|---|---|---|
| 标题栏 | — | **系统提供**（原生装饰，拖动/最大化交给窗口管理器） |
| 菜单栏 | 21 | 项内边距 8px，字 12px |
| 工具栏 | 57 | 图标 24×24 + 文字在下，按钮高 50，按标签自适应宽度 |
| 导航栏 | 26 | 向上按钮 24×22 + 路径下拉框 20 |
| 列表表头 | 21 | 7 列，可拖拽调宽，排序箭头 ▲▼ |
| 列表行 | 17 | 图标 16×16，名称缩进 21 |
| 状态栏 | 22 | 三段：对象/字节 · 压缩率或可用空间 · 消息 |
| 对话框按钮 | 75×23 | 默认按钮加黑框 |
| 对话框标题条 | — | **系统提供**；每个对话框本身是一个独立 OS 窗口 |

列默认宽度：名称 230 · 大小 78 · 压缩后 78 · 类型 92 · 修改时间 120 · CRC32 78 · 属性 62。

### T2 色板

| 名称 | 值 |
|---|---|
| 3D 面 / 对话框底 | `#F0F0F0` |
| 高光边（上/左） | `#FFFFFF` |
| 暗边（右/下） | `#A0A0A0` / 最深 `#696969` |
| 凹陷框 | `#808080` |
| 列表底 | `#FFFFFF` |
| 选中行 | `#0078D7` + 白字 |
| 菜单/按钮热区 | `#CCE8FF` |
| 进度条填充 | `#06B025` |
| 关闭按钮热区 | `#E81123` |

字体：`Noto Sans CJK SC`（度量最接近 Win10 zh-CN 的微软雅黑 9pt = 12px），由 fontconfig 运行时解析。

### T3 文案（节选）

菜单：文件(F) / 编辑(E) / 查看(V) / 工具(S) / 收藏夹(O) / 选项(N) / 帮助(H)
工具栏：添加 · 解压到 · 测试 · 查看 · 查找 · 信息 · 估计 · SFX
状态栏：`N 个对象, X 字节` / `已选 k / N 个对象, X 字节` / `压缩率 N%` / `可用 X` / `就绪`

## 功能矩阵

| 功能 | 实现 | 走哪条路径 |
|---|---|---|
| 打开 / 列举 | ✅ 支持多口令自动试用；头部加密档案打开即弹口令框 | `lnzip_core::sdk`（`IArchive`，进程内） |
| 归档内多层浏览 | ✅ 目录合成、面包屑路径、首行 `..` 返回上级 | — |
| 解压（全部 / 选中 / 去目录结构） | ✅ 选中项提根；路径由 `GetStream` 改写，无暂存无搬移 | `sdk::extract` |
| 加密档案 | ✅ 7z-AES / 头部加密（`-mhe`）/ ZIP-AES / ZipCrypto；口令按 **UTF-8** 解码（中文口令可用） | `sdk` + `kpidEncrypted` |
| 压缩（新建 / 追加 / 2 种更新方式） | ✅ 7z；zip/tar 支持基础压缩 | `7z a ...`（系统 7z） |
| 分卷 / SFX / 固实 / 字典大小 | ✅（固实与字典仅 7z） | `-v<size>` / `-sfx<7zCon.sfx>` / `-ms` / `-m0=LZMA2:d=` |
| 压缩后删除源文件 / 压缩后测试 / 排除掩码 / 保存完整路径 | ✅ | 后置动作 + `-x!<mask>` / `-spf` |
| 测试（工具栏/菜单/右键） | ✅ | `sdk`（无口令）/ unrar（RAR 专用） |
| 密码管理器 | ✅ 描述 / 密码 / 用于；增删改、上下移、显示密码 | — |
| 右键菜单 | ✅ 解压到… / 解压到当前文件夹 / 测试 / 查看 / 添加到压缩 / 复制路径 / 信息 / 打开所在文件夹 | — |
| 查看（双击档案内文件） | ✅ 解到 `<tmp>/lnzip-<CRC32>-<毫秒>/` 后用系统默认程序打开，由系统 tmp 清理 | `safe_fs::view_dir_for` |
| 估计 | ✅ 按 4 档压缩方式各压一次到临时文件，报大小/压缩率/用时 | `7z a -mx{0,1,5,9}` |
| **ZIP 拼接自动修复**（视频/图片里塞的 ZIP、ZIP 后接垃圾） | ✅ 自动识别 + 生成修复副本后继续（8.4 GB 视频内嵌 ZIP 实测可修） | `lnzip-core::zipfix` |
| **伪装包按内容识别**（.jpg/.png/.mp4 其实是 ZIP） | ✅ 双击/命令行都能直接打开 | `sys::is_archive_file()` + `zipfix::analyze` |
| **不支持的压缩方法诊断** | ✅ 报出条目与方法号 | `lnzip-core::zipmethod` |
| 三种视图（详细信息 / 列表 / 大图标） | ✅ | — |
| 列排序 / 拖宽（分隔线 ±3px）/ 双击自适列宽 / 多选 / 键盘导航 | ✅ | — |
| 删除条目 / 修复 / 扫描病毒 / 保护 / 向导 / 基准测试 | **已移除**（产品不含删除能力；其余 Linux 无对应能力） | — |

## 密码管理（WinRAR 对口实现）

| WinRAR 概念 | Lnzip 实现 |
|---|---|
| 设置密码（Ctrl+P，本次运行有效） | `pw.session`，状态栏显示「就绪（已设置密码）」 |
| 输入密码（打开 / 解压加密档案时弹出） | 显示密码 / 将密码保存到密码管理器 / 密码管理器… / 错误行「指定的密码不正确」/ **口令框右侧下拉：管理器条目 + 会话历史，末项「管理密码…」** |
| 密码管理器（描述 / 密码 / 用于） | `PasswordStore`，`~/.config/lnzip/lnzip.ini [Passwords]` |
| 按档案名自动匹配 | `用于` 支持 glob（`*`、`?`），含 `/` 时匹配全路径 |
| 自动试用顺序 | 无密码 → 会话密码 → 「用于」匹配条目 → 其余条目（可在设置中关闭） |
| 口令存储 | 轻量混淆（XOR + 十六进制，同一量级：防肩窥，不防取证）；`~/.config/lnzip/lnzip.ini` 以 **0600 + 原子写**落盘；控制字符会被清洗，损坏条目不静默变空口令 |

```
[Passwords]
0=<描述><US><用于><US><混淆口令>        # 描述 / 用于 / 混淆口令
```

## ZIP 拼接修复（伪装包）

把 ZIP 接在视频/图片后面是常见的分发手法。7-Zip 通常直接报 "Is not archive"，
Lnzip 会自己解析 EOCD/中央目录来识别并修复（SDK 打不开时自动进入修复流程）：

```
$ lnzip --zip-info 01.zip
形态: ZIP 在末尾（前面有附加数据）
附加数据: Matroska/WebM 视频
判定: ZIP 前面有 439 MB 的附加数据（共 440 个条目）

$ lnzip --zip-repair 01.zip            # 生成 01.fixed.zip
```
图形界面里打开这类文件时会自动修复并继续（副本放 `~/.cache/lnzip/fixed/`，可随时删）。

## 文件管理器右键「解压」

```bash
./scripts/install-desktop.sh      # 注册 lnzip --extract %f 到 ~/.local/share/applications
```
之后在文件管理器里对 `.7z/.zip/.rar/.tar.*` 选「打开方式 → Lnzip 解压」，
**只弹一个小面板**（不拉起主界面，尺寸随对话框自适应，带系统标题栏）：

```bash
lnzip --extract 档案.zip        # 小面板：解压路径和选项（加密则叠一个口令框）
lnzip --extract-here 档案.zip   # 连面板都不弹：直接解到档案所在目录，只剩进度条
```
完成后窗口自动关闭。

![小面板解压](docs/screenshots/compact-extract.png)

## 快捷键

| 键 | 动作 | 键 | 动作 |
|---|---|---|---|
| Ctrl+O | 打开档案 | Alt+A | 添加 |
| Ctrl+P | 设置密码 | Alt+X | 解压到 |
| Ctrl+I | 信息 | Alt+T | 测试 |
| Ctrl+F | 查找 | Alt+V | 查看 |
| Ctrl+A | 全选 | Alt+F | 查找 |
| Ctrl+S | 设置 | Delete | —（无删除能力） |
| Ctrl+2/3/4 | 详细信息 / 列表 / 大图标 | F2 | 重命名（列表内） |
| F5 | 刷新 | Enter | 打开 |
| Backspace | 上一级 | Esc | 关闭菜单/弹出层 |

## 已知边界

解压后端是 7-Zip 26.06 SDK，格式覆盖与 7-Zip 本体一致（60 种 handler）。
以下是**明确未做**的部分（详见 [docs/KNOWN-LIMITS.md](docs/KNOWN-LIMITS.md)）：

- **符号链接条目**：能识别 `kpidSymLink`，能建就建链接，建不出来退回普通文件（7z 需 `-snl` 才存链接）。
- **硬链接条目**：按普通文件解出（内容正确，但不共享 inode）。
- **多卷 `.partN.rar`**：未实现 `IArchiveOpenVolumeCallback`（`.zip.001` 这类 Split 分卷可用）。
- **unrar 第二解码器**：未接。RAR/RAR5（含加密）由 7-Zip 直接解码；只有 RAR 的「测试」仍优先用 unrar。
- **取消解压**：只在条目边界生效，已写的半成品文件保留（与"不删除用户数据"一致）。
- **RAR 创建**：Linux 无授权编码器，不可用。
- **ZIP + 中文口令**：用 `7z` 命令行创建的加密 ZIP，其口令按字节存储（CLI 把 argv 当 Latin-1），
  与 GUI 工具的 UTF-8 语义不一致；本程序按 UTF-8 解释（覆盖绝大多数档案）。
- **ZIP 拼接修复需要等大副本**（写到 `~/.cache/lnzip/fixed/`），超大档案要留意磁盘空间；
  `bash scripts/clean.sh` 会清掉这份缓存。
- 文件系统删除不可撤销（产品不含删除能力）；列表末行在极小窗口下会被状态栏裁切。

## 许可证

MIT，见 [LICENSE](LICENSE)。本项目不含 WinRAR 的图标/字体等任何闭源资源，
界面图标为矢量自绘复刻。

## 镜像同步到 GitCode

仓库同时镜像在 GitCode：<https://gitcode.com/xiao19881026/lnzip>。

```bash
scripts/sync-gitcode.sh --dry-run     # 先看会推哪些 refs
scripts/sync-gitcode.sh               # 镜像推送（branches + tags，与本地完全一致）
```

**自动镜像**：`.github/workflows/mirror-gitcode.yml` 在每次 push（main / tag）后把仓库镜像到 GitCode。
只需在 GitHub 仓库设置里加两项：

```bash
gh secret   set GITCODE_TOKEN --repo unknowbug/lnzip   # 粘贴 GitCode 访问令牌（仓库读写）
gh variable set GITCODE_USER  --repo unknowbug/lnzip --body xiao19881026   # 可选
```

没配令牌时该 workflow 会跳过并打一条 notice，不会让 CI 变红。

**手动同步**：认证二选一（脚本自动探测）：

| 方式 | 配置 |
|---|---|
| SSH（推荐） | `~/.ssh/id_ed25519.pub` 贴到 GitCode → 设置 → SSH 公钥；密钥文件名非默认时需在 `~/.ssh/config` 里 `IdentityFile` 指路 |
| 令牌 | `export GITCODE_USER=<用户名> GITCODE_TOKEN=<访问令牌>` |

脚本用 `git push --mirror`，远程多出来的分支/tag 会被删除（镜像语义）；
令牌只出现在当次 push 的命令行，不写入 `.git/config`。

## 发布状态

**当前受支持版本：2.1.0。**

2.1.0 起解压后端换成 7-Zip 官方 SDK（进程内 `lib7z.so`），界面改为系统原生窗口，
解压路径上没有删除/搬移/暂存。

更早的 Release（v1.5.x 及以前）因**文件操作逻辑存在隐患**（早期"暂存 + 搬移"实现曾导致
目标目录被误删）已全部下架，源码与 tag 保留在仓库中仅供对照。

## 开发：改动自检

提交前必须跑：

```bash
bash scripts/audit.sh     # 单测 + clippy + 静态禁令（删除调用、默认值集中）
```

架构铁律（详见 [docs/ARCHITECTURE-RULES.md](docs/ARCHITECTURE-RULES.md)）：
**软件功能必须在程序内部实现，禁止用"临时目录 / 搬移 / 复制 / 改名 / 删除"来变相实现**
——这条由 `tests/architecture.rs::no_filesystem_as_scratchpad` 静态强制。

结构约束（由 `crates/lnzip-core/tests/{safety,architecture}.rs` 强制）：

* 删除能力只允许存在于 `safe_fs.rs`；产品代码里出现 `remove_*` 直接测试失败；
* 解压默认目标只能由 `policy.rs::default_extract_dest` 计算，三个入口（主窗口 / 右键 / 解压到当前文件夹）共用一份规则；
* 下拉列表只有 `popup_list` 一份实现；对话框栈只有 `draw_dialogs` 一条绘制路径；
* 解压后端只有一条路：`lnzip_core::sdk`（7-Zip SDK）——不允许出现"先解到 A 再搬到 B"
  或"7z/unrar 命令行兜底"，见 [docs/ARCHITECTURE-RULES.md](docs/ARCHITECTURE-RULES.md)。

细节见 [docs/CHANGE-CHECKLIST.md](docs/CHANGE-CHECKLIST.md)（含每个语义的唯一出处表与事故账本）。

## 版本号规则

`X.Y.Z` 三段，含义固定：

| 段 | 什么时候进 | 例子 |
|---|---|---|
| **X**（主版本） | 重大改变：架构/后端重做、界面大改、不再兼容旧配置 | 假设 7z 换成内置实现 |
| **Y**（功能版本） | 功能性调整：新增能力、交互变化、格式支持 | 1.3.0 伪装包按内容识别 + 不支持方法救援 |
| **Z**（修复版本） | 只修 bug、补构建/文档，不改变用法 | 1.3.10 拖动与误报修复 |

发版流程里版本号只在 `Cargo.toml`、`packaging/lnzip.1`、`packaging/debian/changelog`
三处改；`scripts/build-deb.sh` 从 `Cargo.toml` 读取。

## 文档索引

- 架构铁律（禁止拿文件系统当草稿纸）：[docs/ARCHITECTURE-RULES.md](docs/ARCHITECTURE-RULES.md)
- 改动自检清单（每个语义的唯一出处表、必须补的端到端用例）：[docs/CHANGE-CHECKLIST.md](docs/CHANGE-CHECKLIST.md)
- 已知边界与未实现项：[docs/KNOWN-LIMITS.md](docs/KNOWN-LIMITS.md)
- 第三方组件与许可：[docs/THIRD-PARTY.md](docs/THIRD-PARTY.md)
- 截图：[docs/screenshots/](docs/screenshots/)

开发过程中的审查记录与调研日志属内部过程文件，不随仓库分发。
