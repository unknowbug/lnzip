# 改动自检清单（CHANGE CHECKLIST）

这份清单解决一个具体问题：**同一语义散落在多个入口，改一处忘两处**。
做法不是"下次记得检查"，而是把每个语义都收成**唯一出处**，并用测试/编译器卡住。

提交前唯一动作：

```bash
bash scripts/audit.sh      # 测试 + clippy + 静态禁令，全绿才允许 commit
```

---

## 零、先读架构铁律

`docs/ARCHITECTURE-RULES.md`：**禁止拿文件系统当草稿纸**（不许搬移/复制/改名/临时目录
来变相实现功能），由 `tests/architecture.rs::no_filesystem_as_scratchpad` 强制。

## 一、每个语义的唯一出处

| 语义 | 唯一出处 | 谁在强制 | 新增入口时必须做什么 |
|---|---|---|---|
| 解压默认目标 | `crates/lnzip-app/src/policy.rs` → `default_extract_dest(EntryPoint, DestCtx)` | `tests/architecture.rs::extract_default_dest_has_a_single_source` + `every_extract_entry_goes_through_policy` | 给 `EntryPoint` 加变体 → `match` 编译不过 → 补规则 + 补测试 |
| 删除能力 | `crates/lnzip-core/src/safe_fs.rs`（只有 `remove_own_temp`，限 `$TMPDIR/lnzip-*` 普通文件） | `tests/safety.rs`（产品代码出现 `remove_*` 即失败）+ `architecture.rs::destructive_capability_lives_only_in_safe_fs` | 不允许新增；要删东西先改这份文档 |
| 下拉外观 | `crates/lnzip-ui/src/widgets.rs` → `popup_list()` | 由 `combo_box_at` / 地址栏 / 口令下拉共用 | 不许自绘列表，一律调它 |
| 对话框栈 | `crates/lnzip-app/src/shell.rs` → `draw_dialogs()` | `architecture.rs::dialogs_have_a_single_draw_path`（含空占位清理那段必须在） | 新对话框只实现 `Dialog` 分支，不自己 push/pop 绘制 |
| 解压参数（7z 命令行） | `crates/lnzip-core/src/seven.rs` → `extract_args()` / `add_args()` | `seven.rs` 单测（开关顺序、`--`、禁 `-r`） | 加开关必须同时补单测 |
| 冲突判定 | `crates/lnzip-core/src/collide.rs` | `collide.rs` 单测 | — |
| 拼接 ZIP 形态 | `crates/lnzip-core/src/zipfix.rs` → `analyze()` | `zipfix.rs` 单测（前置/尾随/夹中间/ZIP64） | 新形态要补 `ZipFix` 变体 + 修复分支 + 单测 |

---

## 二、写代码前必须先想清楚的三个问题

1. **这个值/行为有没有别的入口？** 把所有入口列成表（比如解压：主窗口内 / 右键 / 解压到当前文件夹 / 拖放），确认它们都走同一个函数。
2. **失败时会毁掉用户什么东西？** 凡是碰用户路径的写操作，先写"目标目录原有内容必须完好"的端到端用例，再写实现。
3. **这个能力真的需要存在吗？** 上一次的答案是"删除"不需要——压缩软件只写不删。

---

## 三、必须补端到端用例的四类改动

| 改动 | 用例要求 |
|---|---|
| 任何写盘（解压/压缩/改名/移动） | 目标目录预置 `KEEP.txt` + 子目录文件，操作后两者必须仍在 |
| 任何"清理/临时"逻辑 | 断言清理范围只包含自己建的路径（父目录 + 名字双重校验） |
| 任何默认值 | 表驱动：每个入口一组用例（`policy.rs` 已示范） |
| 任何 UI 交互 | 至少截图验证一次真实窗口（不要只看单测通过） |

---

## 三·五、已知边界

见 `docs/KNOWN-LIMITS.md`。新功能若碰到表里的条目，先实现，不要用文件操作绕。

## 四、发布纪律（血的教训）

1. **只有"会造成数据损失"的版本才下架**。1.4.5 – 1.4.22 因为会删目标目录，全部撤掉并对 tag 明确标注。
2. **安全版本不下架**。有新版本不等于旧版本危险——把安全的历史版本也删掉，只会让人没得选（v1.5.0 / v1.5.1 被误删过一次，已恢复）。
3. Release 说明必须写清"本版是否含删除类缺陷"，让人一眼判断能不能用。
4. `Latest` 指向最新安全版本；旧的安全版本保留 deb。
5. CI 只在手动 `workflow_dispatch` 填 tag 时构建并挂 deb，推 tag 不自动产出包（避免旧版本被重新上架）。
6. **改完只做「本机构建 + `sudo dpkg -i`」，等主人试用并说 OK 之后才允许推送**
   —— 已用 `.git/hooks/pre-push` 机器强制：没有 `LNZIP_RELEASE_OK=1` 的 push 一律拒绝；
   推送/发版只有一个入口：`LNZIP_RELEASE_OK=1 bash scripts/release.sh [tag]`。

## 五、事故账本（进了就不要忘）

| 版本 | 事故 | 现在被什么挡住 |
|---|---|---|
| 1.4.5 – 1.4.22 | 普通解压先 `rm -rf` 解压目标目录（1.1 TB 数据损失） | `safe_fs` 唯一出口 + `safety.rs` 静态禁令 + 端到端"原有内容必须完好" |
| 1.4.3 – 1.4.4 | 进度遮挡层盖住对话框 → 整界面点不动 | 进度先画、对话框后画（`draw_dialogs` 顺序） |
| 1.4.13 | 空对话框占位残留 → 输入整体失效 | `draw_dialogs` 每帧 `retain` 清理 + `architecture.rs` 锁定这段必须存在 |
| 1.5.0 | 右键解压默认路径跟着历史走（改一处忘两处） | `policy.rs` 唯一出处 + `architecture.rs` 三入口强制 |
| 1.4.13 | 粘贴失效（eframe 的 clipboard 特性被 `default-features=false` 关掉） | `docs/CHANGE-CHECKLIST.md` 记录；改 Cargo 特性需实测粘贴 |
