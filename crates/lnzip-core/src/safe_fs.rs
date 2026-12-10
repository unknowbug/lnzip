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

use std::path::Path;

// 本模块**不提供删除用户数据的接口**。
// 唯一允许的删除：本程序自己在系统临时目录里建的 `lnzip-*` 临时文件
// （估算功能的中间产物）。目录一概不删；用户文件一概不删。

/// 删除本程序自己的临时文件：必须在 `$TMPDIR` 下、文件名以 `lnzip-` 开头、且是普通文件。
/// 任何一条不满足就什么都不做。
pub fn remove_own_temp(path: &Path) -> bool {
    let tmp = std::env::temp_dir();
    let Some(parent) = path.parent() else { return false };
    if parent != tmp {
        return false;
    }
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if !name.starts_with("lnzip-") {
        return false;
    }
    match std::fs::symlink_metadata(path) {
        Ok(md) if md.is_file() => std::fs::remove_file(path).is_ok(),
        _ => false,
    }
}

/// 把一个文件或目录移动到 `dst`（`dst` 已存在时合并目录、覆盖同名文件）。
/// 这是「选中条目提根」用的：从 `dest/<anchor>/<root>` 搬到 `dest/<root>`。
pub fn move_into(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !dst.exists() {
        return std::fs::rename(src, dst);
    }
    if src.is_dir() && dst.is_dir() {
        for entry in std::fs::read_dir(src)? {
            let e = entry?;
            move_into(&e.path(), &dst.join(e.file_name()))?;
        }
        // 逐项搬空后 src 已空，留下空目录（不删除）
        return Ok(());
    }
    if dst.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "目标是目录，拒绝用文件覆盖",
        ));
    }
    std::fs::rename(src, dst).or_else(|_| {
        std::fs::copy(src, dst)?;
        Ok(()) // 复制后源文件保留，不删除
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_merges_and_keeps_existing() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!("lnzip-mv-{}-{stamp}", std::process::id()));
        let src = base.join("src/Dir");
        let dst = base.join("dst/Dir");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::create_dir_all(dst.join("keep")).unwrap();
        std::fs::write(src.join("a.txt"), b"a").unwrap();
        std::fs::write(dst.join("keep/c.txt"), b"c").unwrap();

        move_into(&src, &dst).unwrap();
        assert!(dst.join("a.txt").is_file());
        assert!(dst.join("keep/c.txt").is_file(), "目标里原有内容不能少");
        let _ = std::fs::remove_dir_all(&base); // 测试自己的临时目录
    }
}
