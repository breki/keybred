mod agent_activity;
mod agent_session;
mod agent_status;
mod bombyx;
pub mod desktop;
mod pane_layout;
mod preferences;
pub mod presentation;
mod projects;
pub mod session;
mod session_catalog;
pub mod terminal;
mod transcript;
mod updater;
mod workspace;

#[doc(hidden)]
pub use agent_activity::report_claude_activity;
#[doc(hidden)]
pub use agent_session::record_agent_session;
pub use agent_status::capture_agent_status;
#[doc(hidden)]
pub use updater::{hold_release_lock, release_update_helper};

/// Returns the version string from Cargo.toml.
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_is_not_empty() {
        assert_ne!(version(), "");
    }
}
