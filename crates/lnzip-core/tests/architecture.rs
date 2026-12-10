//! 结构闸门：强制"决策只有一个出处"，防止同类 bug 反复出现在别的入口。
//!
//! 事故与教训（1.5.x）：
//! * "解压默认落到哪"曾分散在三个入口各写一份，改一处忘两处 →
//!   现在只允许 `crates/lnzip-app/src/policy.rs` 里的 `default_extract_dest` 计算；
//! * "删除能力"曾散落在多处 → 现在只允许 `safe_fs`，并由 `safety.rs` 静态禁止。
//!
//! 本文件检查的是**结构**，不是行为：它保证"想改行为必须改在唯一那个地方"。

use std::path::PathBuf;

fn root() -> PathBuf {
    let mut p = PathBuf::from(env!("CARGO_MANIFEST_DIR")); // <root>/crates/lnzip-core
    p.pop();
    p.pop();
    p
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("读不到 {rel}: {e}"))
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
