//! Tables: spans expanded to empty cells, so a column is the same column in every row.

use super::convert::{ends_a_paragraph, styled, Reader};
use super::runs::Format;
use super::style;
use super::tree::{Element, Node, NodeId, Tree};
use super::Stopped;
use crate::model::{Block, Inline};
use crate::table::Align;
use crate::work::charge;

/// The widest span a cell may claim, as HTML itself limits it.
const MAX_COLUMN_SPAN: usize = 1000;

#[derive(Debug, Clone, Default)]
struct Cell {
    content: Vec<Inline>,
    /// The alignment the cell states, if it states one.
    align: Option<Align>,
}

type Row = Vec<Cell>;

/// A row as the HTML has it.
struct Source<'a> {
    cells: Vec<&'a Element>,
    format: Format,
    /// Which of the table's sections it is in. A cell reaches no further down than its own.
    section: usize,
}

/// What a table element holds, sorted by what it is.
#[derive(Default)]
struct Parts<'a> {
    captions: Vec<(&'a Element, Format)>,
    rows: Vec<Source<'a>>,
    /// What stands where only rows and cells may. A browser shows it before the table.
    strays: Vec<NodeId>,
    sections: usize,
    /// A cell found now belongs to the last row.
    in_row: bool,
}

impl<'a> Reader<'a> {
    /// `element` as a Markdown table, after its caption as a paragraph. The first row is
    /// the header, whatever the source called it.
    pub(super) fn table(
        &mut self,
        element: &Element,
        outer: &Format,
    ) -> Result<Vec<Block>, Stopped> {
        let mut out = Vec::new();
        let mut parts = Parts::default();
        self.sort(&element.children, outer, &mut parts);
        for (caption, format) in &parts.captions {
            let caption = self.line(&caption.children, format)?;
            if !caption.is_empty() {
                out.push(Block::Paragraph(caption));
            }
        }
        out.extend(self.nested(&parts.strays, outer)?);
        let mut grid = self.grid(&parts.rows)?;
        trim(&mut grid);
        let width = grid.iter().map(Vec::len).max().unwrap_or_default();
        if width == 0 {
            return Ok(out);
        }
        // What is spelled out or reached has been counted; this is the padding.
        let made: usize = grid.iter().map(Vec::len).sum();
        self.spend(grid.len().saturating_mul(width).saturating_sub(made))?;
        for row in &mut grid {
            row.resize_with(width, Cell::default);
        }
        let aligns = (0..width).map(|column| alignment(&grid, column)).collect();
        let mut rows = grid
            .into_iter()
            .map(|row| row.into_iter().map(|cell| cell.content).collect());
        out.push(Block::Table {
            aligns,
            head: rows.next().unwrap_or_default(),
            rows: rows.collect(),
        });
        Ok(out)
    }

    /// Sort `ids`, which are in a table, into `parts`. An element that is no part of a table
    /// is looked through for what is, unless it is a block of its own.
    fn sort(&self, ids: &[NodeId], outer: &Format, parts: &mut Parts<'a>) {
        let tree = self.tree;
        for &id in ids {
            let element = match tree.node(id) {
                Node::Text(text) => {
                    if !text.trim().is_empty() {
                        parts.strays.push(id);
                    }
                    continue;
                }
                Node::Element(element) => element,
            };
            let style = element.style();
            if style.hidden || Tree::is_skipped(element) {
                continue;
            }
            let format = styled(outer, &style);
            match element.name.as_str() {
                "caption" => parts.captions.push((element, format)),
                "td" | "th" => {
                    if !parts.in_row {
                        parts.start_row(outer.clone());
                    }
                    if let Some(row) = parts.rows.last_mut() {
                        row.cells.push(element);
                    }
                }
                "tr" => {
                    parts.start_row(format.clone());
                    self.sort(&element.children, &format, parts);
                    parts.in_row = false;
                }
                "thead" | "tbody" | "tfoot" => {
                    parts.start_section();
                    self.sort(&element.children, &format, parts);
                    parts.start_section();
                }
                name if name == "form"
                    || !ends_a_paragraph(name) && !element.children.is_empty() =>
                {
                    self.sort(&element.children, &format, parts);
                }
                _ => parts.strays.push(id),
            }
        }
    }

    /// Count `cells`, or lines of code in them, against the caller's node limit: neither is
    /// an element the HTML spelled out.
    pub(super) fn spend(&mut self, cells: usize) -> Result<(), Stopped> {
        charge(cells);
        self.cells = self.cells.saturating_add(cells);
        if self.cells > self.options.limits.nodes {
            return Err(Stopped::TooManyNodes);
        }
        Ok(())
    }

    fn grid(&mut self, rows: &[Source]) -> Result<Vec<Row>, Stopped> {
        let mut grid = Vec::with_capacity(rows.len());
        // For each column, how many more rows a cell above reaches down into.
        let mut reach: Vec<usize> = Vec::new();
        // The last row of each section.
        let mut last_of = vec![0; rows.last().map_or(0, |row| row.section + 1)];
        for (index, row) in rows.iter().enumerate() {
            last_of[row.section] = index;
        }
        for (index, row) in rows.iter().enumerate() {
            let rows_below = last_of[row.section].saturating_sub(index);
            let mut cells = Row::new();
            for cell in &row.cells {
                self.skip_reached(&mut cells, &mut reach)?;
                let across = span(cell, "colspan").clamp(1, MAX_COLUMN_SPAN);
                // Zero rows is as many as there are.
                let down = match span(cell, "rowspan") {
                    0 => rows_below,
                    rows => (rows - 1).min(rows_below),
                };
                self.spend(across)?;
                let first = cells.len();
                cells.push(self.cell(cell, &row.format)?);
                cells.resize_with(first + across, Cell::default);
                if reach.len() < cells.len() {
                    reach.resize(cells.len(), 0);
                }
                reach[first..]
                    .iter_mut()
                    .take(across)
                    .for_each(|r| *r = down);
            }
            // The row may stop short of a column a cell above reaches into, and that column
            // is one row nearer its end all the same.
            while let Some(down) = reach.get_mut(cells.len()) {
                *down = down.saturating_sub(1);
                self.spend(1)?;
                cells.push(Cell::default());
            }
            // So that the next row looks no further than the last column still reached.
            charge(reach.len());
            let reached = reach.iter().rposition(|down| *down > 0);
            reach.truncate(reached.map_or(0, |at| at + 1));
            grid.push(cells);
        }
        Ok(grid)
    }

    /// Add an empty cell for each column, from where the row has got to, that a cell above
    /// reaches into. Counted one by one, before it is made: a few bytes of `rowspan` reach
    /// every row below.
    fn skip_reached(&mut self, cells: &mut Row, reach: &mut [usize]) -> Result<(), Stopped> {
        while let Some(down) = reach.get_mut(cells.len()).filter(|down| **down > 0) {
            *down -= 1;
            self.spend(1)?;
            cells.push(Cell::default());
        }
        Ok(())
    }

    fn cell(&mut self, element: &Element, outer: &Format) -> Result<Cell, Stopped> {
        let style = element.style();
        let mut format = styled(outer, &style);
        // A header cell is its own emphasis, as a heading is.
        format.bold &= element.name == "td";
        Ok(Cell {
            content: self.line(&element.children, &format)?,
            align: style
                .align
                .or_else(|| style::align(element.attr("align").unwrap_or_default())),
        })
    }
}

impl Parts<'_> {
    fn start_row(&mut self, format: Format) {
        self.rows.push(Source {
            cells: Vec::new(),
            format,
            section: self.sections,
        });
        self.in_row = true;
    }

    fn start_section(&mut self) {
        self.sections += 1;
        self.in_row = false;
    }
}

/// A span attribute's value; anything unreadable is one.
fn span(cell: &Element, name: &str) -> usize {
    let stated = cell.attr(name).and_then(|v| v.trim().parse().ok());
    stated.unwrap_or(1)
}

/// Drop the empty rows at the bottom and the empty columns at the right, which a
/// spreadsheet's selection often takes in.
fn trim(grid: &mut Vec<Row>) {
    let is_empty = |cell: &Cell| cell.content.is_empty();
    while grid.last().is_some_and(|row| row.iter().all(is_empty)) {
        grid.pop();
    }
    let used = |row: &Row| {
        row.iter()
            .rposition(|c| !is_empty(c))
            .map_or(0, |at| at + 1)
    };
    let width = grid.iter().map(used).max().unwrap_or_default();
    for row in grid {
        row.truncate(width);
    }
}

/// A column's alignment: the one its cells below the header all state, or, when none of
/// them states any, the header's own.
fn alignment(grid: &[Row], column: usize) -> Align {
    let mut stated = grid
        .iter()
        .skip(1)
        .map(|row| &row[column])
        .filter(|cell| !cell.content.is_empty())
        .map(|cell| cell.align);
    let header = || grid.first().and_then(|row| row[column].align);
    let Some(first) = stated.next() else {
        return header().unwrap_or(Align::None);
    };
    if !stated.all(|align| align == first) {
        return Align::None;
    }
    first.or_else(header).unwrap_or(Align::None)
}
