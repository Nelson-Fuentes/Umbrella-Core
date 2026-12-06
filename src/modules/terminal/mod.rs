mod application;
mod domain;
mod infrastructure;

pub use application::{TerminalService, TerminalTab};

impl Default for TerminalService {
    fn default() -> Self {
        Self::new(Box::new(infrastructure::portable_pty_adapter::PortablePty))
    }
}
