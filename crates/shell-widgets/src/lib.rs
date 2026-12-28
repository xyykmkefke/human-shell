//! shell-widgets — OSR 覆盖层组件逻辑（总书 2.3）：
//! 自研页内查找栏（Find-in-Page）与 `<select>` 下拉浮层状态机。

use shell_tiling::Rect;

// ---------------------------------------------------------------------------
// 自研页内查找栏（Find-in-Page）
// ---------------------------------------------------------------------------

/// 页内查找状态：匹配区间用字符下标 `(start, end)` 表示（`end` 不含）。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FindState {
    pub query: String,
    pub matches: Vec<(usize, usize)>,
    pub current: usize,
}

impl FindState {
    /// 设置查询词并重新计算匹配（大小写不敏感、不重叠、按字符下标）。
    pub fn set_query(&mut self, text: &str, query: &str) {
        self.query = query.to_string();
        self.matches = find_all(text, query);
        self.current = 0;
    }

    pub fn count(&self) -> usize {
        self.matches.len()
    }

    pub fn current_match(&self) -> Option<(usize, usize)> {
        self.matches.get(self.current).copied()
    }

    /// 下一个匹配（循环回绕）。
    pub fn next(&mut self) -> Option<(usize, usize)> {
        if self.matches.is_empty() {
            return None;
        }
        self.current = (self.current + 1) % self.matches.len();
        self.current_match()
    }

    /// 上一个匹配（循环回绕）。
    pub fn prev(&mut self) -> Option<(usize, usize)> {
        if self.matches.is_empty() {
            return None;
        }
        self.current = (self.current + self.matches.len() - 1) % self.matches.len();
        self.current_match()
    }

    /// 状态栏文本：`3/12`（无匹配时 `0/0`）。
    pub fn indicator(&self) -> String {
        if self.matches.is_empty() {
            "0/0".to_string()
        } else {
            format!("{}/{}", self.current + 1, self.matches.len())
        }
    }
}

/// 在 `text` 中查找 `query` 的所有不重叠匹配（大小写不敏感，返回字符下标区间）。
pub fn find_all(text: &str, query: &str) -> Vec<(usize, usize)> {
    if query.is_empty() {
        return Vec::new();
    }
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = query.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect();
    let hay_lower: Vec<char> = hay.iter().map(|c| c.to_lowercase().next().unwrap_or(*c)).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + needle.len() <= hay_lower.len() {
        if hay_lower[i..i + needle.len()] == needle[..] {
            out.push((i, i + needle.len()));
            i += needle.len();
        } else {
            i += 1;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// `<select>` 下拉浮层
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub label: String,
    pub value: String,
    pub disabled: bool,
}

/// `<select>` 浮层状态：锚点为 `EmbedderControl::SelectElement` 的屏幕矩形。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SelectPopup {
    pub open: bool,
    pub anchor: Rect,
    pub options: Vec<SelectOption>,
    pub selected: usize,
    pub highlighted: usize,
}

impl SelectPopup {
    pub fn open(anchor: Rect, options: Vec<SelectOption>, selected: usize) -> Self {
        let highlighted = selected.min(options.len().saturating_sub(1));
        Self {
            open: true,
            anchor,
            options,
            selected: highlighted,
            highlighted,
        }
    }

    /// 上下移动高亮项（跳过 disabled，循环回绕）。
    pub fn move_highlight(&mut self, delta: i32) {
        let n = self.options.len();
        if n == 0 {
            return;
        }
        let mut idx = self.highlighted as i32;
        for _ in 0..n {
            idx = (idx + delta).rem_euclid(n as i32);
            if !self.options[idx as usize].disabled {
                self.highlighted = idx as usize;
                return;
            }
        }
    }

    /// 确认当前高亮项：关闭浮层并返回选中下标。
    pub fn confirm(&mut self) -> Option<usize> {
        if !self.open {
            return None;
        }
        let idx = self.highlighted;
        if self.options.get(idx).map(|o| o.disabled).unwrap_or(true) {
            return None;
        }
        self.selected = idx;
        self.open = false;
        Some(idx)
    }

    /// 取消：关闭浮层，保持原选中项。
    pub fn cancel(&mut self) {
        self.open = false;
        self.highlighted = self.selected;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_in_page_next_prev_wrap() {
        let text = "Servo 渲染管线与 servo 内核；SERVO 浏览器";
        let mut f = FindState::default();
        f.set_query(text, "servo");
        assert_eq!(f.count(), 3);
        assert_eq!(f.indicator(), "1/3");
        assert_eq!(f.current_match(), Some((0, 5)));
        assert_eq!(f.next(), Some((12, 17)));
        assert_eq!(f.next(), Some((21, 26)));
        assert_eq!(f.next(), Some((0, 5))); // 回绕
        assert_eq!(f.prev(), Some((21, 26)));
        // 中文查询
        f.set_query(text, "渲染管线");
        assert_eq!(f.count(), 1);
        assert_eq!(f.current_match(), Some((6, 10)));
        // 无匹配
        f.set_query(text, "不存在");
        assert_eq!(f.count(), 0);
        assert_eq!(f.indicator(), "0/0");
        assert_eq!(f.next(), None);
    }

    #[test]
    fn select_popup_navigation() {
        let opts = vec![
            SelectOption { label: "A".into(), value: "a".into(), disabled: false },
            SelectOption { label: "B".into(), value: "b".into(), disabled: true },
            SelectOption { label: "C".into(), value: "c".into(), disabled: false },
        ];
        let mut p = SelectPopup::open(Rect::new(10.0, 20.0, 200.0, 24.0), opts, 0);
        assert!(p.open);
        p.move_highlight(1); // 跳过 disabled 的 B
        assert_eq!(p.highlighted, 2);
        p.move_highlight(1); // 回绕到 A
        assert_eq!(p.highlighted, 0);
        p.move_highlight(-1); // 反向跳过 B 到 C
        assert_eq!(p.highlighted, 2);
        assert_eq!(p.confirm(), Some(2));
        assert!(!p.open);
        assert_eq!(p.selected, 2);
        // 取消保持原选中项
        let mut p2 = SelectPopup::open(Rect::new(0.0, 0.0, 10.0, 10.0), vec![
            SelectOption { label: "X".into(), value: "x".into(), disabled: false },
            SelectOption { label: "Y".into(), value: "y".into(), disabled: false },
        ], 0);
        p2.move_highlight(1);
        p2.cancel();
        assert!(!p2.open);
        assert_eq!(p2.selected, 0);
        assert_eq!(p2.highlighted, 0);
    }
}
