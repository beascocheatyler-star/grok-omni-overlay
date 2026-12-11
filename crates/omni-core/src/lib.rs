//! Shared pieces for the Grok Omni overlay app and the `omni-agent` CLI:
//! - [`config`]: one TOML file at `~/.config/grok-omni/config.toml`
//! - [`vault`]: named tokens stored only in the OS keychain (macOS Keychain)

pub mod config;
pub mod vault;

pub use config::Config;
pub use vault::{Token, TokenKind, Vault};
