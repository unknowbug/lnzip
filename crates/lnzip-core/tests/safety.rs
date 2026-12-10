//! 安全闸门：静态检查整个 workspace 的源码，禁止"随手删用户目录"。
//!
//! 规则（由 1.1 TB 数据被误删的事故换来）：
//!
//! * 产品代码里**禁止出现任何删除调用**：`remove_dir_all(` / `remove_file(` /
//!   `remove_staging(` / `remove_user_selected(` 一律不许（唯一例外是
//!   `safe_fs::remove_own_temp` 内部，且它只删 `$TMPDIR/lnzip-*` 普通文件）；
//! * 目录一律不删；用户文件一律不删。

use std::path::{Path, PathBuf};

fn workspace_root() -> PathBuf {
    // 本测试文件位于 <root>/crates/lnzip-core/tests/safety.rs
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop(); // crates
    p.pop(); // root
    p
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().and_then(|s| s.to_str()) == Some("target") {
                continue;
            }
            collect_rs(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

#[test]
fn no_destructive_calls_outside_safe_fs() {
    let root = workspace_root();
    let allowed = root.join("crates/lnzip-core/src/safe_fs.rs");
    // 产品代码里出现的删除调用：全部禁止（测试代码、safe_fs 内部除外）
    let bans = [
        "remove_dir_all(",
        "remove_staging(",
        "remove_user_selected(",
        "remove_file(",
    ];
    let mut files = Vec::new();
    collect_rs(&root.join("crates"), &mut files);
    assert!(!files.is_empty(), "没扫到源码文件，路径算错了？");

    let mut offenders: Vec<String> = Vec::new();
    for f in &files {
        if *f == allowed {
            continue;
        }
        // 集成测试文件（tests/ 下）只清理自建临时目录，不参与产品代码闸门
        if f.parent().and_then(|p| p.file_name()).and_then(|s| s.to_str()) == Some("tests") {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(f) else { continue };
        // `mod tests` 之后是测试代码（只清理测试自建的临时目录），不设闸
        let test_start = src.find("mod tests {").map(|i| src[..i].matches('\n').count());
        for (ln, line) in src.lines().enumerate() {
            if let Some(t0) = test_start {
                if ln >= t0 {
                    break;
                }
            }
            // 注释里提到不算
            let code = line.split("//").next().unwrap_or("");
            for ban in bans {
                if code.contains(ban) {
                    offenders.push(format!("{}:{}: {}", f.display(), ln + 1, line.trim()));
                    break;
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "禁止在 safe_fs.rs 之外递归删除目录（历史上曾因此删光用户数据）：\n{}",
        offenders.join("\n")
    );
}
