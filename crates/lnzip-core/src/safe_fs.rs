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

/// 「查看」功能要把单个条目落成真实文件才能交给外部查看器。
///
/// 目录放在**系统临时目录**下、按条目 CRC32 命名：`<tmp>/lnzip-<crc32>/`。
/// 理由：
/// * 放 `~/.cache` 会随"点开看几个文件"持续占用用户磁盘，且用户不知道去哪清；
/// * 放 `<tmp>` 由系统（systemd-tmpfiles / 各发行版 tmp 清理）自动回收；
/// * 用 CRC32 命名便于分辨来源；再加「当前系统时间（毫秒）」保证每次查看都是新目录，
///   不会有"静默覆盖上一次文件"的含糊语义。
pub fn view_dir_for(crc32: u32) -> std::path::PathBuf {
    // 目录名带"时间戳（精确到秒）"：同一目录绝不覆盖上一次查看的文件，
    // 避免"重复查看 = 静默覆盖"这种含糊语义，也便于事后按时间分辨。
    std::env::temp_dir().join(format!(
        "lnzip-{:08x}-{}",
        crc32,
        crate::model::local_now_stamp_ms()
    ))
}

/// 兼容旧调用：无 CRC 时按进程号分目录（仍然在系统临时目录下）。
pub fn view_dir() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("lnzip-view-{}", std::process::id()))
}

/// 创建符号链接（解压档案里的 symlink 条目时用）。
#[cfg(unix)]
pub fn create_symlink(target: &Path, at: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(test)]
mod tests {
}
