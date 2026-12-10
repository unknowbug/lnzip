//! 进程内解压（libarchive），替换原先"7z 子进程 + 暂存 + 搬移"的写法。
//!
//! 关键差别：
//! * 条目**路径由我们改写**（提根＝字符串操作），所以不需要暂存目录、不需要搬移；
//! * 冲突**逐条目**决定（替换/跳过/自动重命名），不会出现"7z 自己顶掉文件"；
//! * 全程只用 `std::fs` 写目标路径：**不创建暂存目录、不删除任何东西**；
//! * 条目路径带 `..`、或以 `/` 开头的一律跳过（防 zip-slip）。

use crate::la;
use crate::safe_fs::Existing;
use std::path::{Path, PathBuf};

/// 解压错误：区分"这条路不支持"与"真的失败"。
#[derive(Debug, Clone)]
pub enum Error {
    /// libarchive 不支持（加密 7z / 加密头 / 分卷…）→ 上层换 7z/unrar 后端
    Unsupported(String),
    /// 真失败
    Failed(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unsupported(m) | Error::Failed(m) => write!(f, "{m}"),
        }
    }
}

/// libarchive 的"能力不足"类错误（换后端即可解决）
fn classify(msg: &str) -> Error {
    let l = msg.to_lowercase();
    let unsupported = l.contains("not supported")
        || l.contains("unsupported")
        || l.contains("truncated input file")
        || l.contains("encrypted");
    if unsupported {
        Error::Unsupported(msg.to_string())
    } else {
        Error::Failed(msg.to_string())
    }
}

pub struct Plan<'a> {
    pub archive: &'a Path,
    pub dest: &'a Path,
    /// 选中条目（空＝整档）；目录可带结尾 `/`
    pub selection: &'a [String],
    pub password: Option<&'a str>,
    pub existing: Existing,
}

#[derive(Debug, Default, Clone)]
pub struct Report {
    pub files: u64,
    pub dirs: u64,
    pub skipped: u64,
    pub bytes: u64,
    /// 提根时被削掉的前缀（空串表示未提根）
    pub anchor: String,
}

/// 档案条目（含大小），用于估算进度与冲突预判。
pub struct Entry {
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
}

pub fn entries(archive: &Path) -> Result<Vec<Entry>, String> {
    let list = la::list(archive)?;
    Ok(list
        .into_iter()
        .map(|e| Entry {
            path: e.path,
            is_dir: e.is_dir,
            size: e.size,
        })
        .collect())
}

/// 选中条目是否包含该档案条目（目录按前缀匹配）
fn selected(name: &str, selection: &[String]) -> bool {
    if selection.is_empty() {
        return true;
    }
    let n = name.trim_end_matches('/');
    selection.iter().any(|sel| {
        let s = sel.trim_end_matches('/');
        n == s || n.starts_with(&format!("{s}/"))
    })
}

/// 防 zip-slip：拒绝绝对路径与 `..` 片段
fn safe_rel(rel: &str) -> Option<&str> {
    if rel.is_empty() || rel.starts_with('/') || rel.contains('\0') {
        return None;
    }
    if rel.split('/').any(|c| c == ".." || c == ".") {
        return None;
    }
    Some(rel)
}

fn unique_name(p: &Path) -> PathBuf {
    let parent = p.parent().unwrap_or(Path::new(""));
    let stem = p
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = p.extension().map(|s| s.to_string_lossy().to_string());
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

/// 真正解压。`progress` 收到累计字节数。
pub fn extract(p: &Plan, progress: impl FnMut(u64)) -> Result<Report, Error> {
    let anchor = crate::selection::anchor(p.selection);
    let mut rep = Report {
        anchor: anchor.clone(),
        ..Default::default()
    };
    let dest = p.dest.to_path_buf();
    let _ = std::fs::create_dir_all(&dest);

    let stats = la::extract(
        p.archive,
        p.password,
        |name, is_dir| {
            if !selected(name, p.selection) {
                return la::Action::Skip;
            }
            let rel = crate::selection::strip(name, &anchor);
            let Some(rel) = safe_rel(rel) else {
                return la::Action::Skip;
            };
            let target = dest.join(rel);
            // 冲突处理：目录允许合并（create_dir_all 幂等），文件按策略
            if target.exists() && !is_dir {
                match p.existing {
                    Existing::Replace => {}
                    Existing::Skip => return la::Action::Skip,
                    Existing::Rename => return la::Action::Write(unique_name(&target)),
                }
            }
            la::Action::Write(target)
        },
        progress,
    )
    .map_err(|e| classify(&e))?;

    rep.files = stats.files;
    rep.dirs = stats.dirs;
    rep.skipped = stats.skipped;
    rep.bytes = stats.bytes;
    Ok(rep)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir() -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "lnzip-ip-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn make_zip(dir: &Path, files: &[(&str, &[u8])]) -> Option<PathBuf> {
        let src = dir.join("src");
        for (name, data) in files {
            let p = src.join(name);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, data).unwrap();
        }
        let zip = dir.join("a.zip");
        let ok = std::process::Command::new("7z")
            .current_dir(&src)
            .args(["a", "-tzip"])
            .arg(&zip)
            .args(files.iter().map(|(n, _)| *n))
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        ok.then_some(zip)
    }

    #[test]
    fn extracts_selection_with_stripped_prefix() {
        let dir = tmpdir();
        let Some(zip) = make_zip(
            &dir,
            &[("A277/ポクと痴女/y.txt", b"top"), ("A277/ポクと痴女/近所編/x.txt", b"deep")],
        ) else {
            return;
        };
        let dest = dir.join("out");
        let sel = vec!["A277/ポクと痴女/".to_string()];
        let rep = extract(
            &Plan {
                archive: &zip,
                dest: &dest,
                selection: &sel,
                password: None,
                existing: Existing::Replace,
            },
            |_| {},
        )
        .unwrap();
        assert_eq!(rep.anchor, "A277");
        assert!(dest.join("ポクと痴女/y.txt").is_file(), "应提根到目标");
        assert!(dest.join("ポクと痴女/近所編/x.txt").is_file());
        assert!(!dest.join("A277").exists(), "不能残留 A277 目录");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn skip_keeps_existing_file_and_still_extracts_new_ones() {
        let dir = tmpdir();
        let Some(zip) = make_zip(&dir, &[("d/y.txt", b"new"), ("d/z.txt", b"zz")]) else {
            return;
        };
        let dest = dir.join("out");
        std::fs::create_dir_all(dest.join("d")).unwrap();
        std::fs::write(dest.join("d/y.txt"), b"old").unwrap();
        extract(
            &Plan {
                archive: &zip,
                dest: &dest,
                selection: &[],
                password: None,
                existing: Existing::Skip,
            },
            |_| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(dest.join("d/y.txt")).unwrap(), b"old");
        assert!(dest.join("d/z.txt").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_creates_numbered_copy() {
        let dir = tmpdir();
        let Some(zip) = make_zip(&dir, &[("d/y.txt", b"new")]) else {
            return;
        };
        let dest = dir.join("out");
        std::fs::create_dir_all(dest.join("d")).unwrap();
        std::fs::write(dest.join("d/y.txt"), b"old").unwrap();
        extract(
            &Plan {
                archive: &zip,
                dest: &dest,
                selection: &[],
                password: None,
                existing: Existing::Rename,
            },
            |_| {},
        )
        .unwrap();
        assert_eq!(std::fs::read(dest.join("d/y.txt")).unwrap(), b"old");
        assert!(dest.join("d/y (2).txt").is_file());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
