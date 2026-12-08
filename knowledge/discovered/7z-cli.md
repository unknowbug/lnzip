# 7z 26.02 命令行行为账本（实测）

环境：Deepin 25 / `7-Zip 26.02 (x64) 2026-06-25` / `/usr/bin/7z`，`LC_ALL=C`。
所有条目均为本机实测，含失败案例。**这些坑都已在 `lnzip-core` 里写死规避逻辑。**

## 1. 必须锁 locale

```
LC_ALL=C 7z l -slt ...
```
`zh_CN.UTF-8` 下 `-slt` 的键名会本地化，解析器必挂（`Path =` → `路径 =`）。

## 2. `-slt` 输出结构

```
Listing archive: t.7z
<空行>
--
Path = t.7z            ← 档案级块（Type/Physical Size/Headers Size/Method/Solid/Blocks）
<空行>
----------
Path = src             ← 条目块，块间以空行分隔，首键恒为 Path
Size = 0
Packed Size = 0
Modified = 2026-12-08 15:42:54.9795778   ← 7 位小数，截前 16 字符即 WinRAR 的分钟精度
Attributes = D drwxrwxr-x                ← 首字符 D = 目录；第二段是 Unix 权限
CRC =
Encrypted = -
Method =
Block =
```
实测坑：目录条目可能**两种形态**并存（`src` 与 `src/`），也常只有文件路径（`src/a.txt`）而无目录条目。
所以「当前层目录」必须由路径前缀**合成并去重**，不能直接映射条目。

## 3. 进度流：`\b` 分隔，不是 `\r\n`

```
LC_ALL=C 7z x -oOUT -bsp1 -bso0 -bse1 -y t.7z
stdout: "  0M Scan\b\b\b\b...  \b\b\b  47%\b\b\b\b    \b\b\b\b- src/a.txt"
```
- `-bsp1` 的进度写 **stdout**（`-bsp0` 关、`-bse1` 错误走 stderr）。
- 分隔符混用 `\r` / `\n` / `\x08`，必须按这三种字符切 token，再从中解析 `< 3位数字>%`。
- `-bb1` 时文件名行形如 `- src/a.txt`（解压）/ `+ src/a.txt`（压缩）。
- 进度 token 里可能夹带文本（`0% Scan`），百分比只能取 `%` 之前的部分。

## 4. `-p` 的三种语义（最坑的一条）

| 场景 | 传入 | 行为 |
|---|---|---|
| `l` / `t` / `x`，空口令 | `-p`（空值） | 立即失败：`Cannot open encrypted archive. Wrong password?` ✅ 可识别 |
| `a` / `d`，空口令 | `-p`（空值） | **转为交互式口令输入**，stdin 为 null 时直接 `Break signaled`，操作静默失败 ❌ |
| 任意命令 | `-p<非空>` | 正常使用该口令 |

结论：
- `l`/`t`/`x` 可以传空 `-p`（用来「不提示地试一下」）；
- `a`/`d` **绝不能**传空 `-p`，没有口令时该开关要整个省略。

## 5. `--` 之后只能是文件实参

```
7z x -o/tmp/out -y -p -bsp1 -aoa -- big.7z      ✅
7z x -o/tmp/out -y -p -bsp1 -- big.7z -aoa      ❌  -aoa 被当成文件名
```
失败形态极隐蔽：退出码仍为 0，stderr 无错误，只是**一个文件都没解出来**。
同理 `a` 的 `-ms` / `-m0=` / `-v` / `-sfx` / `-r` 也必须在 `--` 之前。
注意 `--` 并不阻止 `/` 开头的路径被当开关解析的问题（本机 26.02 实测 `/abs/path` 正常，
但 p7zip 历史版本有把 `/x` 当开关的兼容逻辑）——因此源码里源路径一律相对化。

## 6. 源路径不能等于工作目录

```
cd /tmp/<演示目录> && 7z a -r -- rar.7z /tmp/<演示目录>
```
7z 会把 `/tmp/<演示目录>` 当成扫描根，实际递归整个 `/tmp`（含无权限的 systemd-private 目录），
产生大量 `WARNING: errno=2/13`。正确写法：`7z a -- rar.7z .`（cwd 即目标目录，用 `.`）。

## 6.5 开关-格式矩阵（r1 审查后用测试锁定，`seven.rs` 有单测）

| 开关 | 7z | zip | tar | 备注 |
|---|---|---|---|---|
| `-ms=on/off`（固实） | ✅ | ❌ `E_INVALIDARG` | ❌ | 仅 7z |
| `-m0=LZMA2:d=16m` | ✅ | ❌ | ❌ | zip 只认 `-m0=Deflate`；**与 `-mx0` 同时给出时显式方法会覆盖「仅储存」，档案照样被压缩** |
| `-m0=LZMA:d=16m` | ✅ | ❌ | ❌ | |
| `-m0=PPMd`（不带 `:d=`） | ✅ | ❌ | ❌ | 带 `:d=` → `E_INVALIDARG` |
| `-m0=Deflate`（不带 `:d=`） | ✅ | ✅ | ❌ | 带 `:d=` → `E_INVALIDARG` |
| `-mhe=on`（加密文件名） | ✅ | ❌ | ❌ | |
| `-p<pass>` | ✅ | ✅ | ✅ | |
| `-v<size>` | ✅ | ✅ | ✅ | `-v`+`-mhe` 组合已实测通过 |
| `-spf`（存绝对路径） | ✅ | ✅ | ✅ | 归档内层为完整路径 |
| `-x!<mask>`（排除） | ✅ | ✅ | ✅ | 掩码前不能有空格 |
| `-up…`（更新方式） | ✅ | 未测 | 未测 | 见下 |

**`-r` 与裸名（r2 审查发现，代价最大的一个坑）**：

```
cd /tmp/<演示目录> && 7z a -- out.7z want      → want/ want/a.txt want/inner/...   ✅
cd /tmp/<演示目录> && 7z a -r -- out.7z want   → 额外收入 sub1/want/、sub2/deep/want/  ❌
```
原因：`-r` 把裸名当**递归通配**，凡同级及更深处同名目录一并匹配。
默认（不加 `-r`）本来就会进入被点名目录并递归，所以「包含子文件夹」= 不加开关，
「不含子文件夹」= `-r0`。整个程序里**禁用 `-r`**。

**「刷新现有文件 / 同步档案内容」在 7z 上不可忠实实现**：受控实验（改 a.txt + 新增 c.txt，
试 `-uq0`、`-uq0r2x1y1z0`、`-up1q0r2x1y1z0`、`-up0q0r2x2y2z2` 等）结论是——当实参是目录时，
`-u…` 的状态位挡不住新增文件入档（c.txt 总会进去）。只保留语义可验证的两档：
「添加并替换文件」= 无开关；「添加并更新文件」= `-up1q1r2x**1y2**z1`——注意 `y1` 会**保留档内旧条目**（文件内容不变），
只有 `y2` 才真正更新已改文件；w1/v1 位置同理，别凭字母猜。

**更新开关合法位（逐个探测）**：字母 `p,q,r,x,y,z`，状态位 `p,q ∈ {0,1,3}`、`r ∈ {0,2,3}`、`x,y,z ∈ {0..3}`。
违反则 exit 7 `incorrect update switch command`（例：`-up2q2r2x2y2z2` 因 `p2`/`q2` 非法）。
本程序最终只用两档：空（添加并替换）/ `-up1q1r2x1y2z1`（添加并更新）。
历史试过的 `-up0q3r2x1y2z1`、`-up3q3r2x1y1z1`、`-up0q0r2x2y2z2` 语法合法但语义不符（见下条）。

**「不保留文件夹结构」不是开关而是命令**：`x -e` → exit 7 `Unknown switch: -e`；
正确写法是 `7z e`（`e` 命令只解文件、扁平化）。

## 6.6 口令错误在 stdout，且被 `\b` 切成两行

```
7z x -o/tmp/<演示目录> -y -p -bsp1 -bb1 -bso0 -bse1 -aoa -- secret.7z
stdout: "…\bERROR: /tmp/<演示目录>/secret.7z\r\nCannot open encrypted archive. Wrong password?\n…"
stderr: (空)
```
- 即使加了 `-bse1`，口令错误仍在 **stdout**；
- 而且 `ERROR:` 与 `Cannot open encrypted archive…` 是**两个 token**，
  只按 `ERROR` 关键字过滤日志会丢掉后半句 → 上层判定不出"需要口令"。
- 修法：token 里出现 `password` / `encrypted` / `can't open` / `cannot open` 也要收进日志。
- 另注：`x` 的退出码是 2（不是 Err），所以"是不是口令问题"只能靠日志文本判定。

## 7. 退出码

| 码 | 含义 | Lnzip 处理 |
|---|---|---|
| 0 | 成功 | 正常 |
| 1 | 有警告（如个别文件读不到） | 视为成功，状态栏提示「完成，但有警告」 |
| 2 | 致命错误（口令错、档案损坏、文件不存在） | 走错误框；口令错时弹「输入密码」 |
| 7 | 命令行错误 | 错误框（通常是 argv 组装 bug） |
| 8 | 内存不足 | 错误框 |
| 255 | 用户中断（kill） | 显示「操作已取消」 |

## 8. SFX 模块

本机只有 `7zCon.sfx`（控制台版）：`/usr/lib/7zip/7zCon.sfx`。
`-sfx<模块路径>` 可用；官方 Windows 版才有 `7z.sfx`（GUI 版）。

## 9. 其他实测

- `df -B1 --output=avail <dir>` 第二行取可用空间，用于状态栏第二段。
- `-mhe=on` 只对 7z 格式有效；zip 不能加密文件名。
- 删除条目（`d`）在固实 7z 上会重压缩整块，大档案耗时与压缩接近。
- 加密头档案 `l` 成功后，条目列表是**解密后**的完整清单（可直接显示大小/CRC）。
