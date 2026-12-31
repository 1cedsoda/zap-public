use core::cmp::Ordering;
use std::collections::BTreeSet;

use crate::i18n::Text;
use crate::theme::Rgba;
use gpui::SharedString;

/// Horizontal alignment of a column's cells.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    End,
}

/// A column of a table.
#[derive(Clone, Debug, PartialEq)]
pub struct Column {
    pub title: Text,
    /// Width in logical pixels.
    pub width: f32,
    pub min_width: f32,
    pub sortable: bool,
    pub align: Align,
}

impl Column {
    pub fn new(title: impl Into<Text>, width: f32) -> Column {
        Column {
            title: title.into(),
            width,
            min_width: 40.0,
            sortable: true,
            align: Align::Start,
        }
    }

    pub fn align_end(mut self) -> Column {
        self.align = Align::End;
        self
    }

    pub fn unsortable(mut self) -> Column {
        self.sortable = false;
        self
    }

    pub fn min_width(mut self, min_width: f32) -> Column {
        self.min_width = min_width;
        self.width = self.width.max(min_width);
        self
    }
}

/// What a cell sorts by.
#[derive(Clone, Debug, PartialEq)]
pub enum SortKey {
    /// Natural order: digit runs compare as numbers (`R2` before `R10`), letters case-insensitively.
    Text(SharedString),
    Number(f64),
    /// Sorts after every other key in ascending order (unknown values).
    None,
}

/// A cell: the text shown and the key it sorts by.
#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub text: SharedString,
    pub key: SortKey,
    /// Its colour, where that says something.
    pub tint: Option<Rgba>,
}

impl Cell {
    pub fn text(text: impl Into<SharedString>) -> Cell {
        let text = text.into();
        Cell {
            key: SortKey::Text(text.clone()),
            text,
            tint: None,
        }
    }

    /// A cell showing `text` that sorts by `value` (`10kΩ` by 10000).
    pub fn number(text: impl Into<SharedString>, value: f64) -> Cell {
        Cell {
            text: text.into(),
            key: SortKey::Number(value),
            tint: None,
        }
    }

    pub fn tinted(self, tint: Option<Rgba>) -> Cell {
        Cell { tint, ..self }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortDirection {
    Ascending,
    Descending,
}

/// Which keys were held during a click on a row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectModifiers {
    /// Extends the selection from the anchor (shift).
    pub range: bool,
    /// Adds or removes one row (ctrl or cmd).
    pub toggle: bool,
}

/// The data and view state of a table: columns, rows, sort order and selection. Rows are addressed by
/// their index in `rows` ("row id"); the display order is [`TableModel::order`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableModel {
    columns: Vec<Column>,
    rows: Vec<Vec<Cell>>,
    sort: Option<(usize, SortDirection)>,
    order: Vec<usize>,
    selected: BTreeSet<usize>,
    anchor: Option<usize>,
    /// The row keyboard navigation starts from (display position).
    cursor: Option<usize>,
}

impl TableModel {
    pub fn new(columns: Vec<Column>, rows: Vec<Vec<Cell>>) -> TableModel {
        let order = (0..rows.len()).collect();
        TableModel {
            columns,
            rows,
            sort: None,
            order,
            selected: BTreeSet::new(),
            anchor: None,
            cursor: None,
        }
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    pub fn rows(&self) -> &[Vec<Cell>] {
        &self.rows
    }

    /// Row ids in display order.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    pub fn sort(&self) -> Option<(usize, SortDirection)> {
        self.sort
    }

    /// Replaces the rows, keeps the sort, clears the selection.
    pub fn set_rows(&mut self, rows: Vec<Vec<Cell>>) {
        self.rows = rows;
        self.selected.clear();
        self.anchor = None;
        self.cursor = None;
        self.apply_sort();
    }

    /// Click on a column header: ascending, then descending, then unsorted.
    pub fn cycle_sort(&mut self, column: usize) {
        if !self.columns.get(column).is_some_and(|c| c.sortable) {
            return;
        }
        self.sort = match self.sort {
            Some((c, SortDirection::Ascending)) if c == column => Some((column, SortDirection::Descending)),
            Some((c, SortDirection::Descending)) if c == column => None,
            _ => Some((column, SortDirection::Ascending)),
        };
        self.apply_sort();
    }

    pub fn set_sort(&mut self, sort: Option<(usize, SortDirection)>) {
        self.sort = sort.filter(|(c, _)| *c < self.columns.len());
        self.apply_sort();
    }

    fn apply_sort(&mut self) {
        let cursor_row = self.cursor.and_then(|p| self.order.get(p).copied());
        self.order = (0..self.rows.len()).collect();
        if let Some((column, direction)) = self.sort {
            let rows = &self.rows;
            // Stable: equal keys keep their data order in both directions.
            self.order.sort_by(|&a, &b| {
                let ka = rows[a].get(column).map(|c| &c.key).unwrap_or(&SortKey::None);
                let kb = rows[b].get(column).map(|c| &c.key).unwrap_or(&SortKey::None);
                let ord = compare_keys(ka, kb);
                match direction {
                    SortDirection::Ascending => ord,
                    SortDirection::Descending => ord.reverse(),
                }
            });
        }
        self.cursor = cursor_row.and_then(|row| self.order.iter().position(|&r| r == row));
    }

    /// Changes the width of `column` by `delta`, not below its minimum. Returns the new width.
    pub fn resize_column(&mut self, column: usize, delta: f32) -> f32 {
        match self.columns.get_mut(column) {
            Some(c) => {
                c.width = (c.width + delta).max(c.min_width);
                c.width
            }
            None => 0.0,
        }
    }

    pub fn is_selected(&self, row: usize) -> bool {
        self.selected.contains(&row)
    }

    /// Selected row ids in ascending order.
    pub fn selection(&self) -> Vec<usize> {
        self.selected.iter().copied().collect()
    }

    /// Display position of the keyboard cursor.
    pub fn cursor(&self) -> Option<usize> {
        self.cursor
    }

    /// A click on the row at display position `position`.
    pub fn click(&mut self, position: usize, modifiers: SelectModifiers) {
        let Some(&row) = self.order.get(position) else {
            return;
        };
        if modifiers.range {
            let anchor = self
                .anchor
                .and_then(|a| self.order.iter().position(|&r| r == a))
                .unwrap_or(position);
            let (lo, hi) = if anchor <= position {
                (anchor, position)
            } else {
                (position, anchor)
            };
            if !modifiers.toggle {
                self.selected.clear();
            }
            self.selected.extend(self.order[lo..=hi].iter().copied());
        } else if modifiers.toggle {
            if !self.selected.remove(&row) {
                self.selected.insert(row);
            }
            self.anchor = Some(row);
        } else {
            self.selected.clear();
            self.selected.insert(row);
            self.anchor = Some(row);
        }
        self.cursor = Some(position);
    }

    /// Moves the cursor by `delta` rows (clamped) and selects that row; with `extend` the selection grows
    /// from the anchor instead.
    pub fn move_cursor(&mut self, delta: isize, extend: bool) {
        if self.order.is_empty() {
            return;
        }
        let last = self.order.len() - 1;
        let next = match self.cursor {
            None => {
                if delta < 0 {
                    last
                } else {
                    0
                }
            }
            Some(p) => p.saturating_add_signed(delta).min(last),
        };
        self.click(
            next,
            SelectModifiers {
                range: extend,
                toggle: false,
            },
        );
    }

    pub fn select_all(&mut self) {
        self.selected = (0..self.rows.len()).collect();
    }

    pub fn clear_selection(&mut self) {
        self.selected.clear();
        self.anchor = None;
    }
}

/// Total order on sort keys: numbers before text, text in natural order, `None` last.
pub fn compare_keys(a: &SortKey, b: &SortKey) -> Ordering {
    match (a, b) {
        (SortKey::Number(x), SortKey::Number(y)) => x.total_cmp(y),
        (SortKey::Text(x), SortKey::Text(y)) => natural_cmp(x, y),
        (SortKey::Number(_), _) => Ordering::Less,
        (_, SortKey::Number(_)) => Ordering::Greater,
        (SortKey::Text(_), SortKey::None) => Ordering::Less,
        (SortKey::None, SortKey::Text(_)) => Ordering::Greater,
        (SortKey::None, SortKey::None) => Ordering::Equal,
    }
}

/// Natural string order: runs of ASCII digits compare by value, other characters case-insensitively, then
/// the exact strings break ties so the order is total.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return a.cmp(b),
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(cx), Some(cy)) if cx.is_ascii_digit() && cy.is_ascii_digit() => {
                let take = |it: &mut core::iter::Peekable<core::str::Chars<'_>>| {
                    let mut digits = String::new();
                    while let Some(&c) = it.peek() {
                        if !c.is_ascii_digit() {
                            break;
                        }
                        digits.push(c);
                        it.next();
                    }
                    digits
                };
                let (dx, dy) = (take(&mut x), take(&mut y));
                let (tx, ty) = (dx.trim_start_matches('0'), dy.trim_start_matches('0'));
                let ord = tx.len().cmp(&ty.len()).then_with(|| tx.cmp(ty));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(cx), Some(cy)) => {
                let ord = cx.to_lowercase().cmp(cy.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                x.next();
                y.next();
            }
        }
    }
}
