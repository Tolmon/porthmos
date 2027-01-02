mod answers;
mod fake_protocol;
mod record;

pub use answers::{Answers, answers};
pub use fake_protocol::FakeProtocol;
pub use record::{Recorded, exec_error};

#[cfg(test)]
mod tests;
