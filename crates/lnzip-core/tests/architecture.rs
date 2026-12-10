//! 结构闸门：强制"决策只有一个出处"，防止同类 bug 反复出现在别的入口。
//!
//! 事故与教训（1.5.x）：
//! * "解压默认落到哪"曾分散在三个入口各写一份，改一处忘两处 →
//!   现在只允许 `crates/lnzip-app/src/policy.rs` 里的 `default_extract_dest` 计算；
//! * "删除能力"曾散落在多处 → 现在只允许 `safe_fs`，并由 `safety.rs` 静态禁止。
//!
//! 本文件检查的是**结构**，不是行为：它保证"想改行为必须改在唯一那个地方"。

use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR")); // <root>/crates/lnzip-core
    p.pop();
    p.pop();
    p
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("读不到 {rel}: {e}"))
}

fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().and_then(|s| s.to_str()) == Some("target") {
                continue;
            }
            collect_rs(&p, out);
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            out.push(p);
        }
    }
}

fn count(hay: &str, needle: &str) -> usize {
    hay.matches(needle).count()
}

#[test]
fn extract_default_dest_has_a_single_source() {
    let policy = read("crates/lnzip-app/src/policy.rs");
    assert!(
        policy.contains("pub fn default_extract_dest"),
        "唯一出处函数不见了：policy::default_extract_dest"
    );
    // 三个入口的规则都必须在 policy 里出现（新增入口时这里会提醒）
    for rule in ["InAppDialog", "RightClickPanel", "ExtractHere"] {
        assert!(policy.contains(rule), "policy 里缺少入口规则：{rule}");
    }

    let extract = read("crates/lnzip-app/src/dialogs_extract.rs");
    assert!(
        extract.contains("policy::default_extract_dest"),
        "解压对话框必须通过 policy 拿默认目标，不许自己算"
    );
    assert!(
        !extract.contains("file_stem("),
        "解压对话框里不许自己从档案名推导目录（那是 policy 的活）"
    );

    let actions = read("crates/lnzip-app/src/actions.rs");
    assert!(
        actions.contains("policy::default_extract_dest"),
        "「解压到当前文件夹」也必须经 policy，不能直接 self.cwd.clone()"
    );

    // 历史第一条只能在 policy 里被当作默认值使用
    for (name, src) in [
        ("dialogs_extract.rs", extract.as_str()),
        ("actions.rs", actions.as_str()),
    ] {
        assert!(
            !src.contains("extract_history.first()"),
            "{name} 里直接读了历史第一条 —— 默认值决策只允许在 policy.rs"
        );
    }
}

#[test]
fn every_extract_entry_goes_through_policy() {
    // 全仓库里构造 EntryPoint 的位置必须都在调用 policy 的同一文件内
    let app_dir = root().join("crates/lnzip-app/src");
    let mut sites: Vec<(String, usize)> = Vec::new();
    for entry in std::fs::read_dir(&app_dir).unwrap().flatten() {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) != Some("rs") || path.ends_with("policy.rs") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap_or_default();
        // 去掉测试模块
        let code = match src.find("mod tests {") {
            Some(i) => &src[..i],
            None => &src[..],
        };
        let n = count(code, "EntryPoint::");
        if n > 0 {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            assert!(
                code.contains("default_extract_dest"),
                "{name} 构造了 EntryPoint 却没调用 default_extract_dest"
            );
            sites.push((name, n));
        }
    }
    assert!(!sites.is_empty(), "一个入口都没找到，路径算错了？");
}

#[test]
fn destructive_capability_lives_only_in_safe_fs() {
    // safety.rs 已禁止调用；这里额外确认"能力本身"只有一个实现文件
    let core_src = root().join("crates/lnzip-core/src");
    let mut impls: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&core_src).unwrap().flatten() {
        let p = entry.path();
        if p.extension().and_then(|s| s.to_str()) != Some("rs") {
            continue;
        }
        let src = std::fs::read_to_string(&p).unwrap_or_default();
        let code = match src.find("mod tests {") {
            Some(i) => &src[..i],
            None => &src[..],
        };
        if code.contains("pub fn remove_") {
            impls.push(p.file_name().unwrap().to_string_lossy().to_string());
        }
    }
    assert_eq!(
        impls,
        vec!["safe_fs.rs".to_string()],
        "删除类函数只允许定义在 safe_fs.rs，实际出现在：{impls:?}"
    );
}

#[test]
fn dialogs_have_a_single_draw_path() {
    // 对话框栈只能由 shell::draw_dialogs 驱动；别处不许自己 push/pop 画
    let shell = read("crates/lnzip-app/src/shell.rs");
    assert!(shell.contains("fn draw_dialogs"), "draw_dialogs 不见了");
    assert!(
        shell.contains("retain(|d| !matches!(d, Dialog::None))"),
        "空对话框占位清理不能删（它是防「整界面输入失效」的兜底）"
    );
}

/// 铁律：**软件功能必须在程序内部实现，不许拿文件系统当草稿纸**。
///
/// 具体禁止（产品代码，tests/ 与 safe_fs.rs 除外）：
/// * 搬移/复制/改名：`fs::rename` / `fs::copy` / `hard_link` / `symlink`
/// * 任何删除：`remove_file` / `remove_dir` / `remove_dir_all`
/// * 临时目录与暂存目录：`env::temp_dir` / `cache_stage` / `staging` / `stage-`
///
/// 允许的只有"写目标文件本身"：`File::create` / `create_dir_all` / `write_all`。
/// 事故背景：曾用"解到暂存目录再搬上去"变相实现"条目提根"，其中清理逻辑把
/// 用户目标目录 rm -rf 掉（1.1 TB 数据损失）。规则就是由此而来。
#[test]
fn no_filesystem_as_scratchpad() {
    let root = root();
    let mut files = Vec::new();
    collect_rs(&root.join("crates"), &mut files);
    let bans = [
        "fs::rename(",
        "fs::copy(",
        "fs::hard_link(",
        "os::unix::fs::symlink(",
        "remove_file(",
        "remove_dir(",
        "remove_dir_all(",
        "env::temp_dir(",
        "cache_stage",
        "staging_dir",
        "stage-",
    ];
    let allowed_files = [
        "crates/lnzip-core/src/safe_fs.rs",  // 唯一的受控出口（见文件头说明）
    ];
    let mut offenders: Vec<String> = Vec::new();
    for f in &files {
        let rel = f
            .strip_prefix(&root)
            .unwrap_or(f)
            .to_string_lossy()
            .replace('\\', "/");
        if rel.contains("/tests/") || allowed_files.iter().any(|a| rel.ends_with(a)) {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(f) else { continue };
        let test_start = src.find("mod tests {").map(|i| src[..i].matches('\n').count());
        for (ln, line) in src.lines().enumerate() {
            if let Some(t0) = test_start {
                if ln >= t0 {
                    break;
                }
            }
            let code = line.split("//").next().unwrap_or("");
            if code.trim_start().starts_with("///") || code.trim_start().starts_with("//!") {
                continue;
            }
            for ban in bans {
                if code.contains(ban) {
                    offenders.push(format!("{rel}:{}: {}", ln + 1, line.trim()));
                    break;
                }
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "禁止用文件系统操作变相实现功能（搬移/复制/改名/删除/临时目录）：\n{}",
        offenders.join("\n")
    );
}

#[test]
fn view_dir_is_temp_and_timestamped() {
    // 「查看」缓存必须落在系统临时目录，且目录名带 CRC32 + 秒级时间戳（不覆盖上一次）
    let a = lnzip_core::safe_fs::view_dir_for(0x1234_abcd);
    let name = a.file_name().unwrap().to_string_lossy().to_string();
    assert_eq!(a.parent().unwrap(), std::env::temp_dir(), "必须落在系统临时目录");
    let parts: Vec<&str> = name.split('-').collect();
    assert_eq!(parts[0], "lnzip", "前缀必须是 lnzip-（safe_fs::remove_own_temp 认这个前缀）");
    assert_eq!(parts[1], "1234abcd", "CRC32 应为 8 位十六进制");
    assert_eq!(parts[2].len(), 17, "时间戳应为 YYYYmmddHHMMSSmmm（17 位，毫秒）");
    assert!(parts[2].chars().all(|c| c.is_ascii_digit()));

    // 隔几毫秒再看，目录名必须不同（不静默覆盖）
    std::thread::sleep(std::time::Duration::from_millis(5));
    let b = lnzip_core::safe_fs::view_dir_for(0x1234_abcd);
    assert_ne!(a, b, "两次查看不应落到同一个目录");
}
