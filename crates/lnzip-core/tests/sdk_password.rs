//! 口令前置校验 + 提根落盘：加密档案在验过口令前不得产生任何文件系统副作用。
use lnzip_core::safe_fs::Existing;
use lnzip_core::sdk;
use std::path::{Path, PathBuf};
use std::process::Command;

fn have_backend() -> bool {
    if sdk::available() {
        return true;
    }
    if std::env::var_os("LNZIP_REQUIRE_SDK").is_some() {
        panic!("解压后端 lib7z.so 不可用：{}", sdk::unavailable_reason());
    }
    false
}

fn tmp(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("lnzip-pw-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn make_zip(dir: &Path) -> Option<PathBuf> {
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("A278/ポケ/inner")).ok()?;
    std::fs::write(src.join("A278/ポケ/a.json"), b"s1").ok()?;
    std::fs::write(src.join("A278/ポケ/inner/b.bin"), b"s2").ok()?;
    let arc = dir.join("d.zip");
    let st = Command::new("7z")
        .current_dir(&src)
        .args(["a", "-tzip", "-psecret", arc.to_str()?, "A278"])
        .output()
        .ok()?;
    st.status.success().then_some(arc)
}

#[test]
fn no_single_byte_before_password_is_verified() {
    if !have_backend() {
        return;
    }
    let dir = tmp("gate");
    let Some(arc) = make_zip(&dir) else { return };

    // 没有口令：探测必须回答"需要口令"
    assert_eq!(sdk::verify_password(&arc, None), Ok(false));
    assert_eq!(sdk::verify_password(&arc, Some("wrong")), Ok(false));
    assert_eq!(sdk::verify_password(&arc, Some("secret")), Ok(true));

    // 真解压（带口令）：选中 A278/ポケ/ → 提根后目标里应是 ポケ/…，没有 A278
    let dest = dir.join("out");
    let names = vec!["A278/ポケ/".to_string()];
    let plan = sdk::Plan {
        archive: &arc,
        selection: &names,
        dest: &dest,
        password: Some("secret"),
        existing: Existing::Replace,
        restore_meta: true,
    };
    let r = sdk::extract(&plan, |_| {}).unwrap();
    assert!(r.files >= 2, "应解出 2 个文件，实际 {}", r.files);
    assert!(dest.join("ポケ/a.json").exists(), "提根后应有 ポケ/a.json");
    assert!(!dest.join("A278").exists(), "不该残留 A278 目录");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn wrong_password_leaves_nothing_on_disk() {
    if !have_backend() {
        return;
    }
    let dir = tmp("wrongpw");
    let Some(arc) = make_zip(&dir) else { return };

    // 头部能读 → 档案"需要口令"（不需要试解就知道）
    assert!(sdk::needs_password(&arc), "加密档案应被识别为需要口令");

    let dest = dir.join("out");
    let names = vec!["A278/ポケ/".to_string()];
    let plan = sdk::Plan {
        archive: &arc,
        selection: &names,
        dest: &dest,
        password: Some("wrong"),
        existing: Existing::Replace,
        restore_meta: true,
    };
    let r = sdk::extract(&plan, |_| {});
    assert!(r.is_err(), "错误口令必须报错，实际 {:?}", r.map(|x| x.files));
    let leftovers: Vec<String> = std::fs::read_dir(&dest)
        .map(|d| d.flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "错误口令下目标目录必须为空，实际 {leftovers:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
