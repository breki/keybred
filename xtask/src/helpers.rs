use std::path::{Path, PathBuf};

/// Prefer the workspace above the current directory. Cached binaries can
/// retain another worktree's path, which is only a fallback outside a checkout.
pub fn workspace_root() -> PathBuf {
    let compiled_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask crate always lives under workspace root");
    let directory = std::env::current_dir().ok();
    workspace_root_from(directory.as_deref(), compiled_root).to_owned()
}

fn workspace_root_from<'a>(
    directory: Option<&'a Path>,
    compiled_root: &'a Path,
) -> &'a Path {
    directory
        .and_then(|directory| {
            directory.ancestors().find(|ancestor| {
                ancestor.join("Cargo.toml").is_file()
                    && ancestor.join("xtask/Cargo.toml").is_file()
                    && ancestor.join("crates/keybred/Cargo.toml").is_file()
            })
        })
        .unwrap_or(compiled_root)
}

/// Keybred's settings for the published shared quality gates.
pub fn tasks_config() -> rustbase_xtask::Config {
    rustbase_xtask::Config::for_project("keybred", workspace_root())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_root_contains_cargo_toml() {
        let root = workspace_root();
        assert!(
            root.join("Cargo.toml").is_file(),
            "workspace root should contain Cargo.toml: {}",
            root.display()
        );
    }

    #[test]
    fn active_checkout_overrides_the_compiled_root() {
        let root = workspace_root();
        let nested = root.join("crates/keybred");
        let compiled = root.join("other-worktree");
        assert_eq!(
            workspace_root_from(Some(&nested), &compiled),
            root.as_path(),
        );
        assert_eq!(workspace_root_from(None, &compiled), compiled);
    }
}
