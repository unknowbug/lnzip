//! 解压前的"覆盖冲突"分析。
//!
//! 规则（对齐 WinRAR）：
//! * **目录 vs 目录** —— 合并，不提问、不报错；
//! * **文件 vs 文件** —— 覆盖方式为「询问」时要问；
//! * **文件 vs 目录 / 目录 vs 文件** —— 是真正的冲突（Linux 不能把目录变成文件），要问，
//!   且"替换"意味着要删掉挡路的那一项。

use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// 档案里是文件，磁盘上是文件
    FileFile,
    /// 档案里是文件，磁盘上是目录（必须删目录才能写）
    FileOverDir,
    /// 档案里是目录，磁盘上是文件（必须删文件才能建目录）
    DirOverFile,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Collision {
    /// 目标里的绝对路径
    pub path: PathBuf,
    pub kind: Kind,
    /// 档案条目名
    pub entry: String,
}

/// 需要用户决定才能继续的冲突（目录同名会被跳过，不算冲突）。
pub fn find(dest: &Path, entries: &[(String, bool)]) -> Vec<Collision> {
    let mut out = Vec::new();
    for (name, is_dir) in entries {
        let rel = name.trim_start_matches('/');
        if rel.is_empty() {
            continue;
        }
        let p = dest.join(rel);
        let Ok(md) = std::fs::symlink_metadata(&p) else {
            continue; // 不存在 → 直接写
        };
        let existing_is_dir = md.is_dir();
        let kind = match (*is_dir, existing_is_dir) {
            (true, true) => continue,          // 目录 vs 目录：合并
            (false, false) => Kind::FileFile,  // 文件 vs 文件：覆盖
            (false, true) => Kind::FileOverDir,
            (true, false) => Kind::DirOverFile,
        };
        out.push(Collision {
            path: p,
            kind,
            entry: name.clone(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp(n: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("lnzip-col-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&p);
        fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn dir_vs_dir_is_not_a_collision() {
        let d = tmp("dirdir");
        fs::create_dir_all(d.join("A269")).unwrap();
        let e = vec![("A269".to_string(), true), ("A269/x.txt".to_string(), false)];
        assert!(find(&d, &e).is_empty(), "目录同名应直接合并");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn file_vs_file_is_collision() {
        let d = tmp("filefile");
        fs::write(d.join("a.txt"), b"old").unwrap();
        let e = vec![("a.txt".to_string(), false)];
        let c = find(&d, &e);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].kind, Kind::FileFile);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn file_over_dir_is_collision() {
        let d = tmp("fileoverdir");
        fs::create_dir_all(d.join("f.txt")).unwrap();
        let e = vec![("f.txt".to_string(), false)];
        let c = find(&d, &e);
        assert_eq!(c[0].kind, Kind::FileOverDir);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn dir_over_file_is_collision() {
        let d = tmp("diroverfile");
        fs::write(d.join("A269"), b"x").unwrap();
        let e = vec![("A269".to_string(), true)];
        let c = find(&d, &e);
        assert_eq!(c[0].kind, Kind::DirOverFile);
        let _ = fs::remove_dir_all(&d);
    }
}
