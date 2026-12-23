//! Shared code for the mabi-pack2 CLI and GUI.

pub mod common;
pub mod encryption;
pub mod extract;
pub mod list;
pub mod official;
pub mod pack;
pub mod salt_discovery;

#[cfg(test)]
mod tests;
