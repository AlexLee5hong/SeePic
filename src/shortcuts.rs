//! 可自定义的快捷键：解析、格式化、匹配与冲突检测。

use crate::config::Config;
use crate::i18n::K;
use egui::{Key, Modifiers};
use std::fmt;

/// 可重新绑定的动作
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Action {
    Next,
    Prev,
    First,
    Last,
    ToggleView,
    Fullscreen,
    FitCycle,
    Slideshow,
    Shuffle,
    Exif,
    Help,
    Preferences,
    Sidebar,
    QuickCopy,
    QuickMove,
}

pub const ACTIONS: &[Action] = &[
    Action::Next,
    Action::Prev,
    Action::First,
    Action::Last,
    Action::ToggleView,
    Action::Fullscreen,
    Action::FitCycle,
    Action::Slideshow,
    Action::Shuffle,
    Action::Exif,
    Action::Help,
    Action::Preferences,
    Action::Sidebar,
    Action::QuickCopy,
    Action::QuickMove,
];

impl Action {
    /// 写入配置的稳定标识（与界面语言无关）
    pub fn id(self) -> &'static str {
        match self {
            Action::Next => "next_image",
            Action::Prev => "prev_image",
            Action::First => "first_image",
            Action::Last => "last_image",
            Action::ToggleView => "toggle_view",
            Action::Fullscreen => "toggle_fullscreen",
            Action::FitCycle => "cycle_fit",
            Action::Slideshow => "toggle_slideshow",
            Action::Shuffle => "toggle_shuffle",
            Action::Exif => "toggle_exif",
            Action::Help => "toggle_help",
            Action::Preferences => "open_preferences",
            Action::Sidebar => "toggle_sidebar",
            Action::QuickCopy => "quick_copy",
            Action::QuickMove => "quick_move",
        }
    }

    pub fn default_binding(self) -> &'static str {
        match self {
            Action::Next => "Right",
            Action::Prev => "Left",
            Action::First => "Home",
            Action::Last => "End",
            Action::ToggleView => "Enter",
            Action::Fullscreen => "F",
            Action::FitCycle => "Space",
            Action::Slideshow => "0",
            Action::Shuffle => "Ctrl+0",
            Action::Exif => "I",
            Action::Help => "H",
            Action::Preferences => "P",
            Action::Sidebar => "[",
            Action::QuickCopy => "C",
            Action::QuickMove => "M",
        }
    }

    pub fn label_key(self) -> K {
        match self {
            Action::Next => K::ActNext,
            Action::Prev => K::ActPrev,
            Action::First => K::ActFirst,
            Action::Last => K::ActLast,
            Action::ToggleView => K::ActToggleView,
            Action::Fullscreen => K::ActFullscreen,
            Action::FitCycle => K::ActFitCycle,
            Action::Slideshow => K::ActSlideshow,
            Action::Shuffle => K::ActShuffle,
            Action::Exif => K::ActExif,
            Action::Help => K::ActHelp,
            Action::Preferences => K::ActPreferences,
            Action::Sidebar => K::ActSidebar,
            Action::QuickCopy => K::ActQuickCopy,
            Action::QuickMove => K::ActQuickMove,
        }
    }
}

/// 一个按键组合（修饰键 + 普通键）
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub key: Key,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

fn cmd_name() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    }
}

impl Binding {
    pub fn from_event(key: Key, mods: Modifiers) -> Self {
        Self {
            key,
            ctrl: mods.command,
            shift: mods.shift,
            alt: mods.alt,
        }
    }

    /// 解析 "Ctrl+Shift+S" 之类的绑定字符串
    pub fn parse(s: &str) -> Option<Self> {
        let parts: Vec<&str> = s.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
        let (last, mods) = parts.split_last()?;
        let mut binding = Self {
            key: parse_key(last)?,
            ctrl: false,
            shift: false,
            alt: false,
        };
        for &m in mods {
            match m.to_ascii_lowercase().as_str() {
                "ctrl" | "control" | "cmd" | "command" | "super" | "win" => binding.ctrl = true,
                "shift" => binding.shift = true,
                "alt" | "option" | "opt" => binding.alt = true,
                _ => return None,
            }
        }
        Some(binding)
    }

    /// 规范化字符串（用于写入配置）
    pub fn to_config_string(&self) -> String {
        let mut out = String::new();
        if self.ctrl {
            out.push_str("Ctrl+");
        }
        if self.shift {
            out.push_str("Shift+");
        }
        if self.alt {
            out.push_str("Alt+");
        }
        out.push_str(self.key.name());
        out
    }

    /// 界面展示用（箭头等使用符号）
    pub fn display(&self) -> String {
        let mut out = String::new();
        if self.ctrl {
            out.push_str(cmd_name());
            out.push('+');
        }
        if self.shift {
            out.push_str("Shift+");
        }
        if self.alt {
            out.push_str("Alt+");
        }
        out.push_str(key_label(self.key));
        out
    }

    pub fn matches(&self, key: Key, mods: Modifiers) -> bool {
        self.key == key
            && self.ctrl == mods.command
            && self.shift == mods.shift
            && self.alt == mods.alt
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display())
    }
}

fn parse_key(token: &str) -> Option<Key> {
    let t = token.trim();
    if let Some(k) = Key::from_name(t) {
        return Some(k);
    }
    if t.chars().count() == 1 {
        let upper: String = t.to_ascii_uppercase();
        return Key::from_name(&upper);
    }
    // 常见别名
    match t.to_ascii_lowercase().as_str() {
        "esc" => Some(Key::Escape),
        "del" => Some(Key::Delete),
        "return" => Some(Key::Enter),
        "spacebar" | "space" => Some(Key::Space),
        "[" => Some(Key::OpenBracket),
        "]" => Some(Key::CloseBracket),
        _ => None,
    }
}

/// 展示用按键名
pub fn key_label(key: Key) -> &'static str {
    match key {
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::Escape => "Esc",
        Key::Delete => "Del",
        Key::OpenBracket => "[",
        Key::CloseBracket => "]",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Minus => "-",
        Key::Plus => "+",
        Key::Equals => "=",
        Key::Slash => "/",
        Key::Backslash => "\\",
        Key::Semicolon => ";",
        Key::Quote => "'",
        Key::Backtick => "`",
        Key::Colon => ":",
        Key::Pipe => "|",
        Key::Questionmark => "?",
        other => other.name(),
    }
}

/// 快捷键冲突原因
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Conflict {
    /// 与另一个可自定义动作冲突
    Action(Action),
    /// 被固定快捷键占用
    Reserved,
}

/// 取动作当前生效的绑定（配置覆盖优先，否则默认值）
pub fn action_binding(config: &Config, action: Action) -> Binding {
    config
        .shortcuts
        .get(action.id())
        .and_then(|s| Binding::parse(s))
        .unwrap_or_else(|| {
            Binding::parse(action.default_binding()).expect("默认快捷键必须合法")
        })
}

/// 写入自定义绑定；若与默认值相同则删除覆盖项
pub fn set_binding(config: &mut Config, action: Action, binding: &Binding) {
    let is_default = Binding::parse(action.default_binding()).as_ref() == Some(binding);
    if is_default {
        config.shortcuts.remove(action.id());
    } else {
        config
            .shortcuts
            .insert(action.id().to_string(), binding.to_config_string());
    }
}

/// 固定命令占用的快捷键（不可分配给自定义动作）
pub fn is_reserved(b: &Binding) -> bool {
    // 固定导航 / 编辑 / 面板键
    match b.key {
        Key::Escape | Key::Tab | Key::Backspace | Key::Delete | Key::F11 => return true,
        Key::X | Key::R if !b.ctrl && !b.alt && !b.shift => return true,
        Key::Num1 | Key::Num2 | Key::Num3 | Key::Num4 | Key::Num5 | Key::Num6 | Key::Num7
        | Key::Num8 | Key::Num9
            if !b.ctrl && !b.alt && !b.shift =>
        {
            return true
        }
        _ => {}
    }
    // 固定 Ctrl 组合
    if b.ctrl {
        match b.key {
            Key::A | Key::O | Key::D | Key::L | Key::R | Key::S => return true,
            _ => {}
        }
    }
    false
}

/// 检查把 `binding` 分配给 `action` 是否合法
pub fn validate(config: &Config, action: Action, binding: &Binding) -> Result<(), Conflict> {
    if is_reserved(binding) {
        return Err(Conflict::Reserved);
    }
    for &other in ACTIONS {
        if other == action {
            continue;
        }
        if action_binding(config, other) == *binding {
            return Err(Conflict::Action(other));
        }
    }
    Ok(())
}

/// 在事件中查找命中的可自定义动作
pub fn match_action(config: &Config, key: Key, mods: Modifiers) -> Option<Action> {
    ACTIONS
        .iter()
        .copied()
        .find(|&a| action_binding(config, a).matches(key, mods))
}

/// 去掉配置中无法解析、占用固定键或相互冲突的快捷键覆盖项
pub fn sanitize_config(config: &mut Config) {
    // 1. 语法非法、占用固定键、或只是重复写了一遍默认值的覆盖项
    let mut remove: Vec<String> = Vec::new();
    for &action in ACTIONS {
        let Some(raw) = config.shortcuts.get(action.id()) else {
            continue;
        };
        let Some(binding) = Binding::parse(raw) else {
            remove.push(action.id().to_string());
            continue;
        };
        if is_reserved(&binding)
            || Binding::parse(action.default_binding()).as_ref() == Some(&binding)
        {
            remove.push(action.id().to_string());
        }
    }
    for id in remove {
        config.shortcuts.remove(&id);
    }

    // 2. 两个覆盖项写成了同一个键：保留 ACTIONS 中靠前的动作，丢弃后面的
    let mut used: Vec<Binding> = Vec::new();
    for &action in ACTIONS {
        let Some(raw) = config.shortcuts.get(action.id()) else {
            continue;
        };
        let Some(binding) = Binding::parse(raw) else {
            continue;
        };
        if used.contains(&binding) {
            config.shortcuts.remove(action.id());
        } else {
            used.push(binding);
        }
    }

    // 3. 覆盖项抢占了另一个仍在用默认键的动作：移除该覆盖项。
    //    被移除覆盖的动作会回到默认键，可能又与前一个覆盖项冲突，因此循环到稳定。
    loop {
        let mut remove: Option<Action> = None;
        'outer: for &action in ACTIONS {
            let Some(raw) = config.shortcuts.get(action.id()) else {
                continue;
            };
            let Some(binding) = Binding::parse(raw) else {
                continue;
            };
            for &other in ACTIONS {
                if other == action || config.shortcuts.contains_key(other.id()) {
                    continue;
                }
                if Binding::parse(other.default_binding()).as_ref() == Some(&binding) {
                    remove = Some(action);
                    break 'outer;
                }
            }
        }
        match remove {
            Some(action) => {
                config.shortcuts.remove(action.id());
            }
            None => break,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_format_round_trip() {
        for s in ["Right", "Ctrl+0", "Shift+F5", "Ctrl+Shift+S", "[", "Space"] {
            let b = Binding::parse(s).unwrap_or_else(|| panic!("parse {s}"));
            let canonical = b.to_config_string();
            let again = Binding::parse(&canonical).unwrap_or_else(|| panic!("reparse {canonical}"));
            assert_eq!(b, again, "round trip {s}");
        }
        assert!(Binding::parse("Ctrl+NotAKey").is_none());
        assert!(Binding::parse("Bogus+1").is_none());
    }

    #[test]
    fn display_uses_symbols_for_arrows() {
        let b = Binding::parse("Right").unwrap();
        assert_eq!(b.display(), "→");
        let b = Binding::parse("Ctrl+Left").unwrap();
        assert_eq!(b.display(), format!("{}+←", cmd_name()));
    }

    #[test]
    fn defaults_are_all_valid_and_unique() {
        let config = Config::default();
        let mut seen = Vec::new();
        for &action in ACTIONS {
            let b = action_binding(&config, action);
            assert!(!is_reserved(&b), "{action:?} default is reserved");
            assert!(!seen.contains(&b), "duplicate default for {action:?}");
            seen.push(b);
        }
    }

    #[test]
    fn validation_detects_action_conflict_and_reserved_keys() {
        let config = Config::default();
        // N 未被占用；改成另一个动作已有的键会冲突
        let n = Binding::parse("N").unwrap();
        assert_eq!(validate(&config, Action::Next, &n), Ok(()));
        let f = Binding::parse("F").unwrap();
        assert_eq!(
            validate(&config, Action::Next, &f),
            Err(Conflict::Action(Action::Fullscreen))
        );
        // 重新绑定自己当前的键不算冲突
        assert_eq!(validate(&config, Action::Fullscreen, &f), Ok(()));
        // 固定命令占用的键
        for reserved in ["1", "Tab", "Escape", "Delete", "Ctrl+A", "Ctrl+S", "Ctrl+Shift+S", "X", "R", "F11"] {
            let b = Binding::parse(reserved).unwrap();
            assert_eq!(
                validate(&config, Action::Next, &b),
                Err(Conflict::Reserved),
                "{reserved} should be reserved"
            );
        }
        // Ctrl+1 未被固定命令占用
        let ctrl1 = Binding::parse("Ctrl+1").unwrap();
        assert_eq!(validate(&config, Action::Next, &ctrl1), Ok(()));
    }

    #[test]
    fn set_binding_stores_override_and_removes_default() {
        let mut config = Config::default();
        let n = Binding::parse("N").unwrap();
        set_binding(&mut config, Action::Next, &n);
        assert_eq!(config.shortcuts.get("next_image").map(String::as_str), Some("N"));
        assert_eq!(action_binding(&config, Action::Next), n);

        let default = Binding::parse("Right").unwrap();
        set_binding(&mut config, Action::Next, &default);
        assert!(!config.shortcuts.contains_key("next_image"));
        assert_eq!(action_binding(&config, Action::Next), default);
    }

    #[test]
    fn matching_respects_modifiers() {
        let ctrl0 = Binding::parse("Ctrl+0").unwrap();
        assert!(ctrl0.matches(Key::Num0, Modifiers { command: true, ..Default::default() }));
        assert!(!ctrl0.matches(Key::Num0, Modifiers::default()));
        let plain0 = Binding::parse("0").unwrap();
        assert!(plain0.matches(Key::Num0, Modifiers::default()));
        assert!(!plain0.matches(Key::Num0, Modifiers { shift: true, ..Default::default() }));
    }

    #[test]
    fn match_action_finds_rebound_key() {
        let mut config = Config::default();
        set_binding(&mut config, Action::Next, &Binding::parse("N").unwrap());
        assert_eq!(
            match_action(&config, Key::N, Modifiers::default()),
            Some(Action::Next)
        );
        assert_eq!(match_action(&config, Key::ArrowRight, Modifiers::default()), None);
        assert_eq!(
            match_action(&config, Key::Num0, Modifiers { command: true, ..Default::default() }),
            Some(Action::Shuffle)
        );
    }

    #[test]
    fn sanitize_keeps_swap_but_drops_default_stealing_overrides() {
        // 合法交换：先让 Fullscreen 离开 F，再把 Next 改成 F
        let mut swapped = Config::default();
        swapped.shortcuts.insert(Action::Fullscreen.id().into(), "T".into());
        swapped.shortcuts.insert(Action::Next.id().into(), "F".into());
        sanitize_config(&mut swapped);
        assert_eq!(action_binding(&swapped, Action::Fullscreen), Binding::parse("T").unwrap());
        assert_eq!(action_binding(&swapped, Action::Next), Binding::parse("F").unwrap());
        // F 已归 Next 所有：重新校验时 Fullscreen 不能再占用 F，但保留自己的 T 没问题
        assert_eq!(
            validate(&swapped, Action::Fullscreen, &Binding::parse("F").unwrap()),
            Err(Conflict::Action(Action::Next))
        );
        assert_eq!(
            validate(&swapped, Action::Fullscreen, &Binding::parse("T").unwrap()),
            Ok(())
        );

        // 抢占仍在使用的默认键：丢弃覆盖；回退后的默认键又冲突时继续丢弃
        let mut bad = Config::default();
        bad.shortcuts.insert(Action::Prev.id().into(), "Z".into());
        bad.shortcuts.insert(Action::Fullscreen.id().into(), "Z".into()); // 与 Prev 重复
        bad.shortcuts.insert(Action::First.id().into(), "F".into()); // 抢占 Fullscreen 默认键
        bad.shortcuts.insert(Action::Next.id().into(), "Q".into());
        bad.shortcuts.insert(Action::Last.id().into(), "F".into()); // 与 First 重复
        sanitize_config(&mut bad);
        assert!(!bad.shortcuts.contains_key(Action::Fullscreen.id()), "duplicate override dropped");
        assert_eq!(action_binding(&bad, Action::Fullscreen), Binding::parse("F").unwrap());
        assert!(!bad.shortcuts.contains_key(Action::First.id()), "default stealing dropped");
        assert_eq!(action_binding(&bad, Action::First), Binding::parse("Home").unwrap());
        assert_eq!(action_binding(&bad, Action::Prev), Binding::parse("Z").unwrap());
        assert_eq!(action_binding(&bad, Action::Next), Binding::parse("Q").unwrap());
        assert!(!bad.shortcuts.contains_key(Action::Last.id()));
    }

    #[test]
    fn sanitize_reverts_chained_default_conflicts() {
        // Fullscreen 覆盖为 Space 会抢占 FitCycle 的默认键并被丢弃；
        // 回退到 F 后又与 Next 的覆盖 F 冲突，因此 Next 的覆盖也应被丢弃。
        let mut config = Config::default();
        config.shortcuts.insert(Action::Next.id().into(), "F".into());
        config.shortcuts.insert(Action::Fullscreen.id().into(), "Space".into());
        sanitize_config(&mut config);
        assert_eq!(action_binding(&config, Action::Next), Binding::parse("Right").unwrap());
        assert_eq!(action_binding(&config, Action::Fullscreen), Binding::parse("F").unwrap());
        for a in [Action::Next, Action::Fullscreen] {
            assert!(!config.shortcuts.contains_key(a.id()));
        }
        // 清理后的配置不应再有重复绑定
        let mut seen = Vec::new();
        for &a in ACTIONS {
            let b = action_binding(&config, a);
            assert!(!seen.contains(&b), "duplicate binding after sanitize: {a:?} {b:?}");
            seen.push(b);
        }
    }
}
