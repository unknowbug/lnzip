//! 任务结束后的动作决策——**纯函数**。
//!
//! 原来这段逻辑长在 `finish_task` 里（243 行、28 个分支、6 处 `log.contains`），
//! 每遇到一种没见过的工具输出就再加一个 `else if`，且无法测试。现在把
//! 「日志 + 上下文 → 动作」抽出来，调度留在 `finish_task`，决策在这里，
//! 并且用表驱动测试钉死每一条规则。
//!
//! 规则优先级（不要随意调换，顺序本身有语义）：
//! 1. 口令错 → 弹口令框（7z/unrar 把口令错报成退出码 2，只能看日志）
//! 2. `Unsupported Method` → 换 unrar（RAR5 v6 只有它能解）；换太多次就停
//! 3. 目标里条目其实都齐了 → 当成功（7z 会在残留目录上打非致命告警）
//! 4. 拼接 ZIP → 走修复流程
//! 5. 同名冲突/编码 → 分类报告
//! 6. 其它 → 原样报告

use lnzip_core::rarfallback::{classify_failure, FailureKind};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// 内容已完整，按成功处理
    TreatAsOk,
    /// 换成 unrar 再解一次
    SwitchToUnrar,
    /// 自动换后端太多次，停下并给手工命令
    StopRetrying,
    /// 弹口令框
    PromptPassword,
    /// 拼接 ZIP：走修复流程
    ZipFix,
    /// 文件名编码问题（附可疑条目名）
    ReportEncoding(Vec<String>),
    /// 同名冲突（附冲突条目名）
    ReportConflict(Vec<String>),
    /// 其它失败，原样报告
    ReportOther,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Ctx {
    /// 目标里这次要求的条目是否都已存在且大小一致
    pub all_extracted: bool,
    pub is_rar: bool,
    pub unrar_available: bool,
    /// 本次已经在用 unrar（避免 unrar→unrar 循环）
    pub already_unrar: bool,
    /// 已发生的「换后端」重试次数
    pub unsupported_retries: u32,
    /// zipfix 判定为可修复的拼接 ZIP
    pub zip_fixable: bool,
}

/// 自动换后端的最多重试次数
pub const MAX_UNSUPPORTED_RETRIES: u32 = 2;

pub fn looks_like_password(log: &str) -> bool {
    let l = log.to_lowercase();
    l.contains("wrong password")
        || l.contains("incorrect password")
        || l.contains("password is incorrect")
        || l.contains("cannot open encrypted archive")
        || l.contains("enter password")
        || l.contains("crc failed in encrypted")
}

fn looks_like_conflict(log: &str) -> bool {
    log.contains("Is a directory")
        || log.contains("already exists")
        || log.contains("Cannot create")
        || log.contains("Cannot delete output folder")
        || log.contains("Directory not empty")
}

pub fn decide(log: &str, ctx: &Ctx) -> Action {
    if looks_like_password(log) {
        return Action::PromptPassword;
    }
    if log.contains("Unsupported Method") {
        if ctx.unsupported_retries >= MAX_UNSUPPORTED_RETRIES {
            return Action::StopRetrying;
        }
        if ctx.is_rar && ctx.unrar_available && !ctx.already_unrar {
            return Action::SwitchToUnrar;
        }
        return Action::ReportOther;
    }
    if ctx.all_extracted {
        return Action::TreatAsOk;
    }
    if ctx.zip_fixable {
        return Action::ZipFix;
    }
    if looks_like_conflict(log) {
        let (kind, names) = classify_failure(log);
        return match kind {
            FailureKind::Encoding => Action::ReportEncoding(names),
            FailureKind::NameConflict => Action::ReportConflict(names),
            _ => Action::ReportOther,
        };
    }
    Action::ReportOther
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> Ctx {
        Ctx::default()
    }

    #[test]
    fn password_error_prompts() {
        for log in [
            "ERROR: Cannot open encrypted archive. Wrong password?",
            "Incorrect password for A269.jpg",
            "ERROR: Enter password (will not be echoed)",
        ] {
            assert_eq!(decide(log, &ctx()), Action::PromptPassword, "{log}");
        }
    }

    #[test]
    fn unsupported_method_on_rar_switches_backend() {
        let c = Ctx {
            is_rar: true,
            unrar_available: true,
            ..ctx()
        };
        assert_eq!(
            decide("ERROR: Unsupported Method : A269.jpg", &c),
            Action::SwitchToUnrar
        );
    }

    #[test]
    fn unsupported_method_without_unrar_reports() {
        let c = Ctx {
            is_rar: true,
            unrar_available: false,
            ..ctx()
        };
        assert_eq!(decide("ERROR: Unsupported Method : x", &c), Action::ReportOther);
    }

    #[test]
    fn unsupported_method_stops_after_retry_cap() {
        let c = Ctx {
            is_rar: true,
            unrar_available: true,
            unsupported_retries: MAX_UNSUPPORTED_RETRIES,
            ..ctx()
        };
        assert_eq!(decide("ERROR: Unsupported Method : x", &c), Action::StopRetrying);
    }

    #[test]
    fn already_unrar_does_not_loop() {
        let c = Ctx {
            is_rar: true,
            unrar_available: true,
            already_unrar: true,
            ..ctx()
        };
        assert_eq!(decide("ERROR: Unsupported Method : x", &c), Action::ReportOther);
    }

    #[test]
    fn all_entries_present_treated_as_ok() {
        let c = Ctx {
            all_extracted: true,
            ..ctx()
        };
        let log = "ERROR: Cannot create /x/Tower : Is a directory";
        assert_eq!(decide(log, &c), Action::TreatAsOk, "条目齐全时不该弹错误框");
    }

    #[test]
    fn encoding_failure_is_classified_as_encoding() {
        let log = "Cannot create /x/RGSS3_バトラー表示拡張.rb : Is a directory";
        match decide(log, &ctx()) {
            Action::ReportEncoding(names) => assert!(names.iter().any(|n| !n.is_ascii())),
            other => panic!("应判为编码问题，实际 {other:?}"),
        }
    }

    #[test]
    fn name_conflict_is_classified_as_conflict() {
        let log = "ERROR: Cannot delete output folder : errno=39 : Directory not empty : /x/f.txt";
        assert!(matches!(decide(log, &ctx()), Action::ReportConflict(_)));
    }

    #[test]
    fn zip_fixable_goes_to_repair() {
        let c = Ctx {
            zip_fixable: true,
            ..ctx()
        };
        assert_eq!(decide("ERROR: Is not archive", &c), Action::ZipFix);
    }

    #[test]
    fn unknown_failure_reports() {
        assert_eq!(decide("ERROR: something odd happened", &ctx()), Action::ReportOther);
    }

    #[test]
    fn password_takes_priority_over_conflict() {
        let log = "Incorrect password for x\nERROR: Cannot create /x : Is a directory";
        assert_eq!(decide(log, &ctx()), Action::PromptPassword);
    }
}
