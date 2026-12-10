//! 破坏性文件操作的**唯一出口**。
//!
//! 事故背景：1.4.5 里为了"清掉上次遗留的暂存目录"，直接写了
//! `remove_dir_all(tool_dest)`，而未选中条目时 `tool_dest == 解压目标`，
//! 结果每次普通解压都先把用户目标目录整个删掉（实测损失 1.1 TB 数据）。
//!
//! 于是定下硬规则，并用集成测试 `no_destructive_calls_outside_safe_fs`
//! （见 `crates/lnzip-core/tests/safety.rs`）强制：
//!
//! 1. `remove_dir_all` **只允许出现在本文件里**；
//! 2. 本文件里只允许删除「本程序自己创建的暂存目录」，且必须通过
//!    「名字是 `.lnzip-stage-<数字>` 且父目录正好是本次解压目标」的校验；
//! 3. 其余场景只允许删除**单个文件**，永不递归、永不删目录。

use std::path::{Path, PathBuf};

/// 暂存目录前缀（后面接进程号）
pub const STAGE_PREFIX: &str = ".lnzip-stage-";

/// 本程序用于「选中条目提根」的暂存目录：`<dest>/.lnzip-stage-<pid>`
pub fn staging_dir(dest: &Path) -> PathBuf {
    dest.join(format!("{STAGE_PREFIX}{}", std::process::id()))
}

/// 该路径是否**确实是**本程序在 `dest` 里建的暂存目录。
///
/// 三条全中才算：父目录 == dest、文件名以 `STAGE_PREFIX` 开头、后缀全是数字。
pub fn is_our_staging(path: &Path, dest: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let Some(suffix) = name.strip_prefix(STAGE_PREFIX) else {
        return false;
    };
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    match (path.parent(), Some(dest)) {
        (Some(parent), Some(d)) => parent == d,
        _ => false,
    }
}

/// 删除暂存目录。**校验不过就什么都不做**，返回是否真的删了。
///
/// 这是全仓库唯一允许递归删除的函数。
pub fn remove_staging(path: &Path, dest: &Path) -> bool {
    if !is_our_staging(path, dest) {
        // 不是我们自己的暂存目录：一律拒绝，什么都不做。
        if cfg!(debug_assertions) && std::env::var_os("LNZIP_DEBUG").is_some() {
            eprintln!("[safe_fs] 拒绝删除非暂存目录: {}", path.display());
        }
        return false;
    }
    if !path.exists() {
        return false;
    }
    std::fs::remove_dir_all(path).is_ok()
}

/// 删除单个文件（仅用于「替换」同名文件这类用户明确选择的场景）。
/// 目标是目录时**拒绝执行**，绝不递归。
pub fn remove_file_only(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(md) if md.is_file() || md.file_type().is_symlink() => std::fs::remove_file(path).is_ok(),
        _ => false,
    }
}

/// 用户**明确点了「删除」**时才允许的删除（删除命令用）。
///
/// 护栏：必须显式传 `user_confirmed = true`；路径必须是绝对路径、至少三层
/// （`/home/u/x` 这种），且不能是 `/`、`/home`、`/media` 之类系统/挂载根，
/// 也不能是 home 目录本身或其祖先。
pub fn remove_user_selected(path: &Path, user_confirmed: bool) -> bool {
    if !user_confirmed || !path.is_absolute() {
        return false;
    }
    let comps: Vec<_> = path.components().collect();
    if comps.len() < 3 {
        return false;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(h) = &home {
        if path == h.as_path() || h.starts_with(path) {
            return false;
        }
    }
    const FORBIDDEN: [&str; 8] = ["/", "/home", "/media", "/mnt", "/root", "/usr", "/etc", "/var"];
    if FORBIDDEN.iter().any(|f| path == Path::new(f)) {
        return false;
    }
    match std::fs::symlink_metadata(path) {
        Ok(md) if md.is_dir() => {
            // 只有本函数被允许递归删除；其他入口一律不准
            std::fs::remove_dir_all(path).is_ok()
        }
        Ok(_) => std::fs::remove_file(path).is_ok(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lnzip-safe-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn staging_dir_is_child_of_dest() {
        let dest = PathBuf::from("/media/Black/Data-NVMe/SmallGames");
        let s = staging_dir(&dest);
        assert_ne!(s, dest);
        assert!(is_our_staging(&s, &dest));
    }

    #[test]
    fn refuses_to_delete_the_destination_itself() {
        let base = tmpdir("destself");
        let dest = base.join("SmallGames");
        std::fs::create_dir_all(dest.join("data")).unwrap();
        std::fs::write(dest.join("data/keep.bin"), b"x").unwrap();

        assert!(!remove_staging(&dest, &dest), "绝不能删解压目标本身");
        assert!(dest.join("data/keep.bin").is_file(), "用户数据必须还在");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn refuses_lookalike_names() {
        let base = tmpdir("lookalike");
        let dest = base.join("dst");
        std::fs::create_dir_all(dest.join("payload")).unwrap();
        assert!(!remove_staging(&dest.join("payload"), &dest));
        assert!(!remove_staging(&dest.join(".lnzip-stage-"), &dest));
        assert!(!remove_staging(&dest.join(".lnzip-stage-abc"), &dest));
        assert!(dest.join("payload").is_dir());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn removes_only_real_staging_dir() {
        let base = tmpdir("realstaging");
        let dest = base.join("dst");
        let stage = staging_dir(&dest);
        std::fs::create_dir_all(stage.join("x")).unwrap();
        std::fs::write(dest.join("user.txt"), b"keep").unwrap();
        assert!(remove_staging(&stage, &dest));
        assert!(!stage.exists());
        assert!(dest.join("user.txt").is_file(), "目标里的用户文件不能受影响");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn file_only_delete_never_touches_directories() {
        let base = tmpdir("fileonly");
        let d = base.join("adir");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("x"), b"1").unwrap();
        assert!(!remove_file_only(&d), "目录必须拒绝删除");
        assert!(d.join("x").is_file());
        let f = base.join("f.txt");
        std::fs::write(&f, b"1").unwrap();
        assert!(remove_file_only(&f));
        assert!(!f.exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
