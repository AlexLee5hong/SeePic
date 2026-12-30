//! 构建脚本：
//! - 编译仓库内置的 LibRaw（`third_party/libraw`）静态库 + C ABI 桥接层，供 RAW 解码使用；
//! - 将 SeePic 的应用图标嵌入 Windows 可执行文件资源。
//!
//! 图标嵌入：
//! - windows-gnu 目标：调用 MSYS2 / MinGW 的 `windres` 生成 COFF 资源对象；
//! - windows-msvc 目标：调用 Windows SDK 的 `rc.exe` 生成 `.res`。
//! 其它平台不嵌入 exe 图标，窗口图标仍由 `src/main.rs` 在运行时设置。

use std::env;
use std::path::PathBuf;
use std::process::Command;

/// LibRaw 0.22.x 的 C++ 源文件（与官方 Makefile.am 的 `lib_libraw_a_SOURCES` 一致；
/// 不编译 DNG SDK / RawSpeed / 占位 `*_ph.cpp`）。
const LIBRAW_SOURCES: &[&str] = &[
    "src/decoders/canon_600.cpp",
    "src/decoders/crx.cpp",
    "src/decoders/pana8.cpp",
    "src/decoders/decoders_dcraw.cpp",
    "src/decoders/sonycc.cpp",
    "src/decompressors/losslessjpeg.cpp",
    "src/decoders/decoders_libraw_dcrdefs.cpp",
    "src/decoders/olympus14.cpp",
    "src/decoders/decoders_libraw.cpp",
    "src/decoders/dng.cpp",
    "src/decoders/fp_dng.cpp",
    "src/decoders/fuji_compressed.cpp",
    "src/decoders/generic.cpp",
    "src/decoders/kodak_decoders.cpp",
    "src/decoders/load_mfbacks.cpp",
    "src/decoders/smal.cpp",
    "src/decoders/unpack_thumb.cpp",
    "src/decoders/unpack.cpp",
    "src/demosaic/aahd_demosaic.cpp",
    "src/demosaic/ahd_demosaic.cpp",
    "src/demosaic/dcb_demosaic.cpp",
    "src/demosaic/dht_demosaic.cpp",
    "src/demosaic/misc_demosaic.cpp",
    "src/demosaic/xtrans_demosaic.cpp",
    "src/integration/dngsdk_glue.cpp",
    "src/integration/rawspeed_glue.cpp",
    "src/metadata/adobepano.cpp",
    "src/metadata/canon.cpp",
    "src/metadata/ciff.cpp",
    "src/metadata/cr3_parser.cpp",
    "src/metadata/epson.cpp",
    "src/metadata/exif_gps.cpp",
    "src/metadata/fuji.cpp",
    "src/metadata/hasselblad_model.cpp",
    "src/metadata/identify.cpp",
    "src/metadata/identify_tools.cpp",
    "src/metadata/kodak.cpp",
    "src/metadata/leica.cpp",
    "src/metadata/makernotes.cpp",
    "src/metadata/mediumformat.cpp",
    "src/metadata/minolta.cpp",
    "src/metadata/misc_parsers.cpp",
    "src/metadata/nikon.cpp",
    "src/metadata/normalize_model.cpp",
    "src/metadata/olympus.cpp",
    "src/metadata/p1.cpp",
    "src/metadata/pentax.cpp",
    "src/metadata/samsung.cpp",
    "src/metadata/sony.cpp",
    "src/metadata/tiff.cpp",
    "src/postprocessing/aspect_ratio.cpp",
    "src/postprocessing/dcraw_process.cpp",
    "src/postprocessing/mem_image.cpp",
    "src/postprocessing/postprocessing_aux.cpp",
    "src/postprocessing/postprocessing_utils.cpp",
    "src/postprocessing/postprocessing_utils_dcrdefs.cpp",
    "src/preprocessing/ext_preprocess.cpp",
    "src/preprocessing/raw2image.cpp",
    "src/preprocessing/subtract_black.cpp",
    "src/tables/cameralist.cpp",
    "src/tables/colorconst.cpp",
    "src/tables/colordata.cpp",
    "src/tables/wblists.cpp",
    "src/utils/curves.cpp",
    "src/utils/decoder_info.cpp",
    "src/utils/init_close_utils.cpp",
    "src/utils/open.cpp",
    "src/utils/phaseone_processing.cpp",
    "src/utils/read_utils.cpp",
    "src/utils/thumb_utils.cpp",
    "src/utils/utils_dcraw.cpp",
    "src/utils/utils_libraw.cpp",
    "src/write/apply_profile.cpp",
    "src/write/file_write.cpp",
    "src/write/tiff_writer.cpp",
    "src/x3f/x3f_parse_process.cpp",
    "src/x3f/x3f_utils_patched.cpp",
    "src/libraw_c_api.cpp",
    "src/libraw_datastream.cpp",
];

fn build_libraw(manifest_dir: &std::path::Path) {
    let root = manifest_dir.join("third_party").join("libraw");
    println!("cargo:rerun-if-changed=third_party/libraw");

    let target_env = env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    let is_gnu = target_env != "msvc";

    let mut build = cc::Build::new();
    build
        .cpp(true)
        .include(&root)
        .define("_USE_MATH_DEFINES", None)
        // 启用内置 Sigma X3F 解析（0.22 的 X3F 支持默认编译在源码中，但需该宏开启）
        .define("USE_X3FTOOLS", None)
        .opt_level(2)
        .warnings(false)
        .extra_warnings(false)
        .std("c++17");
    for &src in LIBRAW_SOURCES {
        let path = root.join(src);
        println!("cargo:rerun-if-changed={}", path.display());
        build.file(path);
    }
    let shim = root.join("seepic_shim.cpp");
    println!("cargo:rerun-if-changed={}", shim.display());
    build.file(shim);

    if is_gnu {
        // 关闭大量与第三方源码相关的无害警告
        for flag in [
            "-Wno-format-truncation",
            "-Wno-unused-result",
            "-Wno-format-overflow",
            "-Wno-deprecated-declarations",
            "-Wno-register",
            "-Wno-unknown-pragmas",
        ] {
            build.flag_if_supported(flag);
        }
        // 静态链接 libstdc++，避免发行 exe 额外依赖 libstdc++-6.dll / libgcc_s_seh-1.dll
        build.cpp_link_stdlib("stdc++");
        build.cpp_link_stdlib_static(true);
    }

    build.compile("seepic_libraw");

    if is_gnu {
        println!("cargo:rustc-link-arg=-static-libgcc");
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/seepic.rc");
    println!("cargo:rerun-if-changed=assets/seepic.ico");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    build_libraw(&manifest_dir);

    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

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
