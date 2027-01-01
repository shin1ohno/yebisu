//! Places: rectangles in the window and cells of the terminal.
use serde::{Deserialize, Serialize};

/// A rectangle in window points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    /// A rectangle without a size stands for a place nobody knows.
    pub fn is_empty(&self) -> bool {
        self.w <= 0.0 || self.h <= 0.0
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }
    /// Whether the two share more than `slack` points in both directions.
    pub fn overlaps(&self, other: &Self, slack: f32) -> bool {
        let wide = self.right().min(other.right()) - self.x.max(other.x);
        let high = self.bottom().min(other.bottom()) - self.y.max(other.y);
        wide > slack && high > slack
    }
    /// Whether `other` lies inside, with `slack` points allowed on each side.
    pub fn holds(&self, other: &Self, slack: f32) -> bool {
        other.x >= self.x - slack
            && other.y >= self.y - slack
            && other.right() <= self.right() + slack
            && other.bottom() <= self.bottom() + slack
    }
    /// Whether the corners agree within `slack` points.
    pub fn near(&self, other: &Self, slack: f32) -> bool {
        (self.x - other.x).abs() <= slack
            && (self.y - other.y).abs() <= slack
            && (self.right() - other.right()).abs() <= slack
            && (self.bottom() - other.bottom()).abs() <= slack
    }
}

/// A width and a height in points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Size {
    pub w: f32,
    pub h: f32,
}

/// A cell of the terminal. Row and column count from 0 on the whole painted
/// grid, not inside the pane, so a place in the neighbour pane differs from
/// every place in this one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    pub pane: String,
    pub row: u16,
    pub column: u16,
}

/// Where a practice host printed a block of text: its first cell, counted as
/// in [`Cell`], and how many columns its pane has from there to wrap at.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spot {
    pub pane: String,
    pub row: u16,
    pub column: u16,
    pub columns: u16,
    /// The text itself, from that cell on, as far as the pane shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Cells of one row, counted as in [`Cell`]: `[row, first, last]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cells(pub u16, pub u16, pub u16);
