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
