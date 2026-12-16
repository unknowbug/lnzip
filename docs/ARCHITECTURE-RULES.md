# 架构铁律

这些不是风格建议，是**事故换来的硬约束**，由 `crates/lnzip-core/tests/architecture.rs`
与 `tests/safety.rs` 静态检查，违反即测试失败。

## 查看缓存（双击档案内文件）

* 落点：`<系统临时目录>/lnzip-<条目CRC32>-<YYYYmmddHHMMSSmmm>/`，**不放** `~/.cache`（会随查看次数吃用户磁盘）
* 命名：CRC32 + 毫秒级时间戳。**每次查看都是新目录，绝不静默覆盖上一次的文件**（避免"默认覆盖"这种规则缺口）
* 回收：交给系统 tmp 清理机制；本程序只负责"自己能清的清"（`safe_fs::remove_own_temp` 限 `$TMPDIR/lnzip-*`）
* 唯一的 `env::temp_dir()` 调用点在 `safe_fs.rs`（架构闸门允许的唯一出口）

## 一、禁止拿文件系统当草稿纸

**软件功能必须在程序内部实现，不许通过"建临时目录 / 搬到别处 / 复制后改名 / 删掉原物"
来变相实现。**

| 禁止（产品代码） | 原因 |
|---|---|
| `fs::rename` / `fs::copy` / `hard_link` / `symlink` | 属于"搬移"，只在 `safe_fs` 里出现 |
| `remove_file` / `remove_dir` / `remove_dir_all` | 本产品不做删除（唯一例外见 `safe_fs::remove_own_temp`） |
| `env::temp_dir(` / `staging` / `stage-` | 不许用临时目录暂存用户数据 |

允许：`File::create`、`create_dir_all`、`write_all` —— 也就是"把要解的东西写到它该在的位置"。

**事故背景**：曾用"解到暂存目录再搬上去"实现「选中目录成为解压根」，清理逻辑里那行
`remove_dir_all(tool_dest)` 在未选中条目时正好等于用户目标目录，**删掉了 1.1 TB 数据**。

正确的解法：让解析器（7-Zip SDK）把每个条目的落盘路径交给我们决定，于是"提根"只是
字符串操作 —— 没有暂存、没有搬移、没有删除。

## 二、唯一的文件系统出口：`safe_fs`

所有"确实必须落地文件"的场景都收在这一个模块里，且都带护栏：

| 函数 | 用途 | 护栏 |
|---|---|---|
| `atomic_write_private` / `backup_own_config` | 写本程序自己的配置 | 只碰 `~/.config/lnzip/*` |
| `view_dir` | 「查看」功能要交给外部查看器的临时文件 | 固定在本程序命名空间 |
| `estimate_temp` | 「估算压缩」的中间档案 | 同上 |
| `remove_own_temp` | 清理上面那个中间档案 | 只删 `$TMPDIR/lnzip-*` 普通文件 |
| `create_symlink` | 还原档案里的 symlink 条目 | 目标不存在才建 |

## 三、行为决策只有一个出处

默认值/路径这类决策只允许在 `crates/lnzip-app/src/policy.rs` 里计算，
调用点传场景枚举（`EntryPoint`）。新增入口 → `match` 编译不过 → 必须显式决定行为。

## 四、解压只能有一种落盘方式

解析（谁读懂压缩格式）与落盘（往哪写）必须分离：

```
解析：vendor/7zip-build/lib7z.so（7-Zip 26.06 + csrc/seven_shim.cpp）
      → GetStream() 逐条目回调
落盘：lnzip_core::sdk → 按"提根后路径"打开目标文件写入
```

不允许出现"先解到 A 再搬到 B"的任何形态；不允许出现"7z/unrar 命令行兜底"来绕过这条
（兜底就等于回到搬移）。若某格式解析不了，就明确报错，而不是绕。

### 写穿防护（symlink）

* 落盘路径的**祖先目录**里出现符号链接（归档内建的，或目标里原有的）→ 跳过该条目；
* 目标本身已是符号链接（含悬空链接）→ 绝不创建/覆盖，直接跳过；
* 延迟创建的目录在真正 `create_dir_all` 前复查一次祖先链（防后出现的 symlink 占位）；
* `zipfix::repair_to` 拒绝输出路径是符号链接、或与源档案同一文件（含硬链接）。
* 回归用例：`crates/lnzip-core/tests/sdk_extract.rs` 的 `symlink_escape_*` /
  `existing_symlink_target_is_not_followed` / `deferred_dir_creation_*`。

## 五、提交前

```bash
bash scripts/audit.sh    # 测试 + clippy + 静态禁令，全绿才允许提交
```
