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
    // `--extract <档案>`：只弹一个小面板「解压路径和选项」（文件管理器右键用）
    // `--extract-here <档案>`：连面板都不弹，直接解压到档案所在目录并显示进度
    let extract_mode = args.iter().any(|a| a == "--extract" || a == "-x");
    let extract_here = args.iter().any(|a| a == "--extract-here");
    for a in &args {
        let p = PathBuf::from(a);
        if p.is_file() {
            // 按内容判定：伪装成 .jpg/.png 的 ZIP 也要能直接打开
            if sys::is_archive_file(&p) {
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

    let compact = extract_mode || extract_here;
    let inner = if compact { [468.0f32, 430.0f32] } else { inner };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(inner)
            .with_min_inner_size(if compact { [420.0, 200.0] } else { [660.0, 420.0] })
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
            // 有记录就还原位置；首次启动则居中到主显示器（别再甩到 X 原点）
            // 位置优先级：
            // ① 上次退出的位置（且那块屏还在）——尊重用户摆放过的地方；
            // ② 否则放到**鼠标指针所在那块屏**的正中（用户要求：鼠标在哪个显示器，
            //    窗口就出现在哪个显示器）；
            // ③ 再不行才退回 X 原点。
            let compact_start = extract_mode || extract_here;
            let monitors = sys::monitor_rects();
            // 紧凑面板与主窗口各记一套位置：右键解压是独立窗口，不该覆盖主窗口的位置
            let (saved_pos, saved_set) = if compact_start {
                (app.settings.pos_compact, app.settings.pos_compact_set)
            } else {
                (app.settings.pos, app.settings.pos_set)
            };
            let (want_w, want_h) = if compact_start {
                (480.0f32, 410.0f32)
            } else {
                (app.settings.win[0], app.settings.win[1])
            };
            // 规则（用户口径）：**窗口跟着鼠标所在这块屏**。
            // 若记住的位置正好也在指针所在的那块屏上，就沿用（记住你在该屏摆的位置）；
            // 否则把窗口居中到指针所在那块屏。
            let ptr = sys::pointer_global();
            let mon_at_ptr = ptr.and_then(|(px, py)| {
                monitors
                    .iter()
                    .find(|(mx, my, mw, mh)| {
                        px >= *mx && px < *mx + *mw && py >= *my && py < *my + *mh
                    })
                    .copied()
            });
            let target_mon = mon_at_ptr.or_else(|| monitors.first().copied());
            let saved_on_target = match (saved_set, target_mon) {
                (true, Some((mx, my, mw, mh))) => {
                    saved_pos[0] >= mx
                        && saved_pos[0] < mx + mw
                        && saved_pos[1] >= my
                        && saved_pos[1] < my + mh
                }
                _ => false,
            };
            let (px, py) = if saved_on_target {
                (saved_pos[0], saved_pos[1])
            } else {
                match target_mon {
                    Some((mx, my, mw, mh)) => (
                        mx + ((mw - want_w) / 2.0).max(0.0),
                        my + ((mh - want_h) / 2.0).max(0.0),
                    ),
                    None => (saved_pos[0], saved_pos[1]),
                }
            };
            app.pending_pos.set(Some((px, py)));
            // 立刻记进设置：这样即使这次是"首次启动自动居中"，
            // 下次也会沿用这个位置，而不是每次都重新算。
            if compact_start {
                app.settings.pos_compact = [px, py];
                app.settings.pos_compact_set = true;
            } else {
                app.settings.pos = [px, py];
                app.settings.pos_set = true;
            }
            app.settings.save(&sys::config_path());
            if extract_mode || extract_here {
                app.compact = true;
                if let Some(p) = open.clone() {
                    if extract_here {
                        // 直接开解压任务：目标=档案所在目录
                        let dest = p
                            .parent()
                            .map(|d| d.to_path_buf())
                            .unwrap_or_else(|| start_dir.clone());
                        let opts = lnzip_core::seven::ExtractOptions::default();
                        app.spawn_extract(p, dest, Vec::new(), opts, true);
                    } else {
                        app.open_extract_for(p);
                    }
                }
            } else if let Some(p) = open.clone() {
                app.open_archive(p);
            }
            Ok(Box::new(app) as Box<dyn eframe::App>)
        }),
    )
}
