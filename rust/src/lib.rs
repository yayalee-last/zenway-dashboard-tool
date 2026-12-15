//! ZenTao REST v1 operations shared by the desktop application and MCP.

mod actions;
mod client;
mod details;
mod report;
mod scan;
mod settings;

pub use client::{Config, Zentao};
pub use report::Kind;
pub use settings::{default_config_path, load_config, read_settings, save_settings};
