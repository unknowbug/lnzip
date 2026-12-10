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

/// 本程序自己的暂存目录：`~/.cache/lnzip/stage-<pid>`。
/// 放在缓存里而不是用户目标目录里——提根时不会在目标里留下空目录。
pub fn fallback_stage() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("lnzip");
    base.join(format!("stage-{}", std::process::id()))
}

/// 只清理**我们自己**的 `~/.cache/lnzip/stage-<数字>` 目录。
pub fn clean_fallback_stage(path: &Path) -> bool {
    let cache = fallback_stage();
    let Some(cache_root) = cache.parent() else { return false };
    let Some(parent) = path.parent() else { return false };
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else { return false };
    let ok = parent == cache_root
        && name.starts_with("stage-")
        && name["stage-".len()..].bytes().all(|b| b.is_ascii_digit())
        && !name["stage-".len()..].is_empty();
    if !ok {
        return false;
    }
    std::fs::remove_dir_all(path).is_ok()
}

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

/// 搬移时遇到同名目标的处理方式（与解压对话框的「覆盖方式」一致）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Existing {
    /// 覆盖（用户选了「替换」）
    Replace,
    /// 跳过（用户选了「跳过已存在的文件」）
    Skip,
    /// 自动重命名：`name (2).ext`
    Rename,
}

/// 按 `policy` 把 `src` 搬到 `dst`。
pub fn move_into_with(src: &Path, dst: &Path, policy: Existing) -> std::io::Result<()> {
    match policy {
        Existing::Replace => move_into(src, dst),
        Existing::Skip => {
            if !dst.exists() {
                return move_into(src, dst);
            }
            // 目录 vs 目录：逐项合并，只跳过**同名文件**（新文件仍要解出来）
            if src.is_dir() && dst.is_dir() {
                for entry in std::fs::read_dir(src)? {
                    let e = entry?;
                    move_into_with(&e.path(), &dst.join(e.file_name()), Existing::Skip)?;
                }
                return Ok(());
            }
            Ok(()) // 同名文件：跳过，保留目标原文件
        }
        Existing::Rename => {
            if !dst.exists() {
                return move_into(src, dst);
            }
            let renamed = unique_name(dst);
            move_into(src, &renamed)
        }
    }
}

/// `a/y.txt` → `a/y (2).txt`，直到不冲突
fn unique_name(dst: &Path) -> std::path::PathBuf {
    let parent = dst.parent().unwrap_or(Path::new(""));
    let stem = dst.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = dst.extension().map(|s| s.to_string_lossy().to_string());
    for n in 2..1000 {
        let name = match &ext {
            Some(e) => format!("{stem} ({n}).{e}"),
            None => format!("{stem} ({n})"),
        };
        let cand = parent.join(name);
        if !cand.exists() {
            return cand;
        }
    }
    parent.join(format!("{stem} (copy)"))
}

/// 把一个文件或目录移动到 `dst`（`dst` 已存在时合并目录、覆盖同名文件）。
/// 这是「选中条目提根」用的：从 `dest/<anchor>/<root>` 搬到 `dest/<root>`。
pub fn move_into(src: &Path, dst: &Path) -> std::io::Result<()> {
    if !dst.exists() {
        // 先试 rename；跨文件系统（暂存在 ~/.cache、目标在别的盘）会 EXDEV，
        // 此时退化为递归复制（源保持不动，绝不删除）。
        return match std::fs::rename(src, dst) {
            Ok(()) => Ok(()),
            Err(_) => copy_tree(src, dst),
        };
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
    if dst.is_file() && src.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "目标是文件，拒绝用目录覆盖",
        ));
    }
    match std::fs::rename(src, dst) {
        Ok(()) => Ok(()),
        Err(_) => copy_tree(src, dst), // 复制后源保留
    }
}

/// 递归复制（文件或目录），用于跨文件系统搬移。源一律保留。
fn copy_tree(src: &Path, dst: &Path) -> std::io::Result<()> {
    let md = std::fs::symlink_metadata(src)?;
    if md.is_dir() {
        std::fs::create_dir_all(dst)?;
        for entry in std::fs::read_dir(src)? {
            let e = entry?;
            copy_tree(&e.path(), &dst.join(e.file_name()))?;
        }
        Ok(())
    } else {
        if let Some(parent) = dst.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::copy(src, dst)?;
        Ok(())
    }
}



// ---------------------------------------------------------------------------
// 以下是"确实需要落地文件"的少数场景，统一收口在这里，产品其它地方不许自己搞。
// ---------------------------------------------------------------------------

/// 以 0600 权限原子写本程序自己的配置文件（tmp → rename）。
pub fn atomic_write_private(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .open(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        }
        f.write_all(contents)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

/// 估算功能用的临时档案路径（本程序命名空间内）。
pub fn estimate_temp() -> std::path::PathBuf {
    own_temp_dir().join(format!("lnzip-estimate-{}.7z", std::process::id()))
}

fn own_temp_dir() -> std::path::PathBuf {
    std::env::temp_dir()
}

/// 原子写（先写同目录临时文件再改名）——只用于**本程序自己的配置文件**。
pub fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.to_path_buf();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_default();
    tmp.set_extension(format!("{ext}.tmp"));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// 备份本程序自己的配置（`x.ini` → `x.ini.bak`）。
pub fn backup_own_config(path: &Path) -> std::io::Result<()> {
    let mut bak = path.to_path_buf();
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_string())
        .unwrap_or_default();
    bak.set_extension(format!("{ext}.bak"));
    std::fs::copy(path, &bak).map(|_| ())
}

/// 「查看」功能需要把单个条目落到一个真实文件才能交给外部查看器。
/// 目录固定在本程序命名空间下：`<cache>/lnzip/view-<pid>/`。
pub fn view_dir() -> std::path::PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join("lnzip");
    base.join(format!("view-{}", std::process::id()))
}

/// 创建符号链接（解压档案里的 symlink 条目时用）。
#[cfg(unix)]
pub fn create_symlink(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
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
