//! 解压前的路径冲突预检。
//!
//! 目的：**动手写盘之前**就知道会不会撞车。7-Zip 遇到「要写文件、但同名已是目录」
//! 这类冲突是逐条目报错的，结果就是目标目录里堆一堆残骸（用户实测过
//! `A269/A269/A269/TowerC…` 这种）。这类冲突覆盖策略救不了，只能提前拒绝。

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    /// 冲突的绝对路径
    pub path: PathBuf,
    /// true = 要写文件但同名是目录；false = 要建目录但同名是文件
    pub want_file_found_dir: bool,
    /// 触发冲突的档案条目名
    pub entry: String,
}

/// `entries`: (条目名, 是否目录)，按档案里的存储路径给出。
/// 只检查**已存在**的部分：不存在的层级不可能冲突。
pub fn find_conflict(dest: &Path, entries: &[(String, bool)]) -> Option<Conflict> {
    for (name, is_dir) in entries {
        let rel = name.trim_start_matches('/');
        if rel.is_empty() {
            continue;
        }
        let comps: Vec<&str> = rel.split('/').filter(|c| !c.is_empty()).collect();
        if comps.is_empty() {
            continue;
        }
        let mut cur = dest.to_path_buf();
        for (i, c) in comps.iter().enumerate() {
            cur.push(c);
            let last = i + 1 == comps.len();
            let Ok(md) = std::fs::symlink_metadata(&cur) else {
                break; // 这一级还不存在，后面更不会冲突
            };
            let existing_is_dir = md.is_dir();
            let need_dir = !(last && !*is_dir);
            if need_dir && !existing_is_dir {
                return Some(Conflict {
                    path: cur,
                    want_file_found_dir: false,
                    entry: name.clone(),
                });
            }
            if !need_dir && existing_is_dir {
                return Some(Conflict {
                    path: cur,
                    want_file_found_dir: true,
                    entry: name.clone(),
                });
            }
        }
    }
    None
}

/// 冲突时挑一个干净的目标目录：`X` 不行就试 `X_1`、`X_2`…（最多 `max_tries` 次）。
/// 全部都不行则返回 None（调用方据此报错）。
pub fn pick_free_dest(dest: &Path, entries: &[(String, bool)], max_tries: u32) -> Option<PathBuf> {
    if find_conflict(dest, entries).is_none() {
        return Some(dest.to_path_buf());
    }
    for n in 1..=max_tries {
        let alt = PathBuf::from(format!("{}_{}", dest.display(), n));
        if find_conflict(&alt, entries).is_none() {
            return Some(alt);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lnzip-pc-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn clean_dest_has_no_conflict() {
        let d = tmp("clean");
        let e = vec![
            ("A269/b.txt".to_string(), false),
            ("A269/Tower/a.txt".to_string(), false),
            ("A269/Tower".to_string(), true),
        ];
        assert_eq!(find_conflict(&d, &e), None);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn file_where_dir_needed() {
        let d = tmp("file-blocks-dir");
        fs::write(d.join("A269"), b"x").unwrap(); // 同名文件挡住目录
        let e = vec![("A269/Tower/a.txt".to_string(), false)];
        let c = find_conflict(&d, &e).expect("应检出冲突");
        assert_eq!(c.path, d.join("A269"));
        assert!(!c.want_file_found_dir);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn dir_where_file_needed() {
        let d = tmp("dir-blocks-file");
        fs::create_dir_all(d.join("a.txt")).unwrap(); // 同名目录挡住文件
        let e = vec![("a.txt".to_string(), false)];
        let c = find_conflict(&d, &e).expect("应检出冲突");
        assert_eq!(c.path, d.join("a.txt"));
        assert!(c.want_file_found_dir);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn existing_dir_is_fine() {
        let d = tmp("dir-ok");
        fs::create_dir_all(d.join("A269")).unwrap();
        let e = vec![("A269/b.txt".to_string(), false), ("A269".to_string(), true)];
        assert_eq!(find_conflict(&d, &e), None);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn picks_free_dest_on_conflict() {
        let d = tmp("pickfree");
        // 目标里存在同名文件，挡住目录 → 应改用 X_1
        fs::write(d.join("A269"), b"x").unwrap();
        let e = vec![("A269/a.txt".to_string(), false)];
        let picked = pick_free_dest(&d, &e, 5).expect("应能找到替代目录");
        assert_eq!(picked, PathBuf::from(format!("{}_{}", d.display(), 1)));

        // 干净目录直接用自己
        let clean = tmp("pickfree2");
        assert_eq!(pick_free_dest(&clean, &e, 5).unwrap(), clean);

        // 连 X_1 也被占住时就跳到 X_2
        fs::create_dir_all(format!("{}_{}", d.display(), 1)).ok();
        fs::write(format!("{}/A269", format!("{}_{}", d.display(), 1)), b"x").ok();
        let picked2 = pick_free_dest(&d, &e, 5).expect("应继续找");
        assert!(picked2.ends_with(format!("{}_{}", d.file_name().unwrap().to_string_lossy(), 2)));

        let _ = fs::remove_dir_all(&d);
        let _ = fs::remove_dir_all(&clean);
        let _ = fs::remove_dir_all(format!("{}_{}", d.display(), 1));
    }
}
