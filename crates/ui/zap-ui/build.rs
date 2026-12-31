//! GPUI on X11 links `-lxkbcommon-x11`. Some machines have only the runtime library
//! (`libxkbcommon-x11.so.0`) and not the dev package's `libxkbcommon-x11.so` symlink; then the link name is
//! provided from OUT_DIR. With the dev package installed (CI) this does nothing.
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let system = Path::new("/usr/lib/x86_64-linux-gnu");
    let target = std::env::var("TARGET").unwrap_or_default();
    if !target.contains("linux") || system.join("libxkbcommon-x11.so").exists() {
        return;
    }
    let runtime = system.join("libxkbcommon-x11.so.0");
    if !runtime.exists() {
        return;
    }
    let Ok(out) = std::env::var("OUT_DIR") else {
        return;
    };
    let link = Path::new(&out).join("libxkbcommon-x11.so");
    let _ = std::fs::remove_file(&link);
    #[cfg(unix)]
    if std::os::unix::fs::symlink(&runtime, &link).is_ok() {
        println!("cargo:rustc-link-search=native={out}");
    }
}
