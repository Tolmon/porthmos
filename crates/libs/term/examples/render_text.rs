//! Draws a snapshot as text, the way a GUI would walk its cells.

use porthmos_term::{CellWidth, Style, TermSize, Terminal, TerminalConfig};

fn main() {
    let mut terminal = Terminal::new(TermSize::clamped(40, 4), TerminalConfig::default());
    terminal.feed(b"plain \x1b[1mbold\x1b[0m\r\nsecond line");

    let snapshot = terminal.snapshot();
    for row in snapshot.cells.chunks(usize::from(snapshot.size.columns)) {
        // a wide character covers the spacer cell after it
        for cell in row.iter().filter(|cell| cell.width != CellWidth::Spacer) {
            if cell.style.contains(Style::BOLD) {
                print!("\x1b[1m{}\x1b[0m", cell.character);
            } else {
                print!("{}", cell.character);
            }
        }
        println!();
    }
}
