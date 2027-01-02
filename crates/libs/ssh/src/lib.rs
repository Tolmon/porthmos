pub mod askpass;
mod certificate;
mod channel_io;
pub mod client;
mod connect;
mod discovery;
mod exec;
mod forward;
mod forwards;
mod jump;
mod prompt;
#[cfg(feature = "protocol")]
pub mod protocol;
mod proxy;
pub mod shell;
mod shell_channel;
pub mod ssh_config;
mod ssh_exec;
mod target;
#[cfg(feature = "testing")]
pub mod testing;
mod version;

pub use connect::{ConnectOptions, Session, connect, test_certificate_login};
pub use discovery::{DEFAULT_PORT, discover, identity_path, shell_command, try_shell_command};
pub use exec::{ExecChannel, ExecInput, Output, exec, open_exec};
pub use forward::SshForwarder;
pub use jump::jump_hops;
pub use porthmos_vfs::shell_quote;
pub use prompt::{Answer, PASSWORD_LABEL, Prompter, Question};
pub use shell_channel::{ShellChannel, ShellInput, ShellSize, open_command_stream, open_shell, open_shell_stream};
pub use ssh_exec::SshExec;
pub use target::Target;
