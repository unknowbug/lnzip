//! lnzip-core —— 归档后端（7z 子进程）与数据模型。

pub mod model;
pub mod seven;
pub mod zipfix;
pub mod collide;
pub mod zipmethod;
pub mod rarfallback;
pub mod extract;
pub mod la;
pub mod safe_fs;
pub mod selection;

pub use model::*;
pub use seven::*;
pub use zipfix::{analyze as zip_analyze, repair_to as zip_repair_to, ZipFix};

/// 库版本号，供「关于」对话框展示。
pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");
