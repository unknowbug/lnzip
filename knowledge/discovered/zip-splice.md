# ZIP 拼接结构（伪装包）与修复算法

## 现象

`7z l 01.zip` → `ERROR: Is not archive`，但 `file 01.zip` 报 `Matroska data`。
实测样本：1,324,817,756 字节，前 460,613,812 字节是 MKV，ZIP 整体接在后面。

## 为什么只有 ZIP 需要这个

ZIP 的读档器要求两点同时成立：

1. EOCD（`PK\x05\x06`）位于文件末尾（允许 ≤65535 字节注释）；
2. `EOCD.cd_offset + EOCD.cd_size == EOCD 位置`。

把 ZIP 接在别的数据后面，第 2 条只在「偏移相对 ZIP 负载起点」时成立、而物理位置
全部后移 P；7z 直接判定非档案。其它格式没有「中央目录 + 末尾 EOCD」这套自描述结构，
拼接后本来就不可恢复，所以这类伪装包只用 ZIP。

## 两种偏移写法（都要处理）

| 形态 | 特征 | 修法 |
|---|---|---|
| `Relative` | `P = (EOCD - cd_size) - cd_offset > 0`，且 `CD[0].lho + P` 处是 `PK\x03\x04` | 丢掉前 P 字节即可，偏移天然自洽 |
| `Absolute` | EOCD 自洽（`P == 0`），但文件开头不是 `PK\x03\x04`、而 `CD[0].lho` 处是 | 丢掉前 `lho0` 字节，并把每条目 lho 与 EOCD.cd_offset 都减 `lho0` |
| `Trailing` | ZIP 在前，EOCD 之后还有数据 | 截断到 `EOCD 末尾`（流式扫描找自洽 EOCD） |

实测样本属 `Relative`：`CD[0].lho = 0` → `0 + P` 正好落在 `PK\x03\x04`。

## 判定不依赖前缀类型

只看 ZIP 自身结构；前缀只用于提示文案。识别表覆盖 Matroska/WebM、MP4/MOV（`ftyp` 分支）、
AVI/WAV/WebP（RIFF）、FLV、RealMedia、MPEG-PS、ASF/WMV、PNG、JPEG、GIF、BMP、TIFF、
HEIC/AVIF、MZ（PE/SFX）、RAR、7z、gzip；认不出就回显首 4 字节十六进制。

## 修复代价

修复副本 = 原文件尾部（样本 864 MB），复制耗时 0.28 秒（页面缓存命中）。
副本写到 `~/.cache/lnzip/fixed/<原名>-<路径哈希>.zip`，可随时删。

## 验证

- 23 条 zipfix 单测（含相对/绝对/尾部三种形态、截断档案不误判、魔数识别）；
- 真实样本：修复后 `7z l` 得 396 files / 44 folders，与原档中央目录一致；
- 应用内：打开 → 自动修复 → 用修复副本列举/解压。
