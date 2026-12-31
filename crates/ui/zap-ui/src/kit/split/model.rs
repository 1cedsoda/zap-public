/// One pane of a split: its size along the split axis in logical pixels and its limits.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    /// Size while expanded.
    pub size: f32,
    pub min: f32,
    /// `f32::INFINITY` for no limit.
    pub max: f32,
    /// Whether dragging the pane below half its minimum (or [`SplitSizes::toggle_collapsed`]) hides it.
    pub collapsible: bool,
    pub collapsed: bool,
    /// Keeps its size when the split is resized, as long as the other panes can take the difference.
    pub fixed: bool,
}

impl Pane {
    pub fn new(size: f32) -> Pane {
        Pane {
            size,
            min: 0.0,
            max: f32::INFINITY,
            collapsible: false,
            collapsed: false,
            fixed: false,
        }
    }

    pub fn min(mut self, min: f32) -> Pane {
        self.min = min;
        self.size = self.size.max(min);
        self
    }

    pub fn max(mut self, max: f32) -> Pane {
        self.max = max;
        self.size = self.size.min(max);
        self
    }

    pub fn collapsible(mut self) -> Pane {
        self.collapsible = true;
        self
    }

    pub fn fixed(mut self) -> Pane {
        self.fixed = true;
        self
    }

    pub fn collapsed(mut self, collapsed: bool) -> Pane {
        self.collapsed = collapsed;
        self
    }

    /// The size it takes up now: 0 when collapsed.
    pub fn extent(&self) -> f32 {
        if self.collapsed { 0.0 } else { self.size }
    }
}

/// What a layout saves of one pane ([`SplitSizes::saved`], [`SplitSizes::restore`]): its size while
/// expanded and whether it is collapsed.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SavedPane {
    pub size: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsed: bool,
}

/// The sizes of the panes of a split, as data: what a layout persists and restores. Separator `i` lies
/// between pane `i` and pane `i + 1`. All operations keep every expanded pane within its limits.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SplitSizes {
    panes: Vec<Pane>,
}

impl SplitSizes {
    pub fn new(panes: Vec<Pane>) -> SplitSizes {
        SplitSizes { panes }
    }

    pub fn panes(&self) -> &[Pane] {
        &self.panes
    }

    pub fn len(&self) -> usize {
        self.panes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.panes.is_empty()
    }

    /// The extent of every pane (0 for collapsed ones).
    pub fn sizes(&self) -> Vec<f32> {
        self.panes.iter().map(Pane::extent).collect()
    }

    pub fn total(&self) -> f32 {
        self.panes.iter().map(Pane::extent).sum()
    }

    /// Grows or shrinks the expanded panes so their sizes add up to `total` (the space left after the
    /// separators), sharing the difference evenly among the panes that are not at a limit; fixed panes change
    /// only when the others are at theirs. If the limits do not allow `total`, the panes end at their limits.
    pub fn fit(&mut self, total: f32) {
        self.share(total, false);
        self.share(total, true);
    }

    fn share(&mut self, total: f32, with_fixed: bool) {
        for _ in 0..=self.panes.len() {
            let diff = total - self.total();
            if diff.abs() < 0.01 {
                return;
            }
            let open: Vec<usize> = (0..self.panes.len())
                .filter(|&i| {
                    let p = &self.panes[i];
                    !p.collapsed
                        && (with_fixed || !p.fixed)
                        && if diff > 0.0 {
                            p.size < p.max
                        } else {
                            p.size > p.min
                        }
                })
                .collect();
            if open.is_empty() {
                return;
            }
            let share = diff / open.len() as f32;
            for i in open {
                let p = &mut self.panes[i];
                p.size = (p.size + share).clamp(p.min, p.max);
            }
        }
    }

    /// Moves separator `separator` by `delta` pixels (positive: towards the end), resizing the two panes
    /// next to it. A collapsible pane collapses when dragged below half its minimum and expands again
    /// when dragged out past half its minimum. Returns the distance the separator actually moved.
    pub fn drag(&mut self, separator: usize, delta: f32) -> f32 {
        if separator + 1 >= self.panes.len() || delta.abs() < f32::EPSILON {
            return 0.0;
        }
        let (grow, shrink) = if delta > 0.0 {
            (separator, separator + 1)
        } else {
            (separator + 1, separator)
        };
        let amount = delta.abs();
        let moved = self.transfer(grow, shrink, amount);
        if delta > 0.0 { moved } else { -moved }
    }

    /// Moves up to `amount` pixels from pane `shrink` to pane `grow`, collapsing or expanding as needed.
    fn transfer(&mut self, grow: usize, shrink: usize, amount: f32) -> f32 {
        // Dragging a collapsed pane out of the separator.
        if self.panes[grow].collapsed {
            let threshold = self.panes[grow].min * 0.5;
            if amount < threshold {
                return 0.0;
            }
            let want = self.panes[grow].min.max(amount);
            let room = self.panes[shrink].extent() - self.panes[shrink].min;
            if room < self.panes[grow].min {
                return 0.0;
            }
            let give = want.min(room).min(self.panes[grow].max);
            self.panes[grow].collapsed = false;
            self.panes[grow].size = give;
            self.panes[shrink].size -= give;
            return give;
        }
        if self.panes[shrink].collapsed {
            return 0.0;
        }
        let grow_room = self.panes[grow].max - self.panes[grow].size;
        let shrink_room = self.panes[shrink].size - self.panes[shrink].min;
        let target = self.panes[shrink].size - amount;
        if self.panes[shrink].collapsible && target < self.panes[shrink].min * 0.5 {
            let freed = self.panes[shrink].size;
            if freed > grow_room {
                // The neighbour cannot take the space: refuse rather than leave a gap.
                let moved = shrink_room.min(grow_room).max(0.0);
                self.panes[shrink].size -= moved;
                self.panes[grow].size += moved;
                return moved;
            }
            self.panes[shrink].collapsed = true;
            self.panes[shrink].size = self.panes[shrink].min.max(self.panes[shrink].size);
            self.panes[grow].size += freed;
            return freed;
        }
        let moved = amount.min(grow_room).min(shrink_room).max(0.0);
        self.panes[shrink].size -= moved;
        self.panes[grow].size += moved;
        moved
    }

    /// Collapses or expands pane `index` (if collapsible), handing its space to (or taking it from) the
    /// nearest expanded neighbour, the following pane first. Returns whether anything changed.
    pub fn toggle_collapsed(&mut self, index: usize) -> bool {
        let Some(pane) = self.panes.get(index) else {
            return false;
        };
        if !pane.collapsible {
            return false;
        }
        let Some(neighbour) = self.neighbour(index) else {
            return false;
        };
        if self.panes[index].collapsed {
            let room = self.panes[neighbour].size - self.panes[neighbour].min;
            let want = self.panes[index]
                .size
                .clamp(self.panes[index].min, self.panes[index].max);
            let take = want.min(room);
            if take < self.panes[index].min {
                return false;
            }
            self.panes[index].collapsed = false;
            self.panes[index].size = take;
            self.panes[neighbour].size -= take;
        } else {
            let freed = self.panes[index].size;
            let room = self.panes[neighbour].max - self.panes[neighbour].size;
            if freed > room {
                return false;
            }
            self.panes[index].collapsed = true;
            self.panes[neighbour].size += freed;
        }
        true
    }

    /// The sizes to save, one per pane.
    pub fn saved(&self) -> Vec<SavedPane> {
        self.panes
            .iter()
            .map(|p| SavedPane {
                size: p.size,
                collapsed: p.collapsed,
            })
            .collect()
    }

    /// Takes saved sizes back, one per pane, each clamped to its pane's limits; only a collapsible pane
    /// stays collapsed. Changes nothing and returns `false` when the count differs or a size is not a finite
    /// number (a file from another layout, or a hand-edited one).
    pub fn restore(&mut self, saved: &[SavedPane]) -> bool {
        if saved.len() != self.panes.len() || saved.iter().any(|s| !s.size.is_finite()) {
            return false;
        }
        for (pane, s) in self.panes.iter_mut().zip(saved) {
            pane.size = s.size.clamp(pane.min, pane.max);
            pane.collapsed = s.collapsed && pane.collapsible;
        }
        true
    }

    fn neighbour(&self, index: usize) -> Option<usize> {
        let after = (index + 1..self.panes.len()).find(|&i| !self.panes[i].collapsed);
        after.or_else(|| (0..index).rev().find(|&i| !self.panes[i].collapsed))
    }
}
