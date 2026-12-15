fn main() {
    println!("cargo::rerun-if-changed=assets/keybred.rc");
    println!("cargo::rerun-if-changed=assets/keybred.ico");
    #[cfg(target_os = "windows")]
    embed_resource::compile("assets/keybred.rc", embed_resource::NONE)
        .manifest_optional()
        .expect("embed the Keybred window icon");
}
