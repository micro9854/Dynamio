//! Dwindle tiling, the layout Hyprland uses by default: every new window splits the
//! focused one in two, side by side if that space is wider than tall, stacked otherwise.
//! Pure geometry, no Win32: the Windows side feeds it window ids and work areas.

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }
    pub fn cx(&self) -> i32 {
        self.x + self.w / 2
    }
    pub fn cy(&self) -> i32 {
        self.y + self.h / 2
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
    /// Shrinks every side by `by` (never below 1 px).
    pub fn inset(&self, by: i32) -> Rect {
        Rect::new(self.x + by, self.y + by, (self.w - 2 * by).max(1), (self.h - 2 * by).max(1))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dir {
    Left,
    Right,
    Up,
    Down,
}

#[derive(Debug, Clone)]
enum Node {
    Leaf(isize),
    /// `side_by_side`: children left|right, else top/bottom. `ratio` is the first child's share.
    /// `pinned`: the user chose the direction (Win+J); otherwise it follows the split's
    /// shape (wide = side by side), worked out again whenever the tree changes.
    Split { side_by_side: bool, pinned: bool, ratio: f32, a: Box<Node>, b: Box<Node> },
}

/// One monitor's tiling tree.
#[derive(Debug, Clone, Default)]
pub struct Dwindle {
    root: Option<Node>,
}

pub const MIN_RATIO: f32 = 0.1;

impl Dwindle {
    pub fn is_empty(&self) -> bool {
        self.root.is_none()
    }

    pub fn contains(&self, id: isize) -> bool {
        fn walk(n: &Node, id: isize) -> bool {
            match n {
                Node::Leaf(l) => *l == id,
                Node::Split { a, b, .. } => walk(a, id) || walk(b, id),
            }
        }
        self.root.as_ref().is_some_and(|r| walk(r, id))
    }

    pub fn ids(&self) -> Vec<isize> {
        fn walk(n: &Node, out: &mut Vec<isize>) {
            match n {
                Node::Leaf(l) => out.push(*l),
                Node::Split { a, b, .. } => {
                    walk(a, out);
                    walk(b, out)
                }
            }
        }
        let mut out = Vec::new();
        if let Some(r) = &self.root {
            walk(r, &mut out);
        }
        out
    }

    /// Adds `id` by splitting `next_to` (or the last window if that isn't here). The split
    /// runs across the longer side of the space being split, as in Hyprland's dwindle.
    pub fn insert(&mut self, id: isize, next_to: Option<isize>, area: Rect, gaps: Gaps) {
        if self.contains(id) {
            return;
        }
        let Some(root) = self.root.take() else {
            self.root = Some(Node::Leaf(id));
            return;
        };
        let target = next_to.filter(|t| self.contains_in(&root, *t)).unwrap_or_else(|| last_leaf(&root));
        // The space the target occupies decides the split direction.
        let boxes = layout_node(&root, area.inset(gaps.outer), gaps.inner);
        let space = boxes.iter().find(|(l, _)| *l == target).map(|(_, r)| *r).unwrap_or(area);
        self.root = Some(replace_leaf(root, target, &mut |old| Node::Split {
            side_by_side: space.w >= space.h,
            pinned: false,
            ratio: 0.5,
            a: Box::new(Node::Leaf(old)),
            b: Box::new(Node::Leaf(id)),
        }));
    }

    fn contains_in(&self, n: &Node, id: isize) -> bool {
        match n {
            Node::Leaf(l) => *l == id,
            Node::Split { a, b, .. } => self.contains_in(a, id) || self.contains_in(b, id),
        }
    }

    /// Removes `id`; its sibling takes over the space they shared.
    pub fn remove(&mut self, id: isize) -> bool {
        fn go(n: Node, id: isize, hit: &mut bool) -> Option<Node> {
            match n {
                Node::Leaf(l) if l == id => {
                    *hit = true;
                    None
                }
                Node::Leaf(l) => Some(Node::Leaf(l)),
                Node::Split { side_by_side, pinned, ratio, a, b } => match (go(*a, id, hit), go(*b, id, hit)) {
                    (Some(a), Some(b)) => Some(Node::Split { side_by_side, pinned, ratio, a: Box::new(a), b: Box::new(b) }),
                    (Some(x), None) | (None, Some(x)) => Some(x),
                    (None, None) => None,
                },
            }
        }
        let mut hit = false;
        if let Some(r) = self.root.take() {
            self.root = go(r, id, &mut hit);
        }
        hit
    }

    /// Exchanges two windows' places (both must be in this tree).
    pub fn swap(&mut self, x: isize, y: isize) {
        fn go(n: &mut Node, x: isize, y: isize) {
            match n {
                Node::Leaf(l) if *l == x => *l = y,
                Node::Leaf(l) if *l == y => *l = x,
                Node::Leaf(_) => {}
                Node::Split { a, b, .. } => {
                    go(a, x, y);
                    go(b, x, y)
                }
            }
        }
        if let Some(r) = &mut self.root {
            go(r, x, y);
        }
    }

    /// Replaces window `old` with `new` in place (moving a window between monitors).
    pub fn rename(&mut self, old: isize, new: isize) {
        if let Some(r) = self.root.take() {
            self.root = Some(replace_leaf(r, old, &mut |_| Node::Leaf(new)));
        }
    }

    /// Points every split the user hasn't set along its own shape: wide splits side by
    /// side, tall ones stacked (Hyprland's dwindle). Call after the tree or area changed.
    pub fn reflow(&mut self, area: Rect, gaps: Gaps) {
        fn go(n: &mut Node, r: Rect, inner: i32) {
            if let Node::Split { side_by_side, pinned, ratio, a, b } = n {
                if !*pinned {
                    *side_by_side = r.w >= r.h;
                }
                let (ra, rb) = split_rect(r, *side_by_side, *ratio, inner);
                go(a, ra, inner);
                go(b, rb, inner);
            }
        }
        if let Some(root) = &mut self.root {
            go(root, area.inset(gaps.outer), gaps.inner);
        }
    }

    /// Flips the split that holds `id` between side-by-side and stacked.
    pub fn toggle_split(&mut self, id: isize) {
        if let Some(r) = &mut self.root {
            if let Some(Node::Split { side_by_side, pinned, .. }) = parent_of(r, id) {
                *side_by_side = !*side_by_side;
                *pinned = true;
            }
        }
    }

    /// Moves the edge of `id`'s tile that faces `dir` by `delta` (a fraction of the split).
    /// Positive grows the window, negative shrinks it.
    pub fn resize(&mut self, id: isize, dir: Dir, delta: f32) {
        // Find the nearest ancestor split along that axis where `id` sits on the side facing `dir`.
        fn go(n: &mut Node, id: isize, dir: Dir, delta: f32) -> Option<bool> {
            // Returns Some(done) if `id` is below n.
            match n {
                Node::Leaf(l) => (*l == id).then_some(false),
                Node::Split { side_by_side, ratio, a, b, .. } => {
                    let in_a = match go(a, id, dir, delta) {
                        Some(true) => return Some(true),
                        Some(false) => true,
                        None => match go(b, id, dir, delta) {
                            Some(true) => return Some(true),
                            Some(false) => false,
                            None => return None,
                        },
                    };
                    let horizontal = matches!(dir, Dir::Left | Dir::Right);
                    if *side_by_side != horizontal {
                        return Some(false);
                    }
                    // The edge between a and b faces Right/Down for a, Left/Up for b.
                    let faces = if in_a { matches!(dir, Dir::Right | Dir::Down) } else { matches!(dir, Dir::Left | Dir::Up) };
                    if !faces {
                        return Some(false);
                    }
                    let d = if in_a { delta } else { -delta };
                    *ratio = (*ratio + d).clamp(MIN_RATIO, 1.0 - MIN_RATIO);
                    Some(true)
                }
            }
        }
        if let Some(r) = &mut self.root {
            go(r, id, dir, delta);
        }
    }

    /// Sets the split ratio so `id`'s tile has the size of `want` (after the user dragged
    /// one of its edges). Only the edges that actually moved are applied.
    pub fn fit(&mut self, id: isize, want: Rect, area: Rect, gaps: Gaps) {
        let Some(now) = self.layout(area, gaps).into_iter().find(|(l, _)| *l == id).map(|(_, r)| r) else { return };
        let span = |a: i32| (a as f32).max(1.0);
        let (w_area, h_area) = (span(area.w), span(area.h));
        // Each moved edge nudges the split that owns it, by the distance it moved.
        let right = (want.x + want.w) - (now.x + now.w);
        let left = want.x - now.x;
        let bottom = (want.y + want.h) - (now.y + now.h);
        let top = want.y - now.y;
        if right.abs() > 2 {
            self.resize_px(id, Dir::Right, right as f32, area, gaps, w_area);
        }
        if left.abs() > 2 {
            self.resize_px(id, Dir::Left, -left as f32, area, gaps, w_area);
        }
        if bottom.abs() > 2 {
            self.resize_px(id, Dir::Down, bottom as f32, area, gaps, h_area);
        }
        if top.abs() > 2 {
            self.resize_px(id, Dir::Up, -top as f32, area, gaps, h_area);
        }
    }

    /// Grows `id` towards `dir` by `px` pixels (negative shrinks), converting to a ratio
    /// of the owning split's own size.
    fn resize_px(&mut self, id: isize, dir: Dir, px: f32, area: Rect, gaps: Gaps, fallback: f32) {
        let size = self.split_extent(id, dir, area, gaps).unwrap_or(fallback);
        self.resize(id, dir, px / size.max(1.0));
    }

    /// Size along `dir`'s axis of the split that `resize(id, dir, ..)` would change.
    fn split_extent(&self, id: isize, dir: Dir, area: Rect, gaps: Gaps) -> Option<f32> {
        fn go(n: &Node, r: Rect, id: isize, dir: Dir, inner: i32) -> Option<Option<f32>> {
            match n {
                Node::Leaf(l) => (*l == id).then_some(None),
                Node::Split { side_by_side, ratio, a, b, .. } => {
                    let (ra, rb) = split_rect(r, *side_by_side, *ratio, inner);
                    let (found, in_a) = match go(a, ra, id, dir, inner) {
                        Some(f) => (f, true),
                        None => (go(b, rb, id, dir, inner)?, false),
                    };
                    if found.is_some() {
                        return Some(found);
                    }
                    let horizontal = matches!(dir, Dir::Left | Dir::Right);
                    let faces = if in_a { matches!(dir, Dir::Right | Dir::Down) } else { matches!(dir, Dir::Left | Dir::Up) };
                    if *side_by_side == horizontal && faces {
                        return Some(Some(if horizontal { r.w } else { r.h } as f32));
                    }
                    Some(None)
                }
            }
        }
        go(self.root.as_ref()?, area.inset(gaps.outer), id, dir, gaps.inner)?
    }

    /// Every window's tile inside `area`.
    pub fn layout(&self, area: Rect, gaps: Gaps) -> Vec<(isize, Rect)> {
        match &self.root {
            Some(r) => layout_node(r, area.inset(gaps.outer), gaps.inner),
            None => Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gaps {
    /// Between a window and the edge of the work area.
    pub outer: i32,
    /// Between two windows.
    pub inner: i32,
}

fn last_leaf(n: &Node) -> isize {
    match n {
        Node::Leaf(l) => *l,
        Node::Split { b, .. } => last_leaf(b),
    }
}

fn replace_leaf(n: Node, id: isize, with: &mut dyn FnMut(isize) -> Node) -> Node {
    match n {
        Node::Leaf(l) if l == id => with(l),
        Node::Leaf(l) => Node::Leaf(l),
        Node::Split { side_by_side, pinned, ratio, a, b } => Node::Split {
            side_by_side,
            pinned,
            ratio,
            a: Box::new(replace_leaf(*a, id, with)),
            b: Box::new(replace_leaf(*b, id, with)),
        },
    }
}

fn parent_of(n: &mut Node, id: isize) -> Option<&mut Node> {
    let is_parent = match n {
        Node::Split { a, b, .. } => matches!(**a, Node::Leaf(l) if l == id) || matches!(**b, Node::Leaf(l) if l == id),
        Node::Leaf(_) => return None,
    };
    if is_parent {
        return Some(n);
    }
    match n {
        Node::Split { a, b, .. } => {
            if let Some(p) = parent_of(a, id) {
                return Some(p);
            }
            parent_of(b, id)
        }
        Node::Leaf(_) => None,
    }
}

fn split_rect(r: Rect, side_by_side: bool, ratio: f32, inner: i32) -> (Rect, Rect) {
    if side_by_side {
        let avail = (r.w - inner).max(2);
        let wa = ((avail as f32) * ratio).round() as i32;
        (Rect::new(r.x, r.y, wa, r.h), Rect::new(r.x + wa + inner, r.y, avail - wa, r.h))
    } else {
        let avail = (r.h - inner).max(2);
        let ha = ((avail as f32) * ratio).round() as i32;
        (Rect::new(r.x, r.y, r.w, ha), Rect::new(r.x, r.y + ha + inner, r.w, avail - ha))
    }
}

fn layout_node(n: &Node, r: Rect, inner: i32) -> Vec<(isize, Rect)> {
    match n {
        Node::Leaf(l) => vec![(*l, r)],
        Node::Split { side_by_side, ratio, a, b, .. } => {
            let (ra, rb) = split_rect(r, *side_by_side, *ratio, inner);
            let mut out = layout_node(a, ra, inner);
            out.extend(layout_node(b, rb, inner));
            out
        }
    }
}

/// The window whose tile lies nearest to `from` in direction `dir`, among `tiles`.
/// Tiles overlapping `from` along the other axis win over ones that are merely closer.
pub fn neighbour(from: Rect, dir: Dir, tiles: &[(isize, Rect)]) -> Option<isize> {
    tiles
        .iter()
        .filter_map(|(id, r)| {
            let (ahead, gap, overlap) = match dir {
                Dir::Left => (r.x + r.w <= from.x + 4, from.x - (r.x + r.w), overlap(from.y, from.h, r.y, r.h)),
                Dir::Right => (r.x >= from.x + from.w - 4, r.x - (from.x + from.w), overlap(from.y, from.h, r.y, r.h)),
                Dir::Up => (r.y + r.h <= from.y + 4, from.y - (r.y + r.h), overlap(from.x, from.w, r.x, r.w)),
                Dir::Down => (r.y >= from.y + from.h - 4, r.y - (from.y + from.h), overlap(from.x, from.w, r.x, r.w)),
            };
            if !ahead || *r == from {
                return None;
            }
            // Distance between centres along the other axis breaks ties.
            let off = match dir {
                Dir::Left | Dir::Right => (r.cy() - from.cy()).abs(),
                Dir::Up | Dir::Down => (r.cx() - from.cx()).abs(),
            };
            // Near-equal candidates (within a few px) go to the top-left one.
            let score = (if overlap > 0 { 0 } else { 1_000_000 }) + gap.max(0) as i64 * 4 + (off / 8) as i64;
            Some(((score, r.y, r.x), *id))
        })
        .min()
        .map(|(_, id)| id)
}

fn overlap(a: i32, al: i32, b: i32, bl: i32) -> i32 {
    (a + al).min(b + bl) - a.max(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::new(0, 0, 1920, 1080);
    const G: Gaps = Gaps { outer: 10, inner: 10 };

    fn rect_of(d: &Dwindle, id: isize) -> Rect {
        d.layout(AREA, G).into_iter().find(|(l, _)| *l == id).unwrap().1
    }

    #[test]
    fn one_window_fills_the_area_inside_the_gap() {
        let mut d = Dwindle::default();
        d.insert(1, None, AREA, G);
        assert_eq!(rect_of(&d, 1), Rect::new(10, 10, 1900, 1060));
    }

    #[test]
    fn windows_dwindle_side_then_stacked() {
        let mut d = Dwindle::default();
        d.insert(1, None, AREA, G);
        d.insert(2, Some(1), AREA, G);
        // Wide screen: side by side, with an inner gap between.
        let (a, b) = (rect_of(&d, 1), rect_of(&d, 2));
        assert_eq!(a.y, b.y);
        assert_eq!(b.x - (a.x + a.w), 10);
        assert_eq!(a.w + b.w + 10, 1900);
        // The right half is taller than wide: the third window stacks under the second.
        d.insert(3, Some(2), AREA, G);
        let (b, c) = (rect_of(&d, 2), rect_of(&d, 3));
        assert_eq!(b.x, c.x);
        assert_eq!(c.y - (b.y + b.h), 10);
    }

    #[test]
    fn removing_gives_the_space_back() {
        let mut d = Dwindle::default();
        for i in 1..=3 {
            d.insert(i, Some(i - 1), AREA, G);
        }
        assert!(d.remove(2));
        assert_eq!(d.ids(), vec![1, 3]);
        assert_eq!(rect_of(&d, 3).h, 1060);
        assert!(d.remove(1));
        assert!(d.remove(3));
        assert!(d.is_empty());
    }

    #[test]
    fn neighbours_by_direction() {
        let mut d = Dwindle::default();
        for i in 1..=3 {
            d.insert(i, Some(i - 1), AREA, G);
        }
        let tiles = d.layout(AREA, G);
        assert_eq!(neighbour(rect_of(&d, 1), Dir::Right, &tiles), Some(2));
        assert_eq!(neighbour(rect_of(&d, 2), Dir::Down, &tiles), Some(3));
        assert_eq!(neighbour(rect_of(&d, 3), Dir::Left, &tiles), Some(1));
        assert_eq!(neighbour(rect_of(&d, 1), Dir::Left, &tiles), None);
    }

    #[test]
    fn resize_and_toggle_and_swap() {
        let mut d = Dwindle::default();
        d.insert(1, None, AREA, G);
        d.insert(2, Some(1), AREA, G);
        let w = rect_of(&d, 1).w;
        d.resize(1, Dir::Right, 0.1);
        assert!(rect_of(&d, 1).w > w);
        d.resize(2, Dir::Left, 0.1); // 2 grows leftwards: 1 shrinks back
        assert_eq!(rect_of(&d, 1).w, w);
        d.resize(1, Dir::Left, 0.1); // no split on 1's left: nothing changes
        assert_eq!(rect_of(&d, 1).w, w);
        d.toggle_split(1);
        assert_eq!(rect_of(&d, 1).w, 1900);
        d.swap(1, 2);
        assert_eq!(d.ids(), vec![2, 1]);
    }

    #[test]
    fn dragging_an_edge_moves_the_split() {
        let mut d = Dwindle::default();
        d.insert(1, None, AREA, G);
        d.insert(2, Some(1), AREA, G);
        let mut want = rect_of(&d, 1);
        want.w += 300;
        d.fit(1, want, AREA, G);
        let got = rect_of(&d, 1);
        assert!((got.w - want.w).abs() <= 2, "{got:?} vs {want:?}");
    }

    #[test]
    fn splits_follow_their_shape_after_a_close() {
        let area = Rect::new(0, 0, 1900, 1000);
        let gaps = Gaps { outer: 0, inner: 0 };
        let mut t = Dwindle::default();
        t.insert(1, None, area, gaps);
        t.insert(2, Some(1), area, gaps); // 1 | 2
        t.insert(3, Some(2), area, gaps); // 2 over 3, in the right column
        t.remove(1);
        t.reflow(area, gaps);
        let l = t.layout(area, gaps);
        assert_eq!(l, vec![(2, Rect::new(0, 0, 950, 1000)), (3, Rect::new(950, 0, 950, 1000))]);
        // A split the user flipped stays flipped.
        t.toggle_split(2);
        t.reflow(area, gaps);
        assert_eq!(t.layout(area, gaps)[0].1, Rect::new(0, 0, 1900, 500));
    }
}
