use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::oneshot,
};

use crate::TermSize;

/// A function that tells the other side the new size.
pub type ResizeFn = Box<dyn Fn(TermSize) + Send + Sync>;

/// The byte streams of a program, wherever it runs.
pub struct Transport {
    /// Output of the program.
    pub reader: Box<dyn AsyncRead + Send + Unpin>,
    /// Input of the program.
    pub writer: Box<dyn AsyncWrite + Send + Unpin>,
    /// Called when the terminal is resized.
    pub resize: ResizeFn,
    /// Resolves with the exit status once the program ended; `None` if unknown.
    pub exit: oneshot::Receiver<Option<u32>>,
}
