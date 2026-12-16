//! 只解压「选中的条目」时，把它们提成解压根目录。
//!
//! 用户口径（与 WinRAR 及其它主流压缩软件一致）：在档案里选中若干文件/文件夹后解压，
//! 1) 只解选中的；2) 选中的那一项成为解压目标的**根**——不该再带它在档案里的父级路径。
//!
//! 例：档案里 `src/A200/Deeper/f1.txt` 与 `src/A200/Deeper/Dir/`
//!  - 选中 `f1.txt`     → 解出 `目标/f1.txt`
//!  - 选中 `Dir/`       → 解出 `目标/Dir/…`
//!
//! 7-Zip SDK 通过 GetStream 回调把落盘路径交给我们决定，所以实现方式只是
//! 字符串换算：`strip(name, anchor)` 得出「去掉公共父级」后的相对路径，
//! 直接写到目标目录（无暂存、无搬移、无删除）。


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

}
