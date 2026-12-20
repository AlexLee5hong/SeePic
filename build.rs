//! 将 SeePic 的应用图标嵌入 Windows 可执行文件资源。
//!
//! - windows-gnu 目标：调用 MSYS2 / MinGW 的 `windres` 生成 COFF 资源对象；
//! - windows-msvc 目标：调用 Windows SDK 的 `rc.exe` 生成 `.res`。
//! 其它平台不嵌入 exe 图标，窗口图标仍由 `src/main.rs` 在运行时设置。

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/seepic.rc");
    println!("cargo:rerun-if-changed=assets/seepic.ico");

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let assets_dir = manifest_dir.join("assets");
    let rc_file = assets_dir.join("seepic.rc");
    let res_file = out_dir.join("seepic.res");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let status = if target_env == "msvc" {
        let rc_exe = env::var("RC").unwrap_or_else(|_| "rc.exe".to_owned());
        Command::new(rc_exe)
            .arg("/nologo")
            .arg("/I")
            .arg(&assets_dir)
            .arg("/fo")
            .arg(&res_file)
            .arg(&rc_file)
            .status()
    } else {
        let windres = env::var("WINDRES").unwrap_or_else(|_| "windres".to_owned());
        Command::new(windres)
            .arg("-O")
            .arg("coff")
            .arg("-I")
            .arg(&assets_dir)
            .arg("-i")
            .arg(&rc_file)
            .arg("-o")
            .arg(&res_file)
            .status()
    };

    match status {
        Ok(s) if s.success() => {}
        Ok(s) => panic!("无法编译 Windows 图标资源（资源编译器退出码 {s}）"),
        Err(e) => panic!("无法启动 Windows 资源编译器：{e}"),
    }

    // 仅链接进二进制目标，不影响单元测试等其它产物。
    println!("cargo:rustc-link-arg-bins={}", res_file.display());
}
