# Lnzip

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.75%2B-orange.svg)](Cargo.toml)
[![Tests](https://img.shields.io/badge/tests-82%20passing-brightgreen.svg)](crates)

**WinRAR 界面 1:1 复刻的归档管理器**：Rust + 自绘 Win32 classic 控件，压缩内核完全委托系统 `7z`
（`/usr/bin/7z`）子进程**做压缩**；**解压走 7-Zip 官方 SDK**（随包分发 `lib7z.so`，
装到 `/usr/lib/lnzip/`），条目落盘路径由程序改写，因此"选中的目录作为解压根"
不需要任何暂存与搬移。支持的格式即 7-Zip 26.06 本身（60 种，含 RAR5 / 加密 7z / ZIP-AES）。

## ⚠ 安全公告（务必先读）

**v1.4.5 – v1.4.22 存在致命缺陷：普通解压会先递归删除你填写的解压目标目录，再往里解压。**
这会不可逆地清空目标目录里已有的文件（实测发生过一次 1.1 TB 数据的损失）。

* 这些版本**已全部从 Releases 下架**，请勿使用；Releases 里只保留安全版本（v1.5.0 起）；
* **v1.5.0 起产品不再包含任何删除能力**：没有删除按钮/菜单/快捷键，
  解压只写不删（冲突最多覆盖写入），并有静态闸门测试防止该能力回流；
* 如果你曾在 1.4.5 – 1.4.22 上解压过并把某个目录填成目标，**请先检查该目录内容**。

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
  lnzip-core/   7z 子进程封装：argv 组装 / -slt 解析 / 进度流解析 / 退出码映射（零依赖）
  lnzip-ui/     Win32 classic 主题 + 自绘控件 + 列表视图 + 矢量图标（egui 0.38）
  lnzip-app/    主程序：六横带主窗口、菜单、密码管理器、7 个对话框、动作层
```

## 安装

### deb 包（Deepin / Debian / Ubuntu 系）

从 [Releases](https://github.com/unknowbug/lnzip/releases/latest) 下载 `lnzip_1.0.1-1_amd64.deb`：

```bash
sudo dpkg -i lnzip_1.0.1-1_amd64.deb     # 缺依赖时：sudo apt -f install
```

也可本地打包：`bash scripts/build-deb.sh` → `dist/`。

包内容：`/usr/bin/lnzip`、两个 desktop 条目（主程序 + 文件管理器右键「Lnzip 解压」）、
hicolor 图标（16→256 + svg）、`man lnzip`、`/usr/share/doc/lnzip/`。

### 源码构建

```bash
cargo build --release          # 产物 target/release/lnzip
cargo test                     # 68 条单测
./target/release/lnzip [路径或档案]
bash scripts/build-deb.sh      # 打 deb → dist/
```

依赖：Rust ≥ 1.75、`7z`（p7zip 或 7-Zip ≥ 21）、X11/Wayland + OpenGL、fontconfig、可选 `zenity`（文件选择框）。

调试开关：
```bash
LNZIP_DEBUG=1 ./target/release/lnzip       # 打印每次 7z 调用的 argv 与工作目录（动作审计）
LNZIP_DEBUG_KEYS=1 ./target/release/lnzip  # 打印按键事件
```

配置文件：`~/.config/lnzip/lnzip.ini`（`[Settings]` 界面设置 + `[Passwords]` 密码管理器条目）。

## 界面 1:1 口径

「1:1」= **版面级等价**（结构 / 度量 / 文案三项判据），不做逐像素纹样复刻。

### T1 度量（px @96DPI）

| 元素 | 值 | 说明 |
|---|---|---|
| 标题栏 | 30 | 自绘（无系统装饰），右上按钮 46×30 |
| 菜单栏 | 21 | 项内边距 8px，字 12px |
| 工具栏 | 57 | 图标 24×24 + 文字在下，按钮高 50，按标签自适应宽度 |
| 导航栏 | 26 | 向上按钮 24×22 + 路径下拉框 20 |
| 列表表头 | 21 | 7 列，可拖拽调宽，排序箭头 ▲▼ |
| 列表行 | 17 | 图标 16×16，名称缩进 21 |
| 状态栏 | 22 | 三段：对象/字节 · 压缩率或可用空间 · 消息 |
| 对话框按钮 | 75×23 | 默认按钮加黑框 |
| 对话框标题条 | 26 | 模态框自行绘制 |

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
工具栏：添加 · 解压到 · 测试 · 查看 · 删除 · 查找 · 向导 · 信息 · 修复 · 估计 · 扫描病毒 · 注释 · 保护 · SFX
状态栏：`N 个对象, X 字节` / `已选 k / N 个对象, X 字节` / `压缩率 N%` / `可用 X` / `就绪`

## 功能矩阵

| 功能 | 实现 | 走哪个 7z 命令 |
|---|---|---|
| 打开 / 列举 | ✅ 支持多密码自动试用 | `7z l -slt -p... -- <档案>` |
| 归档内多层浏览 | ✅ 目录合成、面包屑路径 | — |
| 解压（全部 / 选中 / 去目录结构） | ✅ 去目录结构走 `e` 命令 | `7z x -o<目录> -y -aoa -- <档案> <条目...>` / `7z e ...` |
| 压缩（新建 / 追加 / 2 种更新方式） | ✅ 7z；zip/tar 支持基础压缩（7z 专有开关自动不施加） | `7z a -t7z -mx5 -ms=on ... -- <档案> <源...>` |
| 加密（口令 + `-mhe=on` 文件名加密） | ✅ | `-p<口令> -mhe=on` |
| 分卷 / SFX / 固实 / 字典大小 | ✅（固实与字典仅 7z） | `-v<size>` / `-sfx<7zCon.sfx>` / `-ms` / `-m0=LZMA2:d=` |
| 压缩后删除源文件 / 压缩后测试 / 排除掩码 / 保存完整路径 | ✅ | 后置动作 + `-x!<mask>` / `-spf` |
| 测试（工具栏/菜单/右键，选中的压缩文件也可直接测） | ✅ | `7z t -p -- <档案>` |
| 删除条目 | ✅ | `7z d [口令] -- <档案> <条目...>` |
| 密码管理器 | ✅ 描述 / 密码 / 用于；增删改、上下移、显示密码 | — |
| 右键菜单 | ✅ 解压到… / 解压到当前文件夹 / 测试 / 查看 / 添加到压缩 / 删除 / 复制路径 / 信息 / 打开所在文件夹 | — |
| 口令框下拉 | ✅ 下拉**只列口令本身**（默认掩码，勾「显示密码」即明文），选中即填入；「将密码保存到密码管理器」默认勾选，解锁成功自动记录 | — |
| 查找（过滤） | ✅ | — |
| **ZIP 拼接自动修复**（视频/图片里塞的 ZIP、ZIP 后接垃圾） | ✅ 自动识别 + 生成修复副本后继续 | 自解析 EOCD/中央目录，见 `knowledge/discovered/zip-splice.md` |
| **伪装包按内容识别**（.jpg/.png/.mp4 其实是 ZIP） | ✅ 双击/命令行都能直接打开 | `sys::is_archive_file()`：魔数 + `zipfix::analyze` |
| **不支持的压缩方法诊断与救援** | ✅ 报出条目与方法号；未知方法按载荷魔数猜 zstd/xz/bzip2/gzip 并用系统工具解出 | `lnzip-core::zipmethod` |
| **RAR 走 unrar** | ✅ 有 unrar 时 RAR 的列举/解压/测试全部交给它（7-Zip 不支持 RAR5 的 v6 方法） | `lnzip-core::rarfallback`；deb 中 unrar 为 Recommends |
| 估计（对选中项按 4 档压缩方式各压一次到临时文件，报大小/压缩率/用时） | ✅ | 内部循环 `7z a -mx{0,1,5,9}`，结果表 + 「压缩…」直达添加对话框 |
| 三种视图（详细信息 / 列表 / 大图标） | ✅ | — |
| 列排序 / 拖宽 / 多选 / 键盘导航 | ✅ | — |
| 修复 / 扫描病毒 / 保护 / 向导 / 生成报告 / 基准测试 | **已移除**（不显示；7z 或 Linux 无对应能力） | — |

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

把 ZIP 接在视频/图片后面是常见的分发手法，7z 会直接报 `Is not archive`。Lnzip 会自动识别：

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
**只弹一个 468×430 的小面板**（不拉起主界面）：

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
| Ctrl+A | 全选 | Alt+W | 向导 |
| Ctrl+S | 设置 | Alt+F | 查找 |
| Ctrl+2/3/4 | 详细信息 / 列表 / 大图标 | Delete | 删除 |
| F5 | 刷新 | Enter | 打开 |
| Backspace | 上一级 | Esc | 关闭菜单/弹出层 |

## 已知边界

- RAR 的**解压**依赖系统 `unrar`（7-Zip 26.02 解不了 RAR5 的 `v6` 方法）；没装时程序会提示 `sudo apt install unrar`。
- RAR 的**创建**不可用（Linux 无授权 RAR 编码器）；RAR 读取由 7z 解码，按 7z 支持度决定。
- 「修复」「注释」「扫描病毒」「保护」「基准测试」按 WinRAR 的置灰规则禁用。
- 压缩后的 RAR 特有功能（恢复记录、锁定）不在 7z 能力内，故置灰。
- 分卷大小列表使用 MB 档位而非 WinRAR 的 3.5" 软盘档位（7z `-v` 语义一致）。
- 「更新方式」只给两档（添加并替换 / 添加并更新）：WinRAR 的「刷新现有文件 / 同步档案内容」
  在 7z 上无法忠实实现（`-u…` 挡不住新增文件入档，见 `knowledge/discovered/7z-cli.md`），
  与其给出标签对、行为错的选项，不如只暴露真成立的两档。
- zip 的「更新方式」四档未做端到端验证（7z 上已验证）；`-m0` 方法选择只对 7z 生效。
- ZIP 修复需要一份等大副本（写到缓存目录），超大档案要留意磁盘空间；
  加密 ZIP 的拼接目前只修复结构，解密仍走常规口令流程。
- 文件系统删除不可撤销（未接回收站）；列表末行在极小窗口下会被状态栏裁切。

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

**1.4.0 起为受支持版本（当前 1.4.2）。** 更早的 Release（1.0.0–1.3.13）存在已知缺陷（解压漏文件、
伪装包打不开、进度框卡死、"无限重解"等），已从 Releases 页面撤下，仅供历史归档；
排障请以 1.4.0 为基准。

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

- 架构与判据：`.investigations/000-架构设计/架构设计.md`
- 7z 行为账本：`knowledge/discovered/7z-cli.md`
- 实现日志：`.investigations/100-实现记录/实现日志.md`
- 审查意见：`reviews/`（四轮独立审查，含 verdict 与逐条修复回应）
- 截图：`docs/screenshots/`
