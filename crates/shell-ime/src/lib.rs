//! shell-ime — 系统原生 CJK 输入法桥接状态机（总书 2.3）。
//!
//! 桥接 Servo 0.9 的 `InputEvent::Ime(ImeEvent)`（`Composition(CompositionEvent)` / `Commit` / `Dismissed`）
//! 与 `InputMethodControl` 光标区域回调；宿主层补充 Linux X11 下 `isComposing` 状态追踪与 dead-key 兼容兜底；
//! 候选框坐标由 `InputMethodControl::position()`（Device px）经三段式变换得到 Screen px（零偏移）。

use shell_tiling::{PaneTransform, Rect};

/// 与 Servo `ImeEvent` 对齐的宿主侧输入法事件。
#[derive(Clone, Debug, PartialEq)]
pub enum ImeEvent {
    /// 预编辑（对应 `ImeEvent::Composition(CompositionEvent { state, data })`）。
    Preedit {
        text: String,
        cursor: Option<(usize, usize)>,
    },
    /// 提交（对应 `ImeEvent::Commit(String)`）。
    Commit(String),
    /// 取消（对应 `ImeEvent::Dismissed`）。
    Dismissed,
}

/// 输入法状态（`isComposing` 等）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ImeState {
    pub composing: bool,
    pub preedit: String,
    pub cursor: Option<(usize, usize)>,
    pub dead_key: Option<char>,
}

/// 输入法桥接状态机。
#[derive(Clone, Debug, Default)]
pub struct ImeBridge {
    state: ImeState,
}

impl ImeBridge {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn state(&self) -> &ImeState {
        &self.state
    }

    pub fn is_composing(&self) -> bool {
        self.state.composing
    }

    /// 处理一个宿主侧 IME 事件，返回需要转发给 Servo 的事件（dead-key 组合后的 `Commit`）。
    pub fn handle(&mut self, event: ImeEvent) -> Option<ImeEvent> {
        match event {
            ImeEvent::Preedit { text, cursor } => {
                self.state.composing = true;
                self.state.preedit = text;
                self.state.cursor = cursor;
                Some(ImeEvent::Preedit {
                    text: self.state.preedit.clone(),
                    cursor,
                })
            }
            ImeEvent::Commit(text) => {
                self.state.composing = false;
                self.state.preedit.clear();
                self.state.cursor = None;
                let text = if let Some(dead) = self.state.dead_key.take() {
                    combine_dead_key(dead, &text)
                } else {
                    text
                };
                Some(ImeEvent::Commit(text))
            }
            ImeEvent::Dismissed => {
                self.state.composing = false;
                self.state.preedit.clear();
                self.state.cursor = None;
                Some(ImeEvent::Dismissed)
            }
        }
    }

    /// X11 dead-key 兼容：记录一个 dead key（等待下一次 `Commit` 组合）。
    pub fn on_dead_key(&mut self, dead: char) {
        self.state.dead_key = Some(dead);
    }

    /// 候选框屏幕坐标：`cursor_area_device` 来自 `InputMethodControl::position()`（Device px）。
    pub fn candidate_rect(&self, cursor_area_device: Rect, transform: &PaneTransform) -> Rect {
        transform.device_rect_to_screen(cursor_area_device)
    }
}

/// dead key + 基础字符 → 组合字符（X11 dead-key 兼容兜底）。
pub fn combine_dead_key(dead: char, base: &str) -> String {
    let mut chars = base.chars();
    let Some(first) = chars.next() else {
        return dead.to_string();
    };
    if chars.next().is_some() {
        // 多字符提交不组合，原样返回（dead key 丢弃）
        return base.to_string();
    }
    match combine_char(dead, first) {
        Some(c) => c.to_string(),
        None => format!("{dead}{first}"),
    }
}

fn combine_char(dead: char, base: char) -> Option<char> {
    let lower = base.to_ascii_lowercase();
    let upper = base.is_ascii_uppercase();
    let mapped = match (dead, lower) {
        // acute ´
        ('\u{00B4}', 'a') => 'á',
        ('\u{00B4}', 'e') => 'é',
        ('\u{00B4}', 'i') => 'í',
        ('\u{00B4}', 'o') => 'ó',
        ('\u{00B4}', 'u') => 'ú',
        ('\u{00B4}', 'y') => 'ý',
        // grave `
        ('`', 'a') => 'à',
        ('`', 'e') => 'è',
        ('`', 'i') => 'ì',
        ('`', 'o') => 'ò',
        ('`', 'u') => 'ù',
        // circumflex ^
        ('^', 'a') => 'â',
        ('^', 'e') => 'ê',
        ('^', 'i') => 'î',
        ('^', 'o') => 'ô',
        ('^', 'u') => 'û',
        // tilde ~
        ('~', 'a') => 'ã',
        ('~', 'n') => 'ñ',
        ('~', 'o') => 'õ',
        // diaeresis ¨
        ('\u{00A8}', 'a') => 'ä',
        ('\u{00A8}', 'e') => 'ë',
        ('\u{00A8}', 'i') => 'ï',
        ('\u{00A8}', 'o') => 'ö',
        ('\u{00A8}', 'u') => 'ü',
        // cedilla ¸
        ('\u{00B8}', 'c') => 'ç',
        _ => return None,
    };
    if upper {
        Some(mapped.to_uppercase().next().unwrap_or(mapped))
    } else {
        Some(mapped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preedit_commit_dismissed() {
        let mut ime = ImeBridge::new();
        assert!(!ime.is_composing());
        let ev = ime.handle(ImeEvent::Preedit {
            text: "nihao".into(),
            cursor: Some((5, 5)),
        });
        assert_eq!(
            ev,
            Some(ImeEvent::Preedit {
                text: "nihao".into(),
                cursor: Some((5, 5))
            })
        );
        assert!(ime.is_composing());
        assert_eq!(ime.state().preedit, "nihao");
        // 提交：结束 composing，清空预编辑
        let ev = ime.handle(ImeEvent::Commit("你好".into()));
        assert_eq!(ev, Some(ImeEvent::Commit("你好".into())));
        assert!(!ime.is_composing());
        assert!(ime.state().preedit.is_empty());
        // 取消
        ime.handle(ImeEvent::Preedit {
            text: "ni".into(),
            cursor: None,
        });
        let ev = ime.handle(ImeEvent::Dismissed);
        assert_eq!(ev, Some(ImeEvent::Dismissed));
        assert!(!ime.is_composing());
        assert!(ime.state().preedit.is_empty());
    }

    #[test]
    fn dead_key_compat() {
        let mut ime = ImeBridge::new();
        ime.on_dead_key('\u{00B4}');
        assert_eq!(
            ime.handle(ImeEvent::Commit("e".into())),
            Some(ImeEvent::Commit("é".into()))
        );
        ime.on_dead_key('~');
        assert_eq!(
            ime.handle(ImeEvent::Commit("N".into())),
            Some(ImeEvent::Commit("Ñ".into()))
        );
        ime.on_dead_key('^');
        assert_eq!(
            ime.handle(ImeEvent::Commit("x".into())),
            Some(ImeEvent::Commit("^x".into()))
        );
        // dead key 只生效一次
        assert_eq!(
            ime.handle(ImeEvent::Commit("e".into())),
            Some(ImeEvent::Commit("e".into()))
        );
    }

    #[test]
    fn candidate_rect_zero_offset() {
        let t = PaneTransform::new(Rect::new(400.0, 0.0, 800.0, 600.0), 2.0, (1920.0, 0.0), 1.0);
        let ime = ImeBridge::new();
        let r = ime.candidate_rect(Rect::new(100.0, 200.0, 120.0, 24.0), &t);
        assert!((r.x - 2370.0).abs() < 1e-9);
        assert!((r.y - 100.0).abs() < 1e-9);
        assert!((r.w - 60.0).abs() < 1e-9 && (r.h - 12.0).abs() < 1e-9);
    }

    #[test]
    fn candidate_rect_multiple_panes_and_zoom() {
        let cases = [
            (
                Rect::new(0.0, 0.0, 800.0, 600.0),
                1.0,
                (0.0, 0.0),
                1.0,
                Rect::new(10.0, 20.0, 100.0, 20.0),
                Rect::new(10.0, 20.0, 100.0, 20.0),
            ),
            (
                Rect::new(800.0, 0.0, 800.0, 600.0),
                2.0,
                (0.0, 0.0),
                1.25,
                Rect::new(40.0, 60.0, 120.0, 24.0),
                Rect::new(1025.0, 37.5, 75.0, 15.0),
            ),
            (
                Rect::new(0.0, 400.0, 960.0, 540.0),
                1.5,
                (-1280.0, 200.0),
                2.0,
                Rect::new(300.0, 150.0, 60.0, 30.0),
                Rect::new(-880.0, 1200.0, 80.0, 40.0),
            ),
        ];
        for (pane, dpr, origin, scale, cursor, expected) in cases {
            let t = PaneTransform::new(pane, dpr, origin, scale);
            let ime = ImeBridge::new();
            let r = ime.candidate_rect(cursor, &t);
            assert!(
                (r.x - expected.x).abs() < 1e-9
                    && (r.y - expected.y).abs() < 1e-9
                    && (r.w - expected.w).abs() < 1e-9
                    && (r.h - expected.h).abs() < 1e-9,
                "candidate rect {r:?} != {expected:?}"
            );
            // 反向变换回设备像素零偏移
            let back = t.screen_to_device_rect(r);
            assert!(
                (back.x - cursor.x).abs() < 1e-9
                    && (back.y - cursor.y).abs() < 1e-9
                    && (back.w - cursor.w).abs() < 1e-9
                    && (back.h - cursor.h).abs() < 1e-9,
                "roundtrip {back:?} != {cursor:?}"
            );
        }
    }

    #[test]
    fn dead_key_edge_cases() {
        assert_eq!(combine_dead_key('\u{00B4}', ""), "\u{00B4}");
        assert_eq!(combine_dead_key('\u{00B4}', "abc"), "abc");
        assert_eq!(combine_dead_key('~', "q"), "~q");
        assert_eq!(combine_dead_key('\u{00A8}', "O"), "Ö");
        assert_eq!(combine_dead_key('\u{00B8}', "C"), "Ç");
        let mut ime = ImeBridge::new();
        ime.handle(ImeEvent::Preedit {
            text: "e".into(),
            cursor: Some((1, 1)),
        });
        ime.on_dead_key('`');
        assert_eq!(
            ime.handle(ImeEvent::Commit("e".into())),
            Some(ImeEvent::Commit("è".into()))
        );
        assert!(!ime.is_composing());
        assert!(ime.state().dead_key.is_none());
    }

    #[test]
    fn dismissed_keeps_dead_key_and_empty_or_multi_commit() {
        let mut ime = ImeBridge::new();
        ime.on_dead_key('~');
        assert_eq!(ime.handle(ImeEvent::Dismissed), Some(ImeEvent::Dismissed));
        assert!(!ime.is_composing());
        assert_eq!(ime.state().dead_key, Some('~'));
        // Dismissed 后 dead key 仍然待组合
        assert_eq!(
            ime.handle(ImeEvent::Commit("n".into())),
            Some(ImeEvent::Commit("ñ".into()))
        );
        // 空提交：dead key 原样输出
        ime.on_dead_key('\u{00B4}');
        assert_eq!(
            ime.handle(ImeEvent::Commit(String::new())),
            Some(ImeEvent::Commit("\u{00B4}".into()))
        );
        // 多字符提交不组合，dead key 丢弃
        ime.on_dead_key('^');
        assert_eq!(
            ime.handle(ImeEvent::Commit("ab".into())),
            Some(ImeEvent::Commit("ab".into()))
        );
        assert!(ime.state().dead_key.is_none());
        assert_eq!(
            ime.handle(ImeEvent::Commit("e".into())),
            Some(ImeEvent::Commit("e".into()))
        );
    }
}
