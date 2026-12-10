//! 行为决策的**唯一出处**。
//!
//! 背景：同一个语义（"解压默认落到哪"）原来分散在三个构建入口里，改一处忘两处，
//! 于是同一类 bug 反复出现（右键默认路径、主窗口默认路径、解压到当前文件夹）。
//!
//! 结构约定（由 `crates/lnzip-core/tests/architecture.rs` 强制）：
//!
//! * 任何"默认值/路径/参数"这类决策，都写成这里的纯函数；
//! * 调用点只能**传入场景枚举**（[`EntryPoint`]）拿到结果，不许自己算；
//! * 新增入口＝新增一个枚举变体 → 这里的 `match` 编译不过 → 必须显式决定它的行为。
//!
//! 这样"漏改一处"在编译期就暴露，而不是等用户踩到。

use std::path::{Path, PathBuf};

/// 用户从哪个入口发起。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryPoint {
    /// 主窗口内的解压对话框（用户已经在程序里浏览/选中过）
    InAppDialog,
    /// 右键「Lnzip 解压」/ `--extract`（从文件管理器进来，只针对这一个档案）
    RightClickPanel,
    /// 「解压到当前文件夹」/ `--extract-here`（不弹框）
    ExtractHere,
}

/// 计算默认目标所需的上下文。
pub struct DestCtx<'a> {
    /// 当前打开的档案（未打开时为 None）
    pub archive: Option<&'a Path>,
    /// 未打开档案时，从列表里选中的那个压缩文件
    pub subject: Option<&'a Path>,
    /// 文件浏览器当前目录（右键入口里就是档案所在目录）
    pub cwd: &'a Path,
    /// 解压历史（最新在前）
    pub history: &'a [String],
}

fn stem_of(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| "解压".into())
}

/// 解压默认目标 —— 三个入口各有一条明确规则：
///
/// | 入口 | 规则 |
/// |---|---|
/// | [`EntryPoint::InAppDialog`]（已打开档案） | 档案所在文件夹（"当前文件夹"），不看历史 |
/// | [`EntryPoint::InAppDialog`]（未打开档案，选中的压缩文件） | 历史第一条；无历史 → `cwd/<档案名>` |
/// | [`EntryPoint::RightClickPanel`] | 档案所在目录本身（**不新建以档案名命名的文件夹**），不看历史 |
/// | [`EntryPoint::ExtractHere`] | `cwd` 本身 |
pub fn default_extract_dest(entry: EntryPoint, ctx: &DestCtx) -> PathBuf {
    match entry {
        EntryPoint::InAppDialog => match ctx.archive {
            // 档案管理器里：默认就是档案所在的"当前文件夹"
            Some(a) => a.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| ctx.cwd.to_path_buf()),
            // 文件浏览器里选中一个压缩文件时才参考历史
            None => {
                if let Some(h) = ctx.history.first() {
                    if !h.is_empty() {
                        return PathBuf::from(h);
                    }
                }
                match ctx.subject {
                    Some(sub) => ctx.cwd.join(stem_of(sub)),
                    None => ctx.cwd.to_path_buf(),
                }
            }
        },
        // 右键解压：直接解到档案所在的文件夹，**不再套一层 `<档案名>/`**
        EntryPoint::RightClickPanel => match ctx.archive {
            Some(a) => a.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| ctx.cwd.to_path_buf()),
            None => ctx.cwd.to_path_buf(),
        },
        EntryPoint::ExtractHere => ctx.cwd.to_path_buf(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx<'a>(archive: Option<&'a Path>, cwd: &'a Path, history: &'a [String]) -> DestCtx<'a> {
        DestCtx { archive, subject: None, cwd, history }
    }

    #[test]
    fn in_app_with_open_archive_uses_archive_folder() {
        let hist = vec!["/last/used".to_string()];
        let c = ctx(Some(Path::new("/dl/A277.zip")), Path::new("/dl"), &hist);
        assert_eq!(
            default_extract_dest(EntryPoint::InAppDialog, &c),
            PathBuf::from("/dl"),
            "档案管理器里默认应是档案所在的当前文件夹，不是历史路径"
        );
    }

    #[test]
    fn in_app_without_archive_prefers_history() {
        let hist = vec!["/last/used".to_string()];
        let c = DestCtx {
            archive: None,
            subject: Some(Path::new("/dl/Other.zip")),
            cwd: Path::new("/dl"),
            history: &hist,
        };
        assert_eq!(default_extract_dest(EntryPoint::InAppDialog, &c), PathBuf::from("/last/used"));
    }

    #[test]
    fn in_app_without_history_uses_archive_folder() {
        let c = ctx(Some(Path::new("/arc/My.zip")), Path::new("/arc"), &[]);
        assert_eq!(default_extract_dest(EntryPoint::InAppDialog, &c), PathBuf::from("/arc"));
    }

    #[test]
    fn in_app_without_archive_uses_selected_stem() {
        // 未开档案、在浏览器里选中 /dl/My.zip → 目标 = /dl/My
        let c = DestCtx {
            archive: None,
            subject: Some(Path::new("/dl/My.zip")),
            cwd: Path::new("/dl"),
            history: &[],
        };
        assert_eq!(default_extract_dest(EntryPoint::InAppDialog, &c), PathBuf::from("/dl/My"));
    }

    #[test]
    fn right_click_extracts_into_archive_folder_without_stem() {
        let hist = vec!["/last/used".to_string()];
        let c = ctx(Some(Path::new("/dl/A276.7z")), Path::new("/dl"), &hist);
        let d = default_extract_dest(EntryPoint::RightClickPanel, &c);
        assert_eq!(d, PathBuf::from("/dl"), "右键解压应落在档案所在文件夹本身");
        assert!(!d.ends_with("A276"), "不能再新建以档案名命名的文件夹");
    }

    #[test]
    fn extract_here_is_cwd() {
        let hist = vec!["/last/used".to_string()];
        let c = ctx(Some(Path::new("/arc/My.zip")), Path::new("/arc/sub"), &hist);
        assert_eq!(default_extract_dest(EntryPoint::ExtractHere, &c), PathBuf::from("/arc/sub"));
    }

    /// 每个入口都必须有明确规则：新增变体时这个测试会提醒补上。
    #[test]
    fn every_entry_point_is_covered() {
        let hist = vec!["/h".to_string()];
        let c = ctx(Some(Path::new("/a/x.zip")), Path::new("/a"), &hist);
        for e in [EntryPoint::InAppDialog, EntryPoint::RightClickPanel, EntryPoint::ExtractHere] {
            let d = default_extract_dest(e, &c);
            assert!(!d.as_os_str().is_empty(), "{e:?} 没有给出目标路径");
        }
    }
}
