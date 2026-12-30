//! shell-tiling — 二叉树平铺布局引擎 + 三段式坐标变换管线（总书 2.3）。
//!
//! 三段式坐标：`WebView` 设备像素（Device px）↔ 主窗口平铺窗格矩形（Window px）↔
//! 操作系统屏幕绝对坐标（Screen px，含多显示器原点与 DPR）。

use serde::{Deserialize, Serialize};

/// 矩形（坐标系由调用方决定：Window px / Screen px / Device px）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl Rect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn center(&self) -> (f64, f64) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

/// 窗格标识。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PaneId(pub u64);

/// 分割方向：`Horizontal` = 左右并排（沿 x 切），`Vertical` = 上下堆叠（沿 y 切）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Axis {
    Horizontal,
    Vertical,
}

/// 焦点跳转方向（hjkl）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Down,
    Up,
    Right,
}

/// 二叉树平铺节点。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum Node {
    Leaf(PaneId),
    Split {
        axis: Axis,
        ratio: f64,
        first: Box<Node>,
        second: Box<Node>,
    },
}

/// 二叉树平铺布局引擎。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tiling {
    pub root: Node,
    pub focused: PaneId,
    next_id: u64,
}

impl Tiling {
    pub fn new(first: PaneId) -> Self {
        Self {
            root: Node::Leaf(first),
            focused: first,
            next_id: first.0 + 1,
        }
    }

    /// 计算所有窗格在窗口坐标系中的矩形（Window px）。
    pub fn layout(&self, window: Rect) -> Vec<(PaneId, Rect)> {
        let mut out = Vec::new();
        layout_node(&self.root, window, &mut out);
        out
    }

    /// 在聚焦窗格处一分为二，返回新窗格 id（新窗格获得焦点）。
    pub fn split_focused(&mut self, axis: Axis, ratio: f64) -> PaneId {
        let new_id = PaneId(self.next_id);
        self.next_id += 1;
        let focused = self.focused;
        let ratio = ratio.clamp(0.1, 0.9);
        split_node(&mut self.root, focused, axis, ratio, new_id);
        self.focused = new_id;
        new_id
    }

    /// 关闭聚焦窗格并折叠父分割节点；返回新的聚焦窗格（若全部关闭返回 `None`）。
    pub fn close_focused(&mut self) -> Option<PaneId> {
        let focused = self.focused;
        if matches!(self.root, Node::Leaf(id) if id == focused) {
            return None;
        }
        let mut sibling_leaf = None;
        let root = std::mem::replace(&mut self.root, Node::Leaf(focused));
        self.root = close_node(root, focused, &mut sibling_leaf);
        if let Some(id) = sibling_leaf {
            self.focused = id;
        }
        Some(self.focused)
    }

    /// 按方向把焦点跳到最近的相邻窗格（hjkl）。
    pub fn focus_direction(&mut self, dir: Direction, window: Rect) -> bool {
        let panes = self.layout(window);
        let Some((_, cur)) = panes.iter().find(|(id, _)| *id == self.focused) else {
            return false;
        };
        let (cx, cy) = cur.center();
        let mut best: Option<(f64, PaneId)> = None;
        for (id, r) in &panes {
            if *id == self.focused {
                continue;
            }
            let (px, py) = r.center();
            let (dx, dy) = (px - cx, py - cy);
            let (ok, dist) = match dir {
                Direction::Left => (dx < -1e-6 && (dy.abs() < r.h / 2.0 + cur.h / 2.0), -dx),
                Direction::Right => (dx > 1e-6 && (dy.abs() < r.h / 2.0 + cur.h / 2.0), dx),
                Direction::Up => (dy < -1e-6 && (dx.abs() < r.w / 2.0 + cur.w / 2.0), -dy),
                Direction::Down => (dy > 1e-6 && (dx.abs() < r.w / 2.0 + cur.w / 2.0), dy),
            };
            if ok && best.map(|(d, _)| dist < d).unwrap_or(true) {
                best = Some((dist, *id));
            }
        }
        if let Some((_, id)) = best {
            self.focused = id;
            true
        } else {
            false
        }
    }

    /// 调整聚焦窗格父分割节点的比例（`delta` 加到 ratio 上，夹在 0.1..=0.9）。
    pub fn resize_focused(&mut self, delta: f64) {
        let focused = self.focused;
        resize_node(&mut self.root, focused, delta);
    }

    /// 工作区持久化：平铺树 + 焦点 + 下一个窗格 id 序列化为 JSON。
    pub fn save_json(&self) -> String {
        serde_json::to_string(self).expect("serialize tiling")
    }

    /// 从 JSON 恢复工作区；格式非法返回 `None`。
    pub fn load_json(json: &str) -> Option<Self> {
        serde_json::from_str(json).ok()
    }
}

fn layout_node(node: &Node, rect: Rect, out: &mut Vec<(PaneId, Rect)>) {
    match node {
        Node::Leaf(id) => out.push((*id, rect)),
        Node::Split {
            axis,
            ratio,
            first,
            second,
        } => match axis {
            Axis::Horizontal => {
                let w1 = rect.w * ratio;
                layout_node(first, Rect::new(rect.x, rect.y, w1, rect.h), out);
                layout_node(
                    second,
                    Rect::new(rect.x + w1, rect.y, rect.w - w1, rect.h),
                    out,
                );
            }
            Axis::Vertical => {
                let h1 = rect.h * ratio;
                layout_node(first, Rect::new(rect.x, rect.y, rect.w, h1), out);
                layout_node(
                    second,
                    Rect::new(rect.x, rect.y + h1, rect.w, rect.h - h1),
                    out,
                );
            }
        },
    }
}

fn split_node(node: &mut Node, target: PaneId, axis: Axis, ratio: f64, new_id: PaneId) -> bool {
    match node {
        Node::Leaf(id) if *id == target => {
            let old = *id;
            *node = Node::Split {
                axis,
                ratio,
                first: Box::new(Node::Leaf(old)),
                second: Box::new(Node::Leaf(new_id)),
            };
            true
        }
        Node::Leaf(_) => false,
        Node::Split { first, second, .. } => {
            split_node(first, target, axis, ratio, new_id)
                || split_node(second, target, axis, ratio, new_id)
        }
    }
}

fn close_node(node: Node, target: PaneId, sibling_leaf: &mut Option<PaneId>) -> Node {
    match node {
        Node::Leaf(id) => Node::Leaf(id),
        Node::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            if matches!(*first, Node::Leaf(id) if id == target) {
                *sibling_leaf = first_leaf(second.as_ref());
                return *second;
            }
            if matches!(*second, Node::Leaf(id) if id == target) {
                *sibling_leaf = first_leaf(first.as_ref());
                return *first;
            }
            Node::Split {
                axis,
                ratio,
                first: Box::new(close_node(*first, target, sibling_leaf)),
                second: Box::new(close_node(*second, target, sibling_leaf)),
            }
        }
    }
}

fn first_leaf(node: &Node) -> Option<PaneId> {
    match node {
        Node::Leaf(id) => Some(*id),
        Node::Split { first, .. } => first_leaf(first),
    }
}

fn resize_node(node: &mut Node, target: PaneId, delta: f64) -> bool {
    match node {
        Node::Leaf(_) => false,
        Node::Split {
            ratio,
            first,
            second,
            ..
        } => {
            if contains_leaf(first, target) {
                if matches!(**first, Node::Leaf(_)) {
                    *ratio = (*ratio + delta).clamp(0.1, 0.9);
                    return true;
                }
                resize_node(first, target, delta)
            } else if contains_leaf(second, target) {
                if matches!(**second, Node::Leaf(_)) {
                    *ratio = (*ratio + delta).clamp(0.1, 0.9);
                    return true;
                }
                resize_node(second, target, delta)
            } else {
                false
            }
        }
    }
}

fn contains_leaf(node: &Node, target: PaneId) -> bool {
    match node {
        Node::Leaf(id) => *id == target,
        Node::Split { first, second, .. } => {
            contains_leaf(first, target) || contains_leaf(second, target)
        }
    }
}

// ---------------------------------------------------------------------------
// 三段式坐标变换
// ---------------------------------------------------------------------------

/// 单个窗格的三段式坐标变换参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PaneTransform {
    /// 窗格在窗口坐标系中的矩形（Window px）。
    pub pane: Rect,
    /// 窗格 `WebView` 的设备像素比（Device px / Window px）。
    pub dpr: f64,
    /// 主窗口在屏幕坐标系中的原点（Screen px）。
    pub window_origin: (f64, f64),
    /// 屏幕缩放（Screen px / Window px）。
    pub screen_scale: f64,
}

impl PaneTransform {
    pub fn new(pane: Rect, dpr: f64, window_origin: (f64, f64), screen_scale: f64) -> Self {
        Self {
            pane,
            dpr,
            window_origin,
            screen_scale,
        }
    }

    /// Device px → Window px。
    pub fn device_to_window(&self, x: f64, y: f64) -> (f64, f64) {
        (self.pane.x + x / self.dpr, self.pane.y + y / self.dpr)
    }

    /// Window px → Device px。
    pub fn window_to_device(&self, x: f64, y: f64) -> (f64, f64) {
        ((x - self.pane.x) * self.dpr, (y - self.pane.y) * self.dpr)
    }

    /// Window px → Screen px。
    pub fn window_to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        (
            self.window_origin.0 + x * self.screen_scale,
            self.window_origin.1 + y * self.screen_scale,
        )
    }

    /// Screen px → Window px。
    pub fn screen_to_window(&self, x: f64, y: f64) -> (f64, f64) {
        (
            (x - self.window_origin.0) / self.screen_scale,
            (y - self.window_origin.1) / self.screen_scale,
        )
    }

    /// Device px → Screen px（经 Window px 两段复合）。
    pub fn device_to_screen(&self, x: f64, y: f64) -> (f64, f64) {
        let (wx, wy) = self.device_to_window(x, y);
        self.window_to_screen(wx, wy)
    }

    /// Screen px → Device px（经 Window px 两段复合）。
    pub fn screen_to_device(&self, x: f64, y: f64) -> (f64, f64) {
        let (wx, wy) = self.screen_to_window(x, y);
        self.window_to_device(wx, wy)
    }

    /// 窗格 `WebView` 的设备像素尺寸（`ViewportDetails` 用）。
    pub fn device_size(&self) -> (f64, f64) {
        (self.pane.w * self.dpr, self.pane.h * self.dpr)
    }

    /// 设备像素矩形 → 屏幕绝对坐标矩形（输入法候选框 / `<select>` 浮层定位用）。
    pub fn device_rect_to_screen(&self, r: Rect) -> Rect {
        let (x0, y0) = self.device_to_screen(r.x, r.y);
        let (x1, y1) = self.device_to_screen(r.x + r.w, r.y + r.h);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }

    /// 屏幕绝对坐标点 → 窗格设备像素点（鼠标命中用）。
    pub fn screen_to_device_rect(&self, r: Rect) -> Rect {
        let (x0, y0) = self.screen_to_device(r.x, r.y);
        let (x1, y1) = self.screen_to_device(r.x + r.w, r.y + r.h);
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn split_layout_and_close() {
        let mut t = Tiling::new(PaneId(1));
        let win = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let a = t.split_focused(Axis::Horizontal, 0.5);
        assert_eq!(a, PaneId(2));
        let panes = t.layout(win);
        assert_eq!(panes.len(), 2);
        assert!(close(panes[0].1.w, 500.0) && close(panes[1].1.x, 500.0));
        // 再在聚焦窗格（2）上垂直切分
        let b = t.split_focused(Axis::Vertical, 0.5);
        assert_eq!(b, PaneId(3));
        let panes = t.layout(win);
        assert_eq!(panes.len(), 3);
        assert!(close(panes[2].1.h, 400.0) && close(panes[2].1.y, 400.0));
        // 关闭聚焦窗格（3）→ 折叠父节点，回到 2 个窗格
        assert_eq!(t.close_focused(), Some(PaneId(2)));
        assert_eq!(t.layout(win).len(), 2);
        // 焦点跳转：2 在右，Left → 1
        assert!(t.focus_direction(Direction::Left, win));
        assert_eq!(t.focused, PaneId(1));
        assert!(t.focus_direction(Direction::Right, win));
        assert_eq!(t.focused, PaneId(2));
        // 调整比例
        t.resize_focused(0.1);
        let panes = t.layout(win);
        assert!(close(panes[0].1.w, 600.0));
    }

    #[test]
    fn three_stage_transform_zero_offset() {
        let cases = [
            (1.0, (0.0, 0.0), 1.0),
            (1.25, (1920.0, 0.0), 1.0),
            (1.5, (-1280.0, 200.0), 1.25),
            (2.0, (0.0, 0.0), 2.0),
            (2.0, (3840.0, 2160.0), 1.5),
        ];
        for (dpr, origin, scale) in cases {
            let pane = Rect::new(400.0, 120.0, 800.0, 600.0);
            let t = PaneTransform::new(pane, dpr, origin, scale);
            for (dx, dy) in [(0.0, 0.0), (1.0, 1.0), (123.5, 456.25), (800.0, 600.0)] {
                let (wx, wy) = t.device_to_window(dx, dy);
                let (sx, sy) = t.window_to_screen(wx, wy);
                let (wx2, wy2) = t.screen_to_window(sx, sy);
                let (dx2, dy2) = t.window_to_device(wx2, wy2);
                assert!(
                    close(dx, dx2) && close(dy, dy2),
                    "roundtrip {dpr} {origin:?} {scale}"
                );
                // 复合路径与分段路径零偏移
                let (sx2, sy2) = t.device_to_screen(dx, dy);
                assert!(
                    close(sx, sx2) && close(sy, sy2),
                    "compose {dpr} {origin:?} {scale}"
                );
                let (dx3, dy3) = t.screen_to_device(sx, sy);
                assert!(
                    close(dx, dx3) && close(dy, dy3),
                    "inverse {dpr} {origin:?} {scale}"
                );
            }
            // 设备像素尺寸
            let (dw, dh) = t.device_size();
            assert!(close(dw, 800.0 * dpr) && close(dh, 600.0 * dpr));
        }
    }

    #[test]
    fn candidate_rect_zero_offset() {
        // 窗格 (400,0,800,600) @dpr 2，窗口原点 (1920,0)，屏幕缩放 1.0
        let t = PaneTransform::new(Rect::new(400.0, 0.0, 800.0, 600.0), 2.0, (1920.0, 0.0), 1.0);
        // 输入法光标区域（Device px）：(100,200,120,24)
        let screen = t.device_rect_to_screen(Rect::new(100.0, 200.0, 120.0, 24.0));
        assert!(close(screen.x, 1920.0 + 400.0 + 50.0));
        assert!(close(screen.y, 100.0));
        assert!(close(screen.w, 60.0) && close(screen.h, 12.0));
        // 反向：屏幕点 → 设备像素
        let back = t.screen_to_device_rect(screen);
        assert!(
            close(back.x, 100.0)
                && close(back.y, 200.0)
                && close(back.w, 120.0)
                && close(back.h, 24.0)
        );
    }

    #[test]
    fn workspace_persistence_roundtrip() {
        let mut t = Tiling::new(PaneId(1));
        let p2 = t.split_focused(Axis::Horizontal, 0.4);
        let p3 = t.split_focused(Axis::Vertical, 0.6);
        t.focus_direction(Direction::Left, Rect::new(0.0, 0.0, 1000.0, 800.0));
        t.resize_focused(0.05);
        let json = t.save_json();
        let loaded = Tiling::load_json(&json).expect("load tiling");
        assert_eq!(loaded.focused, t.focused);
        let win = Rect::new(0.0, 0.0, 1000.0, 800.0);
        assert_eq!(loaded.layout(win), t.layout(win));
        // 恢复后继续分割不会与已有窗格 id 冲突
        let mut loaded = loaded;
        let p4 = loaded.split_focused(Axis::Horizontal, 0.5);
        assert!(p4 != p2 && p4 != p3 && p4 != PaneId(1));
        assert!(Tiling::load_json("not json").is_none());
    }

    #[test]
    fn four_pane_grid_partitions_window() {
        let mut t = Tiling::new(PaneId(1));
        let win = Rect::new(0.0, 0.0, 1000.0, 800.0);
        let p2 = t.split_focused(Axis::Horizontal, 0.5);
        let p3 = t.split_focused(Axis::Vertical, 0.5);
        assert!(t.focus_direction(Direction::Left, win));
        assert_eq!(t.focused, PaneId(1));
        let p4 = t.split_focused(Axis::Vertical, 0.5);
        let panes = t.layout(win);
        assert_eq!(panes.len(), 4);
        let ids: Vec<PaneId> = panes.iter().map(|(id, _)| *id).collect();
        for id in [PaneId(1), p2, p3, p4] {
            assert!(ids.contains(&id), "missing pane {id:?}");
        }
        let mut area = 0.0;
        for (i, (_, a)) in panes.iter().enumerate() {
            assert!(a.x >= -1e-9 && a.y >= -1e-9);
            assert!(a.x + a.w <= 1000.0 + 1e-9 && a.y + a.h <= 800.0 + 1e-9);
            assert!(a.w > 0.0 && a.h > 0.0);
            area += a.w * a.h;
            for (_, b) in panes.iter().skip(i + 1) {
                let ox = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
                let oy = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
                assert!(ox <= 1e-9 || oy <= 1e-9, "panes overlap: {a:?} {b:?}");
            }
        }
        assert!(close(area, 1000.0 * 800.0));
        // 每个窗格中心落在自身矩形内
        for (_, r) in &panes {
            let (cx, cy) = r.center();
            assert!(r.contains(cx, cy));
        }
    }

    #[test]
    fn focus_direction_grid_and_edges() {
        let mut t = Tiling::new(PaneId(1));
        let win = Rect::new(0.0, 0.0, 1000.0, 800.0);
        t.split_focused(Axis::Horizontal, 0.5);
        t.split_focused(Axis::Vertical, 0.5);
        t.focus_direction(Direction::Left, win);
        t.split_focused(Axis::Vertical, 0.5);
        // 焦点在左下（p4）；按方向在 2×2 网格中移动
        let p4 = t.focused;
        assert!(t.focus_direction(Direction::Right, win));
        let right = t.focused;
        assert!(t.focus_direction(Direction::Up, win));
        let top_right = t.focused;
        assert!(t.focus_direction(Direction::Left, win));
        let top_left = t.focused;
        assert!(t.focus_direction(Direction::Down, win));
        assert_eq!(t.focused, p4);
        // 边界方向没有相邻窗格
        assert!(!t.focus_direction(Direction::Left, win));
        assert!(!t.focus_direction(Direction::Down, win));
        // 向上回到左上、向右回到右上
        assert!(t.focus_direction(Direction::Up, win));
        assert_eq!(t.focused, top_left);
        assert!(t.focus_direction(Direction::Right, win));
        assert_eq!(t.focused, top_right);
        assert!(t.focus_direction(Direction::Down, win));
        assert_eq!(t.focused, right);
    }

    #[test]
    fn close_until_single_and_none() {
        let mut t = Tiling::new(PaneId(1));
        let win = Rect::new(0.0, 0.0, 1000.0, 800.0);
        t.split_focused(Axis::Horizontal, 0.5);
        t.split_focused(Axis::Vertical, 0.5);
        assert_eq!(t.layout(win).len(), 3);
        assert!(t.close_focused().is_some());
        assert_eq!(t.layout(win).len(), 2);
        assert!(t.close_focused().is_some());
        assert_eq!(t.layout(win).len(), 1);
        assert_eq!(t.close_focused(), None);
        assert_eq!(t.layout(win).len(), 1);
        assert_eq!(t.focused, PaneId(1));
    }

    #[test]
    fn ratio_clamped_and_resize_persists() {
        let mut t = Tiling::new(PaneId(1));
        let win = Rect::new(0.0, 0.0, 1000.0, 800.0);
        t.split_focused(Axis::Horizontal, 0.01);
        let panes = t.layout(win);
        assert!(close(panes[0].1.w, 100.0));
        t.resize_focused(-5.0);
        let panes = t.layout(win);
        assert!(close(panes[0].1.w, 100.0));
        t.resize_focused(5.0);
        let panes = t.layout(win);
        assert!(close(panes[0].1.w, 900.0));
        let loaded = Tiling::load_json(&t.save_json()).expect("load tiling");
        assert_eq!(loaded.layout(win), panes);
    }

    #[test]
    fn rect_helpers_and_zero_size_layout() {
        let r = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert!(r.contains(10.0, 20.0));
        assert!(r.contains(109.999, 69.999));
        assert!(!r.contains(110.0, 20.0));
        assert!(!r.contains(10.0, 70.0));
        assert!(!r.contains(9.999, 20.0));
        assert_eq!(r.center(), (60.0, 45.0));

        let mut t = Tiling::new(PaneId(1));
        let win = Rect::new(0.0, 0.0, 1000.0, 800.0);
        // 单窗格：无相邻窗格，close 返回 None 且保持布局
        assert!(!t.focus_direction(Direction::Right, win));
        assert_eq!(t.close_focused(), None);
        assert_eq!(t.layout(win), vec![(PaneId(1), win)]);

        // 零尺寸窗口：仍输出全部窗格，无负数或 panic
        t.split_focused(Axis::Horizontal, 0.5);
        let zero = Rect::new(0.0, 0.0, 0.0, 0.0);
        let panes = t.layout(zero);
        assert_eq!(panes.len(), 2);
        assert!(panes.iter().all(|(_, r)| r.w == 0.0 && r.h == 0.0));

        // 关闭新窗格后折叠回单窗格，几何恢复整窗
        assert_eq!(t.close_focused(), Some(PaneId(1)));
        assert_eq!(t.layout(win), vec![(PaneId(1), win)]);
    }
}
