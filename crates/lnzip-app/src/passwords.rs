//! 密码管理：会话密码、密码管理器条目、按档案名/掩码自动匹配、混淆持久化。
//!
//! 与 WinRAR 的对应关系：
//! * `session`      ↔ WinRAR「设置密码」(Ctrl+P) 设置的默认口令，对所有操作生效。
//! * `entries`      ↔ WinRAR「密码管理器」里的条目（描述 / 密码 / 用于）。
//! * `candidates()` ↔ 打开加密档案时 WinRAR 的自动试用顺序：会话密码 → 匹配「用于」的条目 → 其余条目。
//!
//! 落盘格式（`~/.config/lnzip/lnzip.ini`，与 WinRAR 存注册表同属轻量混淆，不加密）：
//! ```ini
//! [Passwords]
//! 0=描述\x1f用于\x1f<混淆后的密码>
//! ```

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct PwEntry {
    pub desc: String,
    pub password: String,
    /// 档案名或掩码，多个用 `;` 分隔，例如 `*.7z;secret.zip;/data/*`
    pub used_for: String,
}

impl PwEntry {
    pub fn masks(&self) -> Vec<&str> {
        self.used_for
            .split([';', ','])
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn matches(&self, archive: &Path) -> bool {
        let full = archive.to_string_lossy().to_string();
        let name = archive
            .file_name()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        for m in self.masks() {
            if m.contains('/') {
                if glob_match(m, &full) {
                    return true;
                }
            } else if glob_match(m, &name) {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Debug, Default)]
pub struct PasswordStore {
    pub entries: Vec<PwEntry>,
    /// 本次会话的默认密码（不落盘）
    pub session: Option<String>,
    /// 本次会话用过的口令（最近在前，供输入框下拉，不落盘）
    pub recent: Vec<String>,
    pub path: PathBuf,
}

impl PasswordStore {
    pub fn load(path: &Path) -> Self {
        let mut s = Self { entries: Vec::new(), session: None, recent: Vec::new(), path: path.to_path_buf() };
        let Ok(text) = std::fs::read_to_string(path) else { return s };
        let mut in_pw = false;
        for line in text.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                in_pw = l.eq_ignore_ascii_case("[Passwords]");
                continue;
            }
            if !in_pw || l.is_empty() || !l.contains('=') {
                continue;
            }
            let (_, val) = l.split_once('=').unwrap();
            let parts: Vec<&str> = val.split('\u{1f}').collect();
            if parts.len() < 3 {
                continue;
            }
            let raw_pw = parts[2].trim();
            let pw = deobfuscate(raw_pw);
            // 损坏的混淆串不要静默变成空口令：跳过该行并记一条告警
            if !raw_pw.is_empty() && pw.is_empty() {
                crate::sys::warn_once("密码管理器中有条目口令损坏，已跳过");
                continue;
            }
            s.entries.push(PwEntry {
                desc: sanitize(parts[0]),
                used_for: sanitize(parts[1]),
                password: pw,
            });
        }
        s
    }

    /// 条目视图（供 save 遍历）
    fn entries(&self) -> &[PwEntry] {
        &self.entries
    }

    /// 只覆盖 [Passwords] 段，其它段原样保留。
    ///
    /// 字段分隔符是 `U+001F`，描述/用于里出现的任何控制字符都要清掉，
    /// 否则一条坏数据会把后面所有字段错位（实测会被读成「空口令条目」）。
    pub fn save(&self) {
        let existing = std::fs::read_to_string(&self.path).unwrap_or_default();
        let mut out = String::new();
        let mut skipping = false;
        for line in existing.lines() {
            let t = line.trim();
            if t.starts_with('[') {
                skipping = t.eq_ignore_ascii_case("[Passwords]");
                if !skipping {
                    out.push_str(line);
                    out.push('\n');
                }
                continue;
            }
            if !skipping {
                out.push_str(line);
                out.push('\n');
            }
        }
        out.push_str("[Passwords]\n");
        for (i, e) in self.entries().iter().enumerate() {
            out.push_str(&format!(
                "{i}={}\u{1f}{}\u{1f}{}\n",
                sanitize(&e.desc),
                sanitize(&e.used_for),
                obfuscate(&e.password)
            ));
        }
        crate::sys::write_private(&self.path, &out);
    }

    /// 打开 `archive` 时依次试用的密码候选（去重、保持顺序）。
    ///
    /// 顺序：无密码 → 会话密码 → 「用于」匹配的条目 → 其余条目（auto_try 时）。
    pub fn candidates(&self, archive: &Path, auto_try: bool) -> Vec<String> {
        let _out: Vec<String> = Vec::new();
        let push = |p: &str, out: &mut Vec<String>| {
            if !p.is_empty() && !out.iter().any(|x| x == p) {
                out.push(p.to_string());
            }
        };
        // WinRAR 先试「无密码」：未加密的档案不该因为管理器里有密码而被要求输入口令
        let mut out: Vec<String> = vec![String::new()];
        if let Some(s) = &self.session {
            push(s, &mut out);
        }
        for e in self.entries.iter().filter(|e| e.matches(archive)) {
            push(&e.password, &mut out);
        }
        if auto_try {
            for e in &self.entries {
                push(&e.password, &mut out);
            }
        }
        out
    }

    pub fn add(&mut self, e: PwEntry) {
        self.entries.push(e);
        self.save();
    }

    pub fn update(&mut self, i: usize, e: PwEntry) {
        if i < self.entries.len() {
            self.entries[i] = e;
            self.save();
        }
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.entries.len() {
            self.entries.remove(i);
            self.save();
        }
    }

    pub fn move_up(&mut self, i: usize) {
        if i > 0 && i < self.entries.len() {
            self.entries.swap(i, i - 1);
            self.save();
        }
    }

    pub fn move_down(&mut self, i: usize) {
        if i + 1 < self.entries.len() {
            self.entries.swap(i, i + 1);
            self.save();
        }
    }

    /// 记一次「用过的口令」：进入会话历史（下拉框里可再选），并置为当前口令。
    pub fn remember(&mut self, pw: &str) {
        if pw.is_empty() {
            return;
        }
        self.recent.retain(|p| p != pw);
        self.recent.insert(0, pw.to_string());
        if self.recent.len() > 12 {
            self.recent.truncate(12);
        }
        self.session = Some(pw.to_string());
    }

    /// 掩码显示
    pub fn mask(pw: &str) -> String {
        "●".repeat(pw.chars().count().min(24))
    }
}

/// 简单 glob：`*` 任意串、`?` 单字符，大小写不敏感。
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let t: Vec<char> = text.to_lowercase().chars().collect();
    // 迭代式回溯
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star, mut mark) = (usize::MAX, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = pi;
            mark = ti;
            pi += 1;
        } else if star != usize::MAX {
            pi = star + 1;
            mark += 1;
            ti = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// 去掉会破坏 ini 结构的控制字符与分隔符
pub fn sanitize(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() || c == '\u{1f}' { ' ' } else { c })
        .collect::<String>()
        .trim()
        .to_string()
}

// 轻量混淆（与 WinRAR 存注册表的口令同一量级：防肩窥，不防取证）
const KEY: &[u8] = b"LnzipPw01";

pub fn obfuscate(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(bytes.len() * 2);
    for (i, b) in bytes.iter().enumerate() {
        let k = KEY[i % KEY.len()] ^ (i as u8).wrapping_mul(31);
        out.push_str(&format!("{:02x}", b ^ k));
    }
    out
}

pub fn deobfuscate(s: &str) -> String {
    let hex = s.trim();
    if !hex.len().is_multiple_of(2) {
        return String::new();
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    let cs: Vec<char> = hex.chars().collect();
    for i in (0..cs.len()).step_by(2) {
        let hi = cs[i].to_digit(16);
        let lo = cs[i + 1].to_digit(16);
        match (hi, lo) {
            (Some(h), Some(l)) => bytes.push(((h << 4) | l) as u8),
            _ => return String::new(),
        }
    }
    for (i, b) in bytes.iter_mut().enumerate() {
        let k = KEY[i % KEY.len()] ^ (i as u8).wrapping_mul(31);
        *b ^= k;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

#[cfg(test)]
#[allow(clippy::field_reassign_with_default)]
mod tests {
    use super::*;

    #[test]
    fn obfuscation_roundtrip() {
        for s in ["", "a", "secret", "密码123", "长口令-with-symbols!@#"] {
            assert_eq!(deobfuscate(&obfuscate(s)), s);
        }
    }

    #[test]
    fn glob() {
        assert!(glob_match("*.7z", "a.7z"));
        assert!(glob_match("*.7z", "A.7Z"));
        assert!(!glob_match("*.7z", "a.zip"));
        assert!(glob_match("s?cret.*", "secret.zip"));
        assert!(glob_match("/data/*", "/data/x.7z"));
        assert!(glob_match("*", "anything"));
        assert!(!glob_match("a*b", "ac"));
    }

    #[test]
    fn candidates_order() {
        let mut st = PasswordStore::default();
        st.session = Some("sess".into());
        st.entries.push(PwEntry { desc: "d1".into(), password: "p1".into(), used_for: "*.7z".into() });
        st.entries.push(PwEntry { desc: "d2".into(), password: "p2".into(), used_for: "*.zip".into() });
        let c = st.candidates(Path::new("/tmp/a.7z"), true);
        assert_eq!(c, vec!["".to_string(), "sess".to_string(), "p1".to_string(), "p2".to_string()]);
        let c2 = st.candidates(Path::new("/tmp/a.7z"), false);
        assert_eq!(c2, vec!["".to_string(), "sess".to_string(), "p1".to_string()]);
    }

    #[test]
    fn remember_keeps_order_and_cap() {
        let mut st = PasswordStore::default();
        st.remember("a");
        st.remember("b");
        st.remember("a"); // 复用应提到最前，不重复
        assert_eq!(st.recent, vec!["a".to_string(), "b".to_string()]);
        assert_eq!(st.session.as_deref(), Some("a"));
        for i in 0..20 {
            st.remember(&format!("p{i}"));
        }
        assert_eq!(st.recent.len(), 12, "会话历史上限 12 条");
        assert_eq!(st.recent[0], "p19");
        st.remember(""); // 空口令不入历史
        assert_eq!(st.recent[0], "p19");
    }

    #[test]
    fn entry_matching() {
        let e = PwEntry { desc: String::new(), password: String::new(), used_for: "a.7z; *.zip".into() };
        assert!(e.matches(Path::new("/x/a.7z")));
        assert!(e.matches(Path::new("/x/b.zip")));
        assert!(!e.matches(Path::new("/x/b.rar")));
    }
}
