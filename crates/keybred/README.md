# Keybred

Application library and CLI for a keyboard-first Rust desktop terminal.
The GPUI proof of concept includes a headless Alacritty model and native
PTY adapter. Basic Linux shell input/output works; rendering and window
control fixes still need native interaction checks. Windows is unverified.

```bash
cargo run -p keybred -- --help
```

See the [workspace README](https://github.com/breki/keybred#readme) for
setup and the product brief. The application version comes from this
crate's Cargo.toml. Licensed under MIT; see the workspace LICENSE.
