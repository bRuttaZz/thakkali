// SPDX-License-Identifier: GPL-3.0-or-later
fn main() {
    println!("cargo:rerun-if-changed=src/tts_guard.cpp");
    cc::Build::new().cpp(true).file("src/tts_guard.cpp").compile("tts_guard");
    println!("cargo:rustc-link-arg-bins=-Wl,--wrap=SherpaOnnxOfflineTtsGenerateWithConfig");
    if std::env::var_os("CARGO_FEATURE_SHARED").is_some() {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN:$ORIGIN/lib");
    }
}
