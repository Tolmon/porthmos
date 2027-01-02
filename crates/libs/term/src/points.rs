/// A cell position on the visible screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewPoint {
    /// Row, from 0 at the top.
    pub row: u16,
    /// Column, from 0 at the left.
    pub column: u16,
}

/// A cell position in the whole buffer, history included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GridPoint {
    /// Line; 0 is the top of the screen at the bottom of the history, and negative lines are in the history.
    pub line: i32,
    /// Column, from 0 at the left.
    pub column: u16,
}

/// The half of a cell a selection starts or ends on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The left half.
    Left,
    /// The right half.
    Right,
}

/// How a selection grows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionKind {
    /// Character by character.
    Simple,
    /// Whole words.
    Words,
    /// Whole lines.
    Lines,
    /// A rectangle.
    Block,
}

/// The direction of a search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchDirection {
    /// Towards newer output.
    Forward,
    /// Towards older output.
    Backward,
}

/// A found piece of text; both ends are included.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    /// The first cell.
    pub start: GridPoint,
    /// The last cell.
    pub end: GridPoint,
}
