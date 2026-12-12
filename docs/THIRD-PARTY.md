# 第三方组件

## 7-Zip（解压后端）

- 版本：26.06（源码固定，`scripts/fetch-7zip.sh` 带 sha256 校验）
- 用途：解压时解析压缩格式（进程内，随包分发 `lib7z.so`）
- 许可：GNU LGPL 2.1+，其中 unRAR 相关代码另受 unRAR restriction 约束
  （仅允许解压 RAR，禁止用于实现 RAR 压缩器）
- 上游：https://www.7-zip.org/ ，镜像 https://github.com/ip7z/7zip
- 修改：本项目在 `crates/lnzip-core/csrc/seven_shim.cpp` 增加 C 接口层
  （`lz_open/lz_extract/...`），并把它与 7-Zip 目标文件链接进同一个 `.so`；
  7-Zip 自身源码未修改。

分发 `lib7z.so` 时随包附上许可证文本（见 `packaging/debian/copyright` 与本站点 LICENSE 说明）。

### 已评估的 7-Zip 安全公告

| CVE | 影响 | 本项目状态 |
|---|---|---|
| [CVE-2026-125742](https://nvd.nist.gov/vuln/detail/cve-2026-125742) | 7-Zip **< 26.06**：LZX 解码器堆越界写。多卷 CAB 的续卷声明更小窗口时，陈旧的 `_pos` 绕过边界检查 → 可 RCE（CVSS 8.5） | **不受影响**，见下 |

不受影响的两条独立依据：

1. **版本已在修复版本之后**：本项目捆的是 `7-Zip 26.06 Sources`（`vendor/7zip/DOC/readme.txt` 首行），
   而公告的受影响范围是 `0 < 26.06`。对应修复点可在源码中复核：
   `vendor/7zip/CPP/7zip/Compress/LzxDecoder.cpp::Set_DictBits_and_Alloc()` —— 窗口尺寸变化时
   先 `z7_AlignedFree(_win)`，再把 `_winSize = 0; _pos = 0;` 一起重置，然后按新尺寸重新分配；
   `Code_WithExceedReadWrite()` 另有 `if (outSize > _winSize - _pos) return S_FALSE;` 兜底。
2. **该路径在本项目不可达**：漏洞需要"续卷"（多卷 CAB 的后续卷）。7-Zip 的 Cab handler 在
   `CabHandler.cpp` 里对续卷的入口是 `if (!openVolumeCallback) break;`，而本项目的打开回调
   （`crates/lnzip-core/csrc/seven_shim.cpp::OpenCb`）只实现
   `IArchiveOpenCallback` + `ICryptoGetTextPassword`，**没有实现 `IArchiveOpenVolumeCallback`**，
   因此遇到"有后卷"标记时直接停止，不会读取续卷。

复核命令：

```bash
head -1 vendor/7zip/DOC/readme.txt                 # 7-Zip 26.06 Sources
sed -n '/Set_DictBits_and_Alloc/,/^}/p' vendor/7zip/CPP/7zip/Compress/LzxDecoder.cpp | grep -n '_pos = 0'
grep -c IArchiveOpenVolumeCallback crates/lnzip-core/csrc/seven_shim.cpp   # 0
cargo test -p lnzip-core --test cab_robustness      # 畸形 CAB 不崩
```

顺带一条纪律：**如果将来实现 `IArchiveOpenVolumeCallback`**（用于多卷 `.partN.rar` 之类的需求），
必须同时确认捆入的 7-Zip 版本不低于 26.06 —— 那才会真正打开"续卷"这条代码路径。
