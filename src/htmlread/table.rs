//! Tables: spans expanded to empty cells, so a column is the same column in every row.

use super::convert::{styled, Reader};
use super::runs::Format;
use super::style;
use super::tree::{Element, Node, NodeId};
use super::Stopped;
use crate::export::{Align, Block, Inline};

/// The widest span a cell may claim, as HTML itself limits it.
const MAX_COLUMN_SPAN: usize = 1000;

#[derive(Debug, Clone, Default)]
struct Cell {
    content: Vec<Inline>,
    /// The alignment the cell states, if it states one.
    align: Option<Align>,
}

type Row = Vec<Cell>;

impl<'a> Reader<'a> {
    /// `element` as a Markdown table, after its caption as a paragraph. The first row is
    /// the header, whatever the source called it.
    pub(super) fn table(
        &mut self,
        element: &Element,
        outer: &Format,
    ) -> Result<Vec<Block>, Stopped> {
        let mut out = Vec::new();
        let mut rows: Vec<&Element> = Vec::new();
        for part in self.elements(&element.children) {
            match part.name.as_str() {
                "caption" => {
                    let caption = self.line(&part.children, outer)?;
                    if !caption.is_empty() {
                        out.push(Block::Paragraph(caption));
                    }
                }
                "tr" => rows.push(part),
                _ => rows.extend(
                    self.elements(&part.children)
                        .into_iter()
                        .filter(|e| e.name == "tr"),
                ),
            }
        }
        let mut grid = self.grid(&rows, outer)?;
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

    fn elements(&self, ids: &[NodeId]) -> Vec<&'a Element> {
        let tree = self.tree;
        ids.iter()
            .filter_map(|&id| match tree.node(id) {
                Node::Element(e) => Some(e),
                Node::Text(_) => None,
            })
            .collect()
    }

    /// Count `cells`, or lines of code in them, against the caller's node limit: neither is
    /// an element the HTML spelled out.
    pub(super) fn spend(&mut self, cells: usize) -> Result<(), Stopped> {
        self.cells = self.cells.saturating_add(cells);
        if self.cells > self.options.limits.nodes {
            return Err(Stopped::TooManyNodes);
        }
        Ok(())
    }

    fn grid(&mut self, rows: &[&Element], outer: &Format) -> Result<Vec<Row>, Stopped> {
        let mut grid = Vec::with_capacity(rows.len());
        // For each column, how many more rows a cell above reaches down into.
        let mut reach: Vec<usize> = Vec::new();
        for (index, row) in rows.iter().enumerate() {
            let rows_below = rows.len() - index - 1;
            let mut cells = Row::new();
            let outer = &styled(outer, &style::parse(row.attr("style").unwrap_or_default()));
            for cell in self.elements(&row.children) {
                if !matches!(cell.name.as_str(), "td" | "th") {
                    continue;
                }
                self.skip_reached(&mut cells, &mut reach)?;
                let across = span(cell, "colspan").min(MAX_COLUMN_SPAN);
                let down = (span(cell, "rowspan") - 1).min(rows_below);
                self.spend(across)?;
                let first = cells.len();
                cells.push(self.cell(cell, outer)?);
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
        let style = style::parse(element.attr("style").unwrap_or_default());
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

/// A span attribute's value; anything unreadable is one.
fn span(cell: &Element, name: &str) -> usize {
    let stated = cell.attr(name).and_then(|v| v.trim().parse().ok());
    stated.unwrap_or(1).max(1)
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
