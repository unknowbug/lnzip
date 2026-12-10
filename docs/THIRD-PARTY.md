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
