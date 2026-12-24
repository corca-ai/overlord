//! One window of the model: its panes in rows of columns.

use std::collections::HashMap;

#[derive(Clone)]
pub(super) struct Row {
    pub(super) height: u32,
    /// Pane number and width.
    pub(super) columns: Vec<(u32, u32)>,
}

pub(super) struct Window {
    pub(super) name: String,
    pub(super) width: u32,
    pub(super) height: u32,
    /// Panes in the order of their indices, which need not be their order on screen.
    pub(super) order: Vec<u32>,
    pub(super) rows: Vec<Row>,
    pub(super) active: u32,
    pub(super) zoomed: bool,
    pub(super) policy: String,
}

/// `total` cells shared by `count` neighbours with a border between each two.
pub(super) fn share(total: u32, count: usize) -> Vec<u32> {
    let count = count as u32;
    let room = total.saturating_sub(count - 1);
    (0..count).map(|i| room / count + u32::from(i < room % count)).collect()
}

impl Window {
    pub(super) fn new(pane: u32, name: &str, (width, height): (u32, u32)) -> Self {
        let mut window = Self {
            name: name.into(),
            width,
            height,
            order: vec![pane],
            rows: Vec::new(),
            active: pane,
            zoomed: false,
            policy: String::new(),
        };
        window.arrange(1);
        window
    }

    /// Lays the panes out in index order, `columns` to a row.
    pub(super) fn arrange(&mut self, columns: usize) {
        let lines: Vec<_> = self.order.chunks(columns).collect();
        self.rows = share(self.height, lines.len())
            .into_iter()
            .zip(lines)
            .map(|(height, panes)| Row {
                height,
                columns: panes.iter().copied().zip(share(self.width, panes.len())).collect(),
            })
            .collect();
        self.zoomed = false;
    }

    pub(super) fn layout(&mut self, name: &str, known: &HashMap<String, Vec<Row>>) -> Result<(), String> {
        match name {
            "even-horizontal" => self.arrange(self.order.len()),
            "tiled" => {
                let (mut rows, mut columns) = (1, 1);
                while rows * columns < self.order.len() {
                    rows += 1;
                    columns += usize::from(rows * columns < self.order.len());
                }
                self.arrange(columns);
            }
            saved => {
                self.rows = known.get(saved).ok_or("invalid layout")?.clone();
                // tmux fills a saved layout in index order, whichever panes it named.
                let mut panes = self.order.iter();
                for cell in self.rows.iter_mut().flat_map(|r| &mut r.columns) {
                    cell.0 = *panes.next().ok_or("have too few panes")?;
                }
                self.zoomed = false;
            }
        }
        Ok(())
    }

    /// Takes the change out of the last row and the last column.
    pub(super) fn resize(&mut self, width: u32, height: u32) {
        for row in &mut self.rows {
            let last = row.columns.last_mut().expect("a column");
            last.1 = (last.1 + width).saturating_sub(self.width).max(1);
        }
        let last = self.rows.last_mut().expect("a row");
        last.height = (last.height + height).saturating_sub(self.height).max(1);
        (self.width, self.height) = (width, height);
    }

    pub(super) fn resize_pane(&mut self, pane: u32, width: Option<u32>, height: Option<u32>) {
        let y = self
            .rows
            .iter()
            .position(|r| r.columns.iter().any(|c| c.0 == pane))
            .expect("a row");
        let columns = &mut self.rows[y].columns;
        let x = columns.iter().position(|c| c.0 == pane).expect("a column");
        if let Some(width) = width.filter(|_| columns.len() > 1) {
            let beside = if x + 1 < columns.len() { x + 1 } else { x - 1 };
            columns[beside].1 = (columns[beside].1 + columns[x].1).saturating_sub(width).max(1);
            columns[x].1 = width;
        }
        if let Some(height) = height.filter(|_| self.rows.len() > 1) {
            let beside = if y + 1 < self.rows.len() { y + 1 } else { y - 1 };
            self.rows[beside].height = (self.rows[beside].height + self.rows[y].height)
                .saturating_sub(height)
                .max(1);
            self.rows[y].height = height;
        }
    }

    pub(super) fn insert(&mut self, pane: u32, beside: u32, before: bool, below: bool) {
        let at = self.order.iter().position(|p| *p == beside).expect("a neighbour") + usize::from(!before);
        self.order.insert(at, pane);
        let y = self
            .rows
            .iter()
            .position(|r| r.columns.iter().any(|c| c.0 == beside))
            .expect("a row");
        if below {
            self.rows.insert(
                y + usize::from(!before),
                Row {
                    height: 1,
                    columns: vec![(pane, self.width)],
                },
            );
        } else {
            let columns = &mut self.rows[y].columns;
            let x = columns.iter().position(|c| c.0 == beside).expect("a column");
            columns.insert(x + usize::from(!before), (pane, 1));
        }
        self.even_out();
    }

    pub(super) fn remove(&mut self, pane: u32) {
        self.order.retain(|p| *p != pane);
        for row in &mut self.rows {
            row.columns.retain(|c| c.0 != pane);
        }
        self.rows.retain(|r| !r.columns.is_empty());
        if self.active == pane {
            self.active = self.order.first().copied().unwrap_or(0);
        }
        self.even_out();
    }

    pub(super) fn even_out(&mut self) {
        self.zoomed = false;
        if self.rows.is_empty() {
            return;
        }
        let heights = share(self.height, self.rows.len());
        for (row, height) in self.rows.iter_mut().zip(heights) {
            row.height = height;
            let widths = share(self.width, row.columns.len());
            for (cell, width) in row.columns.iter_mut().zip(widths) {
                cell.1 = width;
            }
        }
    }

    /// Pane number, left, top, width and height of every pane, as laid out unzoomed.
    pub(super) fn cells(&self) -> Vec<(u32, u32, u32, u32, u32)> {
        let (mut out, mut top) = (Vec::new(), 0);
        for row in &self.rows {
            let mut left = 0;
            for (pane, width) in &row.columns {
                out.push((*pane, left, top, *width, row.height));
                left += width + 1;
            }
            top += row.height + 1;
        }
        out
    }

    /// Left, top, width and height of a pane as shown: a zoomed one fills the window.
    pub(super) fn place(&self, pane: u32) -> (u32, u32, u32, u32) {
        if self.zoomed && self.active == pane {
            return (0, 0, self.width, self.height);
        }
        let cells = self.cells();
        let (_, left, top, width, height) = cells.iter().find(|c| c.0 == pane).expect("a cell");
        (*left, *top, *width, *height)
    }

    pub(super) fn layout_name(&self) -> String {
        let cells = self
            .cells()
            .iter()
            .map(|(p, x, y, w, h)| format!("{w}x{h},{x},{y},{p}"))
            .collect::<Vec<_>>();
        if let [only] = &cells[..] {
            return format!("fake,{only}");
        }
        format!("fake,{}x{},0,0{{{}}}", self.width, self.height, cells.join(","))
    }

    pub(super) fn swap(&mut self, a: u32, b: u32) {
        let other = |p: u32| {
            if p == a {
                b
            } else if p == b {
                a
            } else {
                p
            }
        };
        self.order.iter_mut().for_each(|p| *p = other(*p));
        self.rows
            .iter_mut()
            .flat_map(|r| &mut r.columns)
            .for_each(|c| c.0 = other(c.0));
        self.zoomed = false;
    }
}
