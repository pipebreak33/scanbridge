// Bundles the Remote Desktop plugin (rdp-plugin/) and the scanner driver (twain-ds/, 32- and
// 64-bit), built first by build-windows.sh, into the Windows program so its installs can put them
// in place. Other builds don't carry them.
use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(rdp_plugin)");
    println!("cargo::rustc-check-cfg=cfg(twain_ds)");
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let windows = std::env::var("CARGO_CFG_TARGET_OS").map(|os| os == "windows").unwrap_or(false);
    let plugin = dir.join("rdp-plugin/target/x86_64-pc-windows-gnu/release/scanbridge_rdp.dll");
    let ds64 = dir.join("twain-ds/target/x86_64-pc-windows-gnu/release/scanbridge_ds.dll");
    let ds32 = dir.join("twain-ds/target/i686-pc-windows-gnu/release/scanbridge_ds.dll");
    for f in [&plugin, &ds64, &ds32] {
        println!("cargo:rerun-if-changed={}", f.display());
    }
    if windows && plugin.exists() {
        println!("cargo:rustc-cfg=rdp_plugin");
        println!("cargo:rustc-env=SCANBRIDGE_RDP_DLL={}", plugin.display());
    }
    if windows && ds64.exists() && ds32.exists() {
        println!("cargo:rustc-cfg=twain_ds");
        println!("cargo:rustc-env=SCANBRIDGE_DS64={}", ds64.display());
        println!("cargo:rustc-env=SCANBRIDGE_DS32={}", ds32.display());
    }
}
