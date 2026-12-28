//! Runs one command in a local shell and prints the final screen.

use porthmos_term::{LocalShell, TermSize, TerminalConfig, TerminalEvent, TerminalSession, spawn_local};

#[tokio::main]
async fn main() -> std::io::Result<()> {
    let size = TermSize::clamped(80, 24);
    let transport = spawn_local(&LocalShell::default(), size)?;
    let (session, mut events) = TerminalSession::spawn(transport, size, TerminalConfig::default());

    session.write(b"echo hello\r".to_vec());
    session.write(b"exit\r".to_vec());
    while let Some(event) = events.recv().await {
        if matches!(event, TerminalEvent::Exited(_)) {
            break;
        }
    }

    let snapshot = session.snapshot();
    for row in 0..snapshot.size.rows {
        println!("{}", snapshot.row_text(row));
    }
    Ok(())
}
