//! 端到端：unrar 进度回调必须真的产出百分比（不是永远 0%）。
//! 依赖系统里的 `rar`（造样本）与 `unrar`（解压），缺一个就跳过。

use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn have(cmd: &str) -> bool {
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v {cmd}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[test]
fn unrar_emits_progress() {
    if !have("rar") || !have("unrar") {
        eprintln!("skip: 缺 rar/unrar");
        return;
    }
    let dir = std::env::temp_dir().join(format!("lnzip-rarp-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    // 300MB 随机数据：store 模式，解压仍然要拷贝 300MB，足够观察到中间百分比
    let data = vec![0xA5u8; 300 * 1024 * 1024];
    std::fs::write(dir.join("src/big.bin"), &data).unwrap();
    let arc = dir.join("t.rar");
    let st = Command::new("rar")
        .arg("a")
        .arg("-m0")
        .arg("-idq")
        .arg(&arc)
        .arg("src")
        .current_dir(&dir)
        .status()
        .unwrap();
    assert!(st.success(), "造样本失败");

    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut pcts: Vec<u32> = Vec::new();
    let mut items: Vec<String> = Vec::new();
    let code = lnzip_core::rarfallback::extract(&arc, &out, &[], None, &cancel, |e| match e {
        lnzip_core::Event::Percent(p) => pcts.push(p),
        lnzip_core::Event::Item(i) => items.push(i),
        _ => {}
    })
    .unwrap();
    assert_eq!(code, 0, "解压应成功");
    assert!(pcts.contains(&100), "结束时至少应报 100：{pcts:?}");
    assert!(
        pcts.iter().any(|p| *p > 0 && *p < 100),
        "应观察到中间百分比（不是只有 0 和 100）：{pcts:?}"
    );
    assert!(!items.is_empty(), "应报出当前条目名：{items:?}");
    let _ = std::fs::remove_dir_all(&dir);
}
