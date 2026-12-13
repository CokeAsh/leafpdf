// Cargo invokes the system Objective-C compiler only on macOS.
use std::{env, path::PathBuf, process::Command};

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap() != "macos" { return; }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").unwrap().as_str() {
        "aarch64" => "arm64",
        "x86_64" => "x86_64",
        _ => panic!("Unsupported Mac architecture"),
    };
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let obj = out.join("apple.o");
    println!("cargo:rerun-if-changed=src/apple.m");
    assert!(Command::new("xcrun").args(["clang","-arch",arch,"-fobjc-arc","-fblocks",
        "-O2","-c","src/apple.m","-o"]).arg(&obj).status().unwrap().success());
    assert!(Command::new("xcrun").args(["ar","rcs"]).arg(out.join("libleafapple.a"))
        .arg(obj).status().unwrap().success());
    println!("cargo:rustc-link-search=native={}",out.display());
    println!("cargo:rustc-link-lib=static=leafapple");
    for framework in ["Foundation","CoreGraphics","PDFKit"] {
        println!("cargo:rustc-link-lib=framework={framework}");
    }
    println!("cargo:rustc-link-lib=objc");
}
