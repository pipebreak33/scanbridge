// 32-bit Windows decorates DS_Entry as DS_Entry@20; scanning programs look it up undecorated.
fn main() {
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    if os == "windows" && arch == "x86" {
        println!("cargo:rustc-cdylib-link-arg=-Wl,--kill-at");
    }
}
