//! 只解压「选中的条目」时，把它们提成解压根目录。
//!
//! 用户口径（与 WinRAR 及其它主流压缩软件一致）：在档案里选中若干文件/文件夹后解压，
//! 1) 只解选中的；2) 选中的那一项成为解压目标的**根**——不该再带它在档案里的父级路径。
//!
//! 例：档案里 `src/A200/Deeper/f1.txt` 与 `src/A200/Deeper/Dir/`
//!  - 选中 `f1.txt`     → 解出 `目标/f1.txt`
//!  - 选中 `Dir/`       → 解出 `目标/Dir/…`
//!
//! 7-Zip 本身只保留档案内原始路径，所以实现方式是：先解到暂存目录，
//! 再把「去掉公共父级后的根」搬到目标目录。

use std::path::Path;

/// 选中条目的公共父目录（相对档案根的路径，不含结尾 `/`）
///
/// * 单个条目 → 它的父目录（可能是空串，表示就在档案根下）
/// * 多个条目 → 逐级求公共前缀
pub fn anchor(names: &[String]) -> String {
    if names.is_empty() {
        return String::new();
    }
    let mut common: Option<Vec<&str>> = None;
    for n in names {
        let norm = n.trim_matches('/');
        let mut parts: Vec<&str> = norm.split('/').collect();
        parts.pop(); // 去掉自身名字，只保留父级
        common = Some(match common {
            None => parts,
            Some(prev) => {
                let mut out = Vec::new();
                for (a, b) in prev.iter().zip(parts.iter()) {
                    if a == b {
                        out.push(*a);
                    } else {
                        break;
                    }
                }
                out
            }
        });
    }
    common.unwrap_or_default().join("/")
}

/// 去掉公共父级后的相对路径（即"以选中项为根"时的落地路径）
pub fn strip<'a>(name: &'a str, anchor: &str) -> &'a str {
    let n = name.trim_matches('/');
    if anchor.is_empty() {
        return n;
    }
    let a = anchor.trim_matches('/');
    match n.strip_prefix(a) {
        Some(rest) => rest.trim_start_matches('/'),
        None => n,
    }
}

/// 选中项落地后需要搬动的「根」（去重、只保留最外层）。
pub fn roots(names: &[String], anchor: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let rel = strip(n, anchor);
        if rel.is_empty() {
            continue;
        }
        // 只保留最外层：`Dir/a.txt` 与 `Dir` 同时出现时只搬 `Dir`
        let top = rel.split('/').next().unwrap_or(rel).to_string();
        if !out.contains(&top) {
            out.push(top);
        }
    }
    out
}

/// 把 `src`（文件或目录）搬到 `dst`：目录合并、文件覆盖，**不删除用户数据**。
pub fn move_into(src: &Path, dst: &Path) -> std::io::Result<()> {
    crate::safe_fs::move_into(src, dst)
}

// 说明：本模块**不创建也不清理暂存目录**。提根是「就地解压 + 重命名」，
// 全程不删除任何东西（产品不做删除）。

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchor_of_single_file() {
        assert_eq!(anchor(&["src/A200/Deeper/f1.txt".into()]), "src/A200/Deeper");
        assert_eq!(anchor(&["top.txt".into()]), "");
    }

    #[test]
    fn anchor_of_mixed_selection() {
        let names = vec![
            "src/A200/Deeper/f1.txt".to_string(),
            "src/A200/Deeper/Dir/x.txt".to_string(),
        ];
        assert_eq!(anchor(&names), "src/A200/Deeper");
        let names2 = vec!["src/A/x.txt".to_string(), "src/B/y.txt".to_string()];
        assert_eq!(anchor(&names2), "src");
    }

    #[test]
    fn strip_and_roots() {
        let names = vec![
            "src/A200/Deeper/f1.txt".to_string(),
            "src/A200/Deeper/Dir/x.txt".to_string(),
        ];
        let a = anchor(&names);
        assert_eq!(strip(&names[0], &a), "f1.txt");
        assert_eq!(strip(&names[1], &a), "Dir/x.txt");
        let r = roots(&names, &a);
        assert_eq!(r, vec!["f1.txt".to_string(), "Dir".to_string()]);
    }

    #[test]
    fn roots_keep_outermost_only() {
        let names = vec![
            "p/Dir".to_string(),
            "p/Dir/a.txt".to_string(),
            "p/Dir/sub/b.txt".to_string(),
        ];
        assert_eq!(anchor(&names), "p");
        assert_eq!(roots(&names, "p"), vec!["Dir".to_string()]);
    }

    #[test]
    fn move_merges_directories() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let base = std::env::temp_dir().join(format!("lnzip-mv-{}-{stamp}", std::process::id()));
        // 测试自己的临时目录：直接在 tmp 下，用系统调用清理（这不是产品代码路径）
        #[allow(clippy::disallowed_methods)]
        {
            let _ = &base;
        }
        let src = base.join("src/Dir");
        let dst = base.join("dst/Dir");
        std::fs::create_dir_all(src.join("sub")).unwrap();
        std::fs::create_dir_all(dst.join("keep")).unwrap();
        std::fs::write(src.join("a.txt"), b"a").unwrap();
        std::fs::write(src.join("sub/b.txt"), b"b").unwrap();
        std::fs::write(dst.join("keep/c.txt"), b"c").unwrap();

        move_into(&src, &dst).unwrap();
        assert!(dst.join("a.txt").is_file());
        assert!(dst.join("sub/b.txt").is_file());
        assert!(dst.join("keep/c.txt").is_file(), "目标里原有内容不能被删");
        // 新策略：内容搬走后只留空目录，不做任何删除
        assert!(!src.join("a.txt").exists());
        assert!(!src.join("sub/b.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }
}
