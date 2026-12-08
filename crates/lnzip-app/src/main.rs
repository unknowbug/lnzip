//! Lnzip —— WinRAR 界面 1:1 复刻的归档管理器，压缩内核委托系统 7z。
//!
//! 程序本体不含任何压缩算法实现：列举 / 解压 / 压缩 / 测试 / 删除
//! 全部通过 `/usr/bin/7z` 子进程完成，界面为纯自绘 Win32 classic 控件。

mod actions;
mod dialogs;
mod dialogs_add;
mod dialogs_extract;
mod dialogs_misc;
mod dialogs_password;
mod menus;
mod passwords;
mod shell;
mod state;
mod sys;

use std::path::PathBuf;

use lnzip_core::seven::SevenZip;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();

    // 诊断/脚本用：ZIP 拼接分析与修复（无需 GUI）
    //   lnzip --zip-info <档案>
    //   lnzip --zip-repair <档案> [输出路径]
    if let Some(idx) = args.iter().position(|a| a == "--zip-info" || a == "--zip-repair") {
        let path = match args.get(idx + 1) {
            Some(p) => std::path::PathBuf::from(p),
            None => {
                eprintln!("用法: lnzip --zip-info <档案> | lnzip --zip-repair <档案> [输出]");
                std::process::exit(2);
            }
        };
        match lnzip_core::zipfix::analyze(&path) {
            Ok(Some(fix)) => {
                println!("形态: {}", match fix {
                    lnzip_core::zipfix::ZipFix::Prefixed(_) => "ZIP 在末尾（前面有附加数据）",
                    lnzip_core::zipfix::ZipFix::Trailing(_) => "ZIP 在前（尾部有附加数据）",
                });
                println!("附加数据: {}", fix.hint());
                println!("判定: {}", fix.describe());
            }
            Ok(None) => println!("未检测到拼接（按普通档案处理）"),
            Err(e) => {
                eprintln!("分析失败: {e}");
                std::process::exit(1);
            }
        }
        if args[idx] == "--zip-repair" {
            let out = args
                .get(idx + 2)
                .map(std::path::PathBuf::from)
                .unwrap_or_else(|| {
                    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                    path.with_file_name(format!("{stem}.fixed.zip"))
                });
            match lnzip_core::zipfix::repair_to(&path, &out) {
                Ok(Some(_)) => println!("已生成修复副本: {}", out.display()),
                Ok(None) => println!("无需修复"),
                Err(e) => {
                    eprintln!("修复失败: {e}");
                    std::process::exit(1);
                }
            }
        }
        return Ok(());
    }

    // 启动目录 / 启动档案
    let mut start_dir = sys::default_start_dir();
    let mut open: Option<PathBuf> = None;
    // `--extract <档案>` / `-x <档案>`：直接弹解压对话框（供文件管理器右键调用）
    let extract_mode = args.iter().any(|a| a == "--extract" || a == "-x");
    for a in &args {
        let p = PathBuf::from(a);
        if p.is_file() {
            if lnzip_ui::icons::looks_like_archive(a) {
                open = Some(p.clone());
            }
            if let Some(parent) = p.parent() {
                start_dir = parent.to_path_buf();
            }
        } else if p.is_dir() {
            start_dir = p;
        }
    }

    let seven = SevenZip::locate();
    let saved = state::Settings::load(&sys::config_path());
    let inner = [saved.win[0], saved.win[1]];

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(inner)
            .with_min_inner_size([660.0, 420.0])
            .with_decorations(false)
            .with_resizable(true)
            .with_title("Lnzip"),
        centered: true,
        ..Default::default()
    };

    eframe::run_native(
        "Lnzip",
        options,
        Box::new(move |cc| {
            let mut app = state::App::new(cc, seven.clone(), start_dir.clone());
            if let Some(p) = open.clone() {
                if extract_mode {
                    app.open_extract_for(p);
                } else {
                    app.open_archive(p);
                }
            }
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    )
}
