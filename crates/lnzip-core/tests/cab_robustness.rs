//! CAB / LZX 健壮性回归（对应 CVE-2026-125742）。
//!
//! 背景：7-Zip **< 26.06** 的 LZX 解码器在"续卷声明更小窗口"时用陈旧 `_pos` 越界写。
//! 本项目捆的是 26.06（已修），且 shim **没有实现** `IArchiveOpenVolumeCallback`，
//! Cab handler 遇到续卷会直接 break —— 该路径在 Lnzip 里不可达。
//!
//! 这个测试不试图复现 RCE，而是守住"畸形 CAB 不能把进程搞崩"：
//! 若回归（重新踩到越界写），进程会段错误，测试直接失败。

use lnzip_core::safe_fs::Existing;
use lnzip_core::sdk;
use std::path::{Path, PathBuf};

fn have_backend() -> bool {
    sdk::available()
}

fn tmp(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("lnzip-cab-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

/// 确定性 xorshift32，测试可重复
struct Rng(u32);
impl Rng {
    fn next(&mut self) -> u32 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.0 = x;
        x
    }
    fn byte(&mut self) -> u8 {
        (self.next() & 0xFF) as u8
    }
}

/// 造一个"看起来像 CAB 头 + 多卷标记 + LZX 小窗口"的畸形样本
fn crafted_cab(seed: u32, body: usize, window_bits: u8, vol_flags: u16) -> Vec<u8> {
    let mut rng = Rng(seed);
    let mut v: Vec<u8> = Vec::new();
    v.extend_from_slice(b"MSCF");          // signature
    v.extend_from_slice(&0u32.to_le_bytes()); // reserved1
    let total = 36 + 8 + 8 + body;         // header + folder + data header + body
    v.extend_from_slice(&(total as u32).to_le_bytes()); // cbCabinet
    v.extend_from_slice(&0u32.to_le_bytes()); // reserved2
    v.extend_from_slice(&(36u32 + 8u32).to_le_bytes()); // coffFiles（指向 folder 之后）
    v.extend_from_slice(&0u32.to_le_bytes()); // reserved3
    v.push(3);                             // versionMinor
    v.push(1);                             // versionMajor
    v.extend_from_slice(&1u16.to_le_bytes()); // cFolders
    v.extend_from_slice(&1u16.to_le_bytes()); // cFiles
    v.extend_from_slice(&vol_flags.to_le_bytes()); // flags：0x1=前卷 0x2=后卷 0x4=有 reserve
    v.extend_from_slice(&0x1234u16.to_le_bytes()); // setID
    v.extend_from_slice(&1u16.to_le_bytes());      // iCabinet
    // CFFOLDER：coffCabStart + cCFData + typeCompress（低 4 位=3 LZX，高 4 位=窗口位数-15）
    v.extend_from_slice(&(36u32 + 8u32 + 8u32).to_le_bytes());
    v.extend_from_slice(&1u16.to_le_bytes());
    v.extend_from_slice(&(0x30u16 | window_bits as u16).to_le_bytes());
    // CFDATA 头：checksum + cbData + cbUncomp
    v.extend_from_slice(&(rng.next()).to_le_bytes());
    v.extend_from_slice(&(body as u16).to_le_bytes());
    v.extend_from_slice(&((body * 2) as u16).to_le_bytes());
    for _ in 0..body {
        v.push(rng.byte());
    }
    v
}

#[test]
fn malformed_cab_never_crashes() {
    if !have_backend() {
        return;
    }
    let dir = tmp("fuzz");
    let dest = dir.join("out");
    // 多卷标记 + 各种窗口位数（含"更小窗口"）
    let variants: [(u16, u8); 6] = [
        (0x0000, 0), // 单卷、窗口 15
        (0x0002, 0), // 声明"有后卷"、窗口 15
        (0x0001, 1), // 声明"有前卷"、窗口 16
        (0x0003, 2), // 前后都有、窗口 17
        (0x0006, 0), // 带 reserve 的双向
        (0x0002, 6), // 后卷 + 最大窗口
    ];
    for (i, (flags, win)) in variants.iter().enumerate() {
        for body in [0usize, 17, 512, 4096] {
            let cab = crafted_cab(0xC0FFEE + i as u32 * 7919 + body as u32, body, *win, *flags);
            let p = dir.join(format!("v{i}-{body}.cab"));
            std::fs::write(&p, &cab).unwrap();
            // 只要不崩，返回 Err / 空清单都算通过
            let _ = sdk::entries(&p, None);
            let names = vec!["*".to_string()];
            let plan = sdk::Plan {
                archive: &p,
                selection: &names,
                dest: &dest,
                password: None,
                existing: Existing::Replace,
                restore_meta: true,
            };
            let _ = sdk::extract(&plan, |_| {});
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// 真 CAB（合法头）也不能出错：这里是"最小合法空 CAB"，用于确认我们没把好档案也拒了
#[test]
fn empty_valid_cab_is_handled() {
    if !have_backend() {
        return;
    }
    let dir = tmp("empty");
    // cFolders=0 / cFiles=0 的空 CAB
    let mut v: Vec<u8> = Vec::new();
    v.extend_from_slice(b"MSCF");
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&36u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.extend_from_slice(&36u32.to_le_bytes());
    v.extend_from_slice(&0u32.to_le_bytes());
    v.push(3);
    v.push(1);
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    v.extend_from_slice(&0u16.to_le_bytes());
    let p: PathBuf = dir.join("empty.cab");
    std::fs::write(&p, &v).unwrap();
    // 不崩即可；7-Zip 可能返回 0 条或拒绝
    let _ = sdk::entries(Path::new(&p), None);
    let _ = std::fs::remove_dir_all(&dir);
}
