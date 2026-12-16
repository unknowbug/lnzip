//! 7-Zip SDK 解压后端的行为测试。
//!
//! 这些用例覆盖事故后的验收要求：**原有数据不能被删、选中目录提根的落盘位置、
//! 冲突策略、加密档案**。缺 lib7z.so 时整组跳过（不伪造通过）。

use lnzip_core::safe_fs::Existing;
use lnzip_core::sdk;
use std::path::{Path, PathBuf};

fn have_backend() -> bool {
    // 测试环境：优先用仓库内构建出来的 lib7z.so
    if std::env::var_os("LNZIP_7Z_LIB").is_none() {
        let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        p.pop();
        p.pop();
        let so = p.join("vendor/7zip-build/lib7z.so");
        if so.exists() {
            std::env::set_var("LNZIP_7Z_LIB", so);
        } else if Path::new("/usr/lib/lnzip/lib7z.so").exists() {
            std::env::set_var("LNZIP_7Z_LIB", "/usr/lib/lnzip/lib7z.so");
        }
    }
    if sdk::available() {
        return true;
    }
    if std::env::var_os("LNZIP_REQUIRE_SDK").is_some() {
        panic!("解压后端 lib7z.so 不可用：{}", sdk::unavailable_reason());
    }
    eprintln!("跳过：{}", sdk::unavailable_reason());
    false
}

fn tmp(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "lnzip-sdk-{}-{}-{tag}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn seven_zip(dir: &Path, files: &[(&str, &[u8])], args: &[&str]) -> Option<PathBuf> {
    let src = dir.join("src");
    for (name, data) in files {
        let p = src.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
    }
    let arc = dir.join("a.7z");
    let mut cmd = std::process::Command::new("7z");
    cmd.current_dir(&src).arg("a").arg(&arc);
    for a in args {
        cmd.arg(a);
    }
    for (n, _) in files {
        cmd.arg(n);
    }
    let ok = cmd.output().map(|o| o.status.success()).unwrap_or(false);
    ok.then_some(arc)
}

#[test]
fn keeps_existing_files_and_extracts_new_ones() {
    if !have_backend() {
        return;
    }
    let dir = tmp("keep");
    let Some(arc) = seven_zip(&dir, &[("d/y.txt", b"new"), ("d/z.txt", b"zz")], &["-t7z"]) else {
        return;
    };
    let dest = dir.join("out");
    std::fs::create_dir_all(dest.join("d")).unwrap();
    std::fs::write(dest.join("d/y.txt"), b"old").unwrap();
    std::fs::write(dest.join("KEEP.txt"), b"keep").unwrap();

    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Skip,
        restore_meta: true,
    };
    let rep = sdk::extract(&plan, |_| {}).unwrap();
    assert_eq!(std::fs::read(dest.join("d/y.txt")).unwrap(), b"old", "跳过应保留原文件");
    assert!(dest.join("d/z.txt").is_file(), "新文件仍要解出");
    assert!(dest.join("KEEP.txt").is_file(), "目标里原有文件不能少");
    assert!(rep.files >= 1);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn selection_becomes_root_without_leftover_dirs() {
    if !have_backend() {
        return;
    }
    let dir = tmp("strip");
    let Some(arc) = seven_zip(
        &dir,
        &[("A277/ポクと痴女/y.txt", b"top"), ("A277/ポクと痴女/近所編/x.txt", b"deep")],
        &["-t7z"],
    ) else {
        return;
    };
    let dest = dir.join("out");
    let sel = vec!["A277/ポクと痴女/".to_string()];
    let plan = sdk::Plan {
        archive: &arc,
        selection: &sel,
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: true,
    };
    let rep = sdk::extract(&plan, |_| {}).unwrap();
    assert_eq!(rep.anchor, "A277");
    assert!(dest.join("ポクと痴女/y.txt").is_file());
    assert!(dest.join("ポクと痴女/近所編/x.txt").is_file());
    assert!(!dest.join("A277").exists(), "不能残留 A277 目录");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rename_creates_numbered_copy() {
    if !have_backend() {
        return;
    }
    let dir = tmp("rename");
    let Some(arc) = seven_zip(&dir, &[("d/y.txt", b"new")], &["-t7z"]) else {
        return;
    };
    let dest = dir.join("out");
    std::fs::create_dir_all(dest.join("d")).unwrap();
    std::fs::write(dest.join("d/y.txt"), b"old").unwrap();
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Rename,
        restore_meta: true,
    };
    sdk::extract(&plan, |_| {}).unwrap();
    assert_eq!(std::fs::read(dest.join("d/y.txt")).unwrap(), b"old");
    assert!(dest.join("d/y (2).txt").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn encrypted_7z_with_header_encryption() {
    if !have_backend() {
        return;
    }
    let dir = tmp("enc7z");
    let Some(arc) = seven_zip(&dir, &[("d/secret.txt", b"classified")], &["-t7z", "-psecret", "-mhe=on"])
    else {
        return;
    };
    let dest = dir.join("out");
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: Some("secret"),
        existing: Existing::Replace,
        restore_meta: true,
    };
    sdk::extract(&plan, |_| {}).expect("加密头 7z 应能解出");
    assert_eq!(std::fs::read(dest.join("d/secret.txt")).unwrap(), b"classified");

    // 错误口令必须失败，而不是产出垃圾
    let dest2 = dir.join("out2");
    let bad = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest2,
        password: Some("wrong"),
        existing: Existing::Replace,
        restore_meta: true,
    };
    assert!(sdk::extract(&bad, |_| {}).is_err(), "错误口令必须报错");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn restores_timestamp_and_mode_when_enabled() {
    if !have_backend() {
        return;
    }
    let dir = tmp("meta");
    let Some(arc) = seven_zip(&dir, &[("d/a.txt", b"hi")], &["-t7z"]) else {
        return;
    };
    // 开：还原
    let dest = dir.join("out");
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: true,
    };
    sdk::extract(&plan, |_| {}).unwrap();
    let m1 = std::fs::metadata(dest.join("d/a.txt")).unwrap().modified().unwrap();
    // 关：不还原（时间戳应接近"现在"）
    let dest2 = dir.join("out2");
    let plan2 = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest2,
        password: None,
        existing: Existing::Replace,
        restore_meta: false,
    };
    sdk::extract(&plan2, |_| {}).unwrap();
    let m2 = std::fs::metadata(dest2.join("d/a.txt")).unwrap().modified().unwrap();
    assert_ne!(m1, m2, "还原与不还原的时间戳应当不同");
    let _ = std::fs::remove_dir_all(&dir);
}

/// 构造一个 tar：条目顺序可控（文件 → 目录 → 文件/符号链接）。
/// 用于验证「目录条目的 kOK 不会把元数据套到上一个文件上」与 symlink 父目录补建。
fn make_tar(dir: &Path, files: &[(&str, &[u8])], links: &[(&str, &str)], modes: &[(&str, u32)]) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let src = dir.join("tsrc");
    for (name, data) in files {
        if name.ends_with('/') {
            std::fs::create_dir_all(src.join(name)).unwrap();
            continue;
        }
        let p = src.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
    }
    for (name, target) in links {
        let p = src.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(target, &p).unwrap();
    }
    for (name, mode) in modes {
        let p = src.join(name);
        let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(*mode));
    }
    // 逐项给出成员顺序，GNU tar 保持命令行顺序
    let mut members: Vec<String> = Vec::new();
    for (name, _) in files {
        members.push((*name).to_string());
    }
    for (name, _) in links {
        members.push((*name).to_string());
    }
    let arc = dir.join("t.tar");
    let mut cmd = std::process::Command::new("tar");
    cmd.current_dir(&src).arg("--no-recursion").arg("-cf").arg(&arc).args(&members);
    cmd.output().ok().filter(|o| o.status.success()).map(|_| arc)
}

#[test]
fn dir_entry_does_not_clobber_previous_file_meta() {
    if !have_backend() {
        return;
    }
    let dir = tmp("metadir");
    // 条目顺序：a.txt（文件，0644）→ sub/（目录，0755）→ sub/b.txt
    let Some(arc) = make_tar(
        &dir,
        &[("a.txt", b"aaa"), ("sub/", b""), ("sub/b.txt", b"bbb")],
        &[],
        &[("a.txt", 0o644), ("sub", 0o755)],
    ) else {
        return;
    };
    let dest = dir.join("out");
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: true,
    };
    sdk::extract(&plan, |_| {}).unwrap();
    use std::os::unix::fs::PermissionsExt;
    let mode = std::fs::metadata(dest.join("a.txt")).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644, "a.txt 的权限不能被后面的目录条目覆盖（实际 {mode:o}）");
    assert_eq!(std::fs::read(dest.join("a.txt")).unwrap(), b"aaa");
    assert_eq!(std::fs::read(dest.join("sub/b.txt")).unwrap(), b"bbb");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn nested_symlink_is_created_as_symlink() {
    if !have_backend() {
        return;
    }
    let dir = tmp("symlink");
    let Some(arc) = make_tar(
        &dir,
        &[("sub/", b""), ("sub/b.txt", b"bbb")],
        &[("sub/link", "b.txt")],
        &[],
    ) else {
        return;
    };
    let dest = dir.join("out");
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: true,
    };
    sdk::extract(&plan, |_| {}).unwrap();
    let md = std::fs::symlink_metadata(dest.join("sub/link")).unwrap();
    assert!(md.file_type().is_symlink(), "深层 symlink 应原样建为符号链接");
    assert_eq!(std::fs::read_link(dest.join("sub/link")).unwrap(), PathBuf::from("b.txt"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 手工构造 ustar 归档：成员名/类型/内容完全可控（不经过文件系统）。
/// typeflag: b'0'=文件, b'5'=目录, b'2'=符号链接（内容为链接目标）。
fn ustar_tar(entries: &[(&str, u8, &[u8])]) -> Vec<u8> {
    fn octal(v: usize, width: usize) -> Vec<u8> {
        let mut s = format!("{:0w$o}", v, w = width - 1).into_bytes();
        s.push(0);
        s
    }
    let mut out: Vec<u8> = Vec::new();
    for (name, typ, data) in entries {
        let mut h = [0u8; 512];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..108].copy_from_slice(&octal(if *typ == b'5' { 0o755 } else { 0o644 }, 8));
        h[108..116].copy_from_slice(&octal(0, 8));
        h[116..124].copy_from_slice(&octal(0, 8));
        h[124..136].copy_from_slice(&octal(data.len(), 12));
        h[136..148].copy_from_slice(&octal(0, 12));
        h[148..156].fill(b' ');
        h[156] = *typ;
        h[257..262].copy_from_slice(b"ustar");
        h[263..265].copy_from_slice(b"00");
        let sum: u32 = h.iter().map(|b| *b as u32).sum();
        let ck = format!("{:06o}\0 ", sum).into_bytes();
        h[148..156].copy_from_slice(&ck);
        out.extend_from_slice(&h);
        out.extend_from_slice(data);
        let pad = (512 - data.len() % 512) % 512;
        out.resize(out.len() + pad, 0);
    }
    out.resize(out.len() + 1024, 0);
    out
}

#[test]
fn symlink_escape_does_not_write_outside_dest() {
    if !have_backend() {
        return;
    }
    let dir = tmp("escape");
    let outside = dir.join("outside_dir");
    std::fs::create_dir_all(&outside).unwrap();
    let tar = ustar_tar(&[
        ("sub/", b'5', b""),
        ("sub/link", b'2', b"../../outside_dir"),
        ("sub/link/pwn.txt", b'0', b"EVIL"),
    ]);
    let arc = dir.join("evil.tar");
    std::fs::write(&arc, &tar).unwrap();
    let dest = dir.join("out");
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: false,
    };
    let _ = sdk::extract(&plan, |_| {});
    assert!(!outside.join("pwn.txt").exists(), "不得经由归档内 symlink 写到解压目标之外");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn existing_symlink_target_is_not_followed() {
    if !have_backend() {
        return;
    }
    let dir = tmp("symlinktarget");
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, b"ORIGINAL").unwrap();
    let dest = dir.join("out");
    std::fs::create_dir_all(&dest).unwrap();
    std::os::unix::fs::symlink(&victim, dest.join("a.txt")).unwrap();
    let tar = ustar_tar(&[("a.txt", b'0', b"EVIL")]);
    let arc = dir.join("a.tar");
    std::fs::write(&arc, &tar).unwrap();
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: false,
    };
    let _ = sdk::extract(&plan, |_| {});
    assert_eq!(std::fs::read(&victim).unwrap(), b"ORIGINAL", "不得跟随目标目录里已有的符号链接覆盖外部文件");
    assert!(std::fs::symlink_metadata(dest.join("a.txt")).unwrap().file_type().is_symlink());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deferred_dir_creation_does_not_follow_later_symlink() {
    if !have_backend() {
        return;
    }
    let dir = tmp("deferred");
    let outside = dir.join("outside_dir");
    std::fs::create_dir_all(&outside).unwrap();
    // 先排一个目录条目（延迟创建），后面再用同名 symlink 占位
    let tar = ustar_tar(&[
        ("a/b/", b'5', b""),
        ("a", b'2', b"../outside_dir"),
    ]);
    let arc = dir.join("evil2.tar");
    std::fs::write(&arc, &tar).unwrap();
    let dest = dir.join("out");
    let plan = sdk::Plan {
        archive: &arc,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: false,
    };
    let _ = sdk::extract(&plan, |_| {});
    assert!(!outside.join("b").exists(), "延迟创建的目录不得顺着后出现的 symlink 写到目标之外");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn split_7z_volumes_open_and_extract() {
    if !have_backend() {
        return;
    }
    let dir = tmp("splitvol");
    let src = dir.join("src");
    std::fs::create_dir_all(&src).unwrap();
    // 伪随机内容，避免被压缩后只剩单卷
    let mut st = 0x1234_5678u32;
    for name in ["big0.bin", "big1.bin", "big2.bin"] {
        let mut data = Vec::with_capacity(300_000);
        for _ in 0..300_000 {
            st = st.wrapping_mul(1664525).wrapping_add(1013904223);
            data.push((st >> 24) as u8);
        }
        std::fs::write(src.join(name), data).unwrap();
    }
    let arc = dir.join("s.7z");
    let ok = std::process::Command::new("7z")
        .current_dir(&src)
        .args(["a", "-t7z", "-v200k", arc.to_str().unwrap(), "big0.bin", "big1.bin", "big2.bin"])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    assert!(ok, "造分卷样本失败（需要 7z）");
    let first = dir.join("s.7z.001");
    assert!(dir.join("s.7z.002").exists(), "样本应当产生多个卷");
    let list = sdk::entries(&first, None).expect("SDK 应能打开 .7z.001 分卷");
    let names: Vec<&str> = list.iter().map(|e| e.path.as_str()).collect();
    for n in ["big0.bin", "big1.bin", "big2.bin"] {
        assert!(names.iter().any(|x| x.ends_with(n)), "缺少条目 {n}: {names:?}");
    }
    let dest = dir.join("out");
    let plan = sdk::Plan {
        archive: &first,
        selection: &[],
        dest: &dest,
        password: None,
        existing: Existing::Replace,
        restore_meta: false,
    };
    sdk::extract(&plan, |_| {}).expect("分卷应能解出");
    for name in ["big0.bin", "big1.bin", "big2.bin"] {
        assert_eq!(
            std::fs::read(dest.join(name)).unwrap(),
            std::fs::read(src.join(name)).unwrap(),
            "{name} 解出内容应与源一致"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
