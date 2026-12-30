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
    pub fn next_match(&mut self) -> Option<(usize, usize)> {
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
    let needle: Vec<char> = query
        .chars()
        .map(|c| c.to_lowercase().next().unwrap_or(c))
        .collect();
    let hay_lower: Vec<char> = hay
        .iter()
        .map(|c| c.to_lowercase().next().unwrap_or(*c))
        .collect();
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

// ---------------------------------------------------------------------------
// 其他 EmbedderControl 覆盖层：ContextMenu / SimpleDialog / ColorPicker / Tooltip / FilePicker
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuItem {
    pub label: String,
    pub enabled: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ContextMenu {
    pub open: bool,
    pub anchor: Rect,
    pub items: Vec<MenuItem>,
    pub highlighted: usize,
}

impl ContextMenu {
    pub fn open(anchor: Rect, items: Vec<MenuItem>) -> Self {
        let highlighted = items.iter().position(|i| i.enabled).unwrap_or(0);
        Self {
            open: true,
            anchor,
            items,
            highlighted,
        }
    }

    /// 上下移动高亮项（跳过 disabled，循环回绕）。
    pub fn move_highlight(&mut self, delta: i32) {
        let n = self.items.len();
        if n == 0 {
            return;
        }
        let mut idx = self.highlighted as i32;
        for _ in 0..n {
            idx = (idx + delta).rem_euclid(n as i32);
            if self.items[idx as usize].enabled {
                self.highlighted = idx as usize;
                return;
            }
        }
    }

    pub fn confirm(&mut self) -> Option<usize> {
        if !self.open {
            return None;
        }
        let idx = self.highlighted;
        if self.items.get(idx).map(|i| !i.enabled).unwrap_or(true) {
            return None;
        }
        self.open = false;
        Some(idx)
    }

    pub fn cancel(&mut self) {
        self.open = false;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DialogResult {
    Accepted,
    Dismissed,
    Text(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SimpleDialog {
    pub open: bool,
    pub kind: DialogKind,
    pub message: String,
    pub input: String,
}

impl SimpleDialog {
    fn new(kind: DialogKind, message: &str, input: &str) -> Self {
        Self {
            open: true,
            kind,
            message: message.to_string(),
            input: input.to_string(),
        }
    }

    pub fn alert(message: &str) -> Self {
        Self::new(DialogKind::Alert, message, "")
    }

    pub fn confirm(message: &str) -> Self {
        Self::new(DialogKind::Confirm, message, "")
    }

    pub fn prompt(message: &str, default_value: &str) -> Self {
        Self::new(DialogKind::Prompt, message, default_value)
    }

    pub fn type_char(&mut self, c: char) {
        if self.kind == DialogKind::Prompt {
            self.input.push(c);
        }
    }

    pub fn backspace(&mut self) {
        if self.kind == DialogKind::Prompt {
            self.input.pop();
        }
    }

    pub fn accept(&mut self) -> Option<DialogResult> {
        if !self.open {
            return None;
        }
        self.open = false;
        Some(match self.kind {
            DialogKind::Alert | DialogKind::Confirm => DialogResult::Accepted,
            DialogKind::Prompt => DialogResult::Text(self.input.clone()),
        })
    }

    pub fn dismiss(&mut self) -> Option<DialogResult> {
        if !self.open {
            return None;
        }
        self.open = false;
        Some(DialogResult::Dismissed)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ColorPicker {
    pub open: bool,
    pub anchor: Rect,
    pub value: String,
    pub original: String,
}

impl ColorPicker {
    pub fn open(anchor: Rect, initial: &str) -> Self {
        let value = normalize_hex(initial).unwrap_or_else(|| "#000000".to_string());
        Self {
            open: true,
            anchor,
            value: value.clone(),
            original: value,
        }
    }

    /// 设置颜色值（仅接受 `#rrggbb`）。
    pub fn set_value(&mut self, value: &str) -> bool {
        match normalize_hex(value) {
            Some(v) => {
                self.value = v;
                true
            }
            None => false,
        }
    }

    pub fn confirm(&mut self) -> Option<String> {
        if !self.open {
            return None;
        }
        self.open = false;
        Some(self.value.clone())
    }

    /// 取消：恢复原值。
    pub fn cancel(&mut self) -> String {
        self.open = false;
        self.value = self.original.clone();
        self.value.clone()
    }
}

fn normalize_hex(raw: &str) -> Option<String> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() == 6 && s.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(format!("#{}", s.to_ascii_lowercase()))
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tooltip {
    pub text: String,
    pub anchor: Rect,
    pub visible: bool,
}

impl Tooltip {
    pub fn show(text: &str, anchor: Rect) -> Self {
        Self {
            text: text.to_string(),
            anchor,
            visible: true,
        }
    }

    pub fn hide(&mut self) {
        self.visible = false;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilePicker {
    pub open: bool,
    pub multiple: bool,
    pub directory: bool,
    pub selected: Vec<String>,
}

impl FilePicker {
    pub fn open(multiple: bool, directory: bool) -> Self {
        Self {
            open: true,
            multiple,
            directory,
            selected: Vec::new(),
        }
    }

    pub fn select(&mut self, path: &str) {
        if !self.multiple {
            self.selected.clear();
        }
        self.selected.push(path.to_string());
    }

    pub fn confirm(&mut self) -> Option<Vec<String>> {
        if !self.open || self.selected.is_empty() {
            return None;
        }
        self.open = false;
        Some(self.selected.clone())
    }

    pub fn cancel(&mut self) {
        self.open = false;
        self.selected.clear();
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
        assert_eq!(f.next_match(), Some((12, 17)));
        assert_eq!(f.next_match(), Some((21, 26)));
        assert_eq!(f.next_match(), Some((0, 5))); // 回绕
        assert_eq!(f.prev(), Some((21, 26)));
        // 中文查询
        f.set_query(text, "渲染管线");
        assert_eq!(f.count(), 1);
        assert_eq!(f.current_match(), Some((6, 10)));
        // 无匹配
        f.set_query(text, "不存在");
        assert_eq!(f.count(), 0);
        assert_eq!(f.indicator(), "0/0");
        assert_eq!(f.next_match(), None);
    }

    #[test]
    fn select_popup_navigation() {
        let opts = vec![
            SelectOption {
                label: "A".into(),
                value: "a".into(),
                disabled: false,
            },
            SelectOption {
                label: "B".into(),
                value: "b".into(),
                disabled: true,
            },
            SelectOption {
                label: "C".into(),
                value: "c".into(),
                disabled: false,
            },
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
        let mut p2 = SelectPopup::open(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            vec![
                SelectOption {
                    label: "X".into(),
                    value: "x".into(),
                    disabled: false,
                },
                SelectOption {
                    label: "Y".into(),
                    value: "y".into(),
                    disabled: false,
                },
            ],
            0,
        );
        p2.move_highlight(1);
        p2.cancel();
        assert!(!p2.open);
        assert_eq!(p2.selected, 0);
        assert_eq!(p2.highlighted, 0);
    }

    #[test]
    fn embedder_controls_state_machines() {
        // ContextMenu：跳过 disabled 并回绕
        let mut menu = ContextMenu::open(
            Rect::new(5.0, 5.0, 120.0, 80.0),
            vec![
                MenuItem {
                    label: "复制".into(),
                    enabled: true,
                },
                MenuItem {
                    label: "粘贴".into(),
                    enabled: false,
                },
                MenuItem {
                    label: "检查".into(),
                    enabled: true,
                },
            ],
        );
        assert_eq!(menu.highlighted, 0);
        menu.move_highlight(1);
        assert_eq!(menu.highlighted, 2);
        menu.move_highlight(1);
        assert_eq!(menu.highlighted, 0);
        assert_eq!(menu.confirm(), Some(0));
        assert!(!menu.open);
        assert_eq!(menu.confirm(), None);

        // SimpleDialog：alert / confirm / prompt
        let mut alert = SimpleDialog::alert("确定要继续吗？");
        assert_eq!(alert.accept(), Some(DialogResult::Accepted));
        assert_eq!(alert.accept(), None);
        let mut confirm = SimpleDialog::confirm("删除？");
        assert_eq!(confirm.dismiss(), Some(DialogResult::Dismissed));
        let mut prompt = SimpleDialog::prompt("名称", "ab");
        prompt.type_char('c');
        prompt.backspace();
        prompt.type_char('d');
        assert_eq!(prompt.input, "abd");
        assert_eq!(prompt.accept(), Some(DialogResult::Text("abd".into())));

        // ColorPicker：校验 #rrggbb，取消恢复原值
        let mut cp = ColorPicker::open(Rect::new(0.0, 0.0, 10.0, 10.0), "#AABBCC");
        assert_eq!(cp.value, "#aabbcc");
        assert!(cp.set_value("#123456"));
        assert!(!cp.set_value("red"));
        assert!(!cp.set_value("#12345"));
        assert_eq!(cp.cancel(), "#aabbcc");
        let mut cp2 = ColorPicker::open(Rect::new(0.0, 0.0, 10.0, 10.0), "#000000");
        assert!(cp2.set_value("#ffffff"));
        assert_eq!(cp2.confirm(), Some("#ffffff".to_string()));

        // Tooltip
        let mut tip = Tooltip::show("提示", Rect::new(1.0, 1.0, 10.0, 10.0));
        assert!(tip.visible);
        tip.hide();
        assert!(!tip.visible);

        // FilePicker：单选覆盖、多选累积、空选择不能确认
        let mut fp = FilePicker::open(false, false);
        fp.select("a.txt");
        fp.select("b.txt");
        assert_eq!(fp.confirm(), Some(vec!["b.txt".to_string()]));
        let mut fp2 = FilePicker::open(true, false);
        fp2.select("a.txt");
        fp2.select("b.txt");
        assert_eq!(
            fp2.confirm(),
            Some(vec!["a.txt".to_string(), "b.txt".to_string()])
        );
        let mut fp3 = FilePicker::open(true, true);
        assert_eq!(fp3.confirm(), None);
        fp3.cancel();
        assert!(!fp3.open);
    }

    #[test]
    fn widgets_state_snapshot() {
        let mut find = FindState::default();
        find.set_query("Servo servo SERVO", "servo");
        find.next_match();

        let mut select = SelectPopup::open(
            Rect::new(10.0, 20.0, 100.0, 80.0),
            vec![
                SelectOption {
                    label: "A".into(),
                    value: "a".into(),
                    disabled: false,
                },
                SelectOption {
                    label: "B".into(),
                    value: "b".into(),
                    disabled: true,
                },
                SelectOption {
                    label: "C".into(),
                    value: "c".into(),
                    disabled: false,
                },
            ],
            0,
        );
        select.move_highlight(1);
        let select_confirmed = select.confirm();

        let mut menu = ContextMenu::open(
            Rect::new(5.0, 5.0, 120.0, 80.0),
            vec![
                MenuItem {
                    label: "复制".into(),
                    enabled: true,
                },
                MenuItem {
                    label: "粘贴".into(),
                    enabled: false,
                },
                MenuItem {
                    label: "检查".into(),
                    enabled: true,
                },
            ],
        );
        menu.move_highlight(1);
        let menu_confirmed = menu.confirm();

        let mut dialog = SimpleDialog::prompt("名称", "ab");
        dialog.type_char('c');
        let dialog_result = dialog.accept();

        let mut color = ColorPicker::open(Rect::new(0.0, 0.0, 10.0, 10.0), "#AABBCC");
        color.set_value("#123456");
        let color_value = color.cancel();

        let mut tip = Tooltip::show("提示", Rect::new(1.0, 1.0, 10.0, 10.0));
        tip.hide();

        let mut file = FilePicker::open(true, false);
        file.select("a.txt");
        file.select("b.txt");
        let file_confirmed = file.confirm();

        let snapshot = serde_json::json!({
            "find": {
                "query": find.query,
                "count": find.count(),
                "current": find.current_match().map(|(s, e)| serde_json::json!([s, e])),
                "indicator": find.indicator(),
            },
            "select": {
                "open": select.open,
                "selected": select.selected,
                "highlighted": select.highlighted,
                "confirmed": select_confirmed,
                "anchor": {"x": select.anchor.x, "y": select.anchor.y, "w": select.anchor.w, "h": select.anchor.h},
            },
            "menu": {
                "open": menu.open,
                "highlighted": menu.highlighted,
                "confirmed": menu_confirmed,
            },
            "dialog": {
                "open": dialog.open,
                "input": dialog.input,
                "result": dialog_result.map(|r| format!("{r:?}")),
            },
            "color": {
                "open": color.open,
                "value": color_value,
            },
            "tooltip": {
                "visible": tip.visible,
                "text": tip.text,
            },
            "file": {
                "open": file.open,
                "selected": file_confirmed,
            },
        });
        assert_eq!(
            snapshot,
            serde_json::json!({
                "find": {"query": "servo", "count": 3, "current": [6, 11], "indicator": "2/3"},
                "select": {
                    "open": false,
                    "selected": 2,
                    "highlighted": 2,
                    "confirmed": 2,
                    "anchor": {"x": 10.0, "y": 20.0, "w": 100.0, "h": 80.0},
                },
                "menu": {"open": false, "highlighted": 2, "confirmed": 2},
                "dialog": {"open": false, "input": "abc", "result": "Text(\"abc\")"},
                "color": {"open": false, "value": "#aabbcc"},
                "tooltip": {"visible": false, "text": "提示"},
                "file": {"open": false, "selected": ["a.txt", "b.txt"]},
            })
        );
    }

    #[test]
    fn find_all_non_overlapping_and_empty_edges() {
        assert!(find_all("abc", "").is_empty());
        assert!(find_all("", "a").is_empty());
        assert_eq!(find_all("aaaa", "aa"), vec![(0, 2), (2, 4)]);
        assert_eq!(find_all("AbcABC", "aB"), vec![(0, 2), (3, 5)]);
        assert_eq!(find_all("你好你好", "你好"), vec![(0, 2), (2, 4)]);
        assert!(find_all("abc", "abcd").is_empty());
        let mut f = FindState::default();
        f.set_query("abc", "");
        assert_eq!(f.count(), 0);
        assert_eq!(f.indicator(), "0/0");
        assert_eq!(f.prev(), None);
    }

    #[test]
    fn select_popup_empty_all_disabled_and_color_edges() {
        let mut empty = SelectPopup::open(Rect::new(0.0, 0.0, 10.0, 10.0), Vec::new(), 3);
        assert_eq!(empty.highlighted, 0);
        assert_eq!(empty.selected, 0);
        empty.move_highlight(1);
        assert_eq!(empty.highlighted, 0);
        assert_eq!(empty.confirm(), None);
        assert!(empty.open);

        let disabled = |label: &str| SelectOption {
            label: label.into(),
            value: label.into(),
            disabled: true,
        };
        let mut all_off = SelectPopup::open(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            vec![disabled("A"), disabled("B")],
            5,
        );
        assert_eq!(all_off.highlighted, 1);
        all_off.move_highlight(1);
        assert_eq!(all_off.highlighted, 1);
        assert_eq!(all_off.confirm(), None);
        assert!(all_off.open);
        all_off.cancel();
        assert!(!all_off.open);

        // ContextMenu：全 disabled 时 confirm 返回 None
        let mut menu = ContextMenu::open(
            Rect::new(0.0, 0.0, 10.0, 10.0),
            vec![
                MenuItem {
                    label: "A".into(),
                    enabled: false,
                },
                MenuItem {
                    label: "B".into(),
                    enabled: false,
                },
            ],
        );
        assert_eq!(menu.highlighted, 0);
        menu.move_highlight(1);
        assert_eq!(menu.highlighted, 0);
        assert_eq!(menu.confirm(), None);
        assert!(menu.open);

        // ColorPicker：非法初值回退黑色；十六进制值去空白与大小写
        let mut cp = ColorPicker::open(Rect::new(0.0, 0.0, 10.0, 10.0), "not-a-color");
        assert_eq!(cp.value, "#000000");
        assert!(cp.set_value("  #AbCdEf  "));
        assert_eq!(cp.value, "#abcdef");
        assert!(!cp.set_value("#12345g"));
        assert_eq!(cp.confirm(), Some("#abcdef".to_string()));
    }
}
