/// The size of a terminal in cells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TermSize {
    /// Number of columns.
    pub columns: u16,
    /// Number of rows.
    pub rows: u16,
}

impl TermSize {
    /// The widest size a terminal accepts.
    pub const MAX_COLUMNS: u16 = 512;
    /// The tallest size a terminal accepts.
    pub const MAX_ROWS: u16 = 256;

    /// A size with both sides forced into the accepted range.
    pub fn clamped(columns: u16, rows: u16) -> Self {
        Self { columns: columns.clamp(1, Self::MAX_COLUMNS), rows: rows.clamp(1, Self::MAX_ROWS) }
    }
}
