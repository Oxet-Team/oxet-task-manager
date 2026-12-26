//! Lets AI tools the person already uses customize Oxet, once they turn that
//! on. See `docs/adr/0005-ai-tools.md`.
//!
//! An AI tool starts `oxet-task-manager.exe --mcp` and talks to it through
//! [`protocol`]. That passes each request to the open Oxet through [`link`],
//! which reads it with [`tools`] and answers with [`describe`].

pub mod describe;
#[cfg(windows)]
pub mod link;
#[cfg(windows)]
pub mod protocol;
pub mod tools;

/// Answer an AI tool on standard input and output until it closes them.
#[cfg(windows)]
pub fn run() -> std::io::Result<()> {
    protocol::serve(
        std::io::stdin().lock(),
        std::io::stdout().lock(),
        &mut link::Link::default(),
    )
}
