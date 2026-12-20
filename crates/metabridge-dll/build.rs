use std::env;

fn main() {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();

    // On 32-bit MinGW (MT4 cross-compile from Linux), `extern "system"` (stdcall)
    // decorates exports with `@N` unless `--kill-at` is passed. On modern
    // `i686-pc-windows-msvc`, rustc already generates undecorated exports.
    if target_os == "windows" && target_arch == "x86" && target_env == "gnu" {
        println!("cargo:rustc-cdylib-link-arg=-Wl,--kill-at");
    }
}
