//! Builds libdeflate's decompression (Eric Biggers, MIT; its COPYING beside its sources) from the source folder
//! `XIAOHU_NATIVE_DEFLATE_SRC` names, by default `third-party/libdeflate-1.27` of this workspace: the DEFLATE
//! and zlib decompressors, Adler-32, its utilities and its processors' feature detection (x86 and ARM; the fast paths
//! are chosen at run time, so one binary suits every processor). No compression, no gzip, no CRC-32.
//!
//! On x86_64 a second translation unit (`c/deflate_avx2.c`) is compiled with `/arch:AVX2` (MSVC) or
//! `-mavx2 -mbmi2 -mbmi -mlzcnt -mssse3` (GCC/Clang) using the same host C compiler, so the hot DEFLATE bitbuffer
//! shifts and match copies use BMI2 (`shlx`/`shrx`/`bzhi`/`lzcnt`) and VEX SSSE3/AVX2 while the baseline TU stays
//! portable for every x86-64 processor and serves as the runtime fallback.

use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let root = std::env::var_os("XIAOHU_NATIVE_DEFLATE_SRC").map(PathBuf::from).unwrap_or_else(|| {
        manifest_dir.join("..").join("..").join("third-party").join("libdeflate-1.27")
    });
    println!("cargo:rerun-if-env-changed=XIAOHU_NATIVE_DEFLATE_SRC");
    println!("cargo:rerun-if-changed={}", root.display());
    println!("cargo:rerun-if-changed=c/cpu_check.c");
    println!("cargo:rerun-if-changed=c/deflate_avx2.c");
    if !root.join("libdeflate.h").exists() {
        panic!("libdeflate: no sources at {} (set XIAOHU_NATIVE_DEFLATE_SRC)", root.display());
    }
    let target_arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();
    let target_env = std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default();
    if target_arch == "x86_64" {
        let mut avx2 = cc::Build::new();
        avx2.include(&root)
            .std("c11")
            .file(manifest_dir.join("c").join("deflate_avx2.c"))
            .warnings(false)
            .opt_level(2);
        if target_env == "msvc" {
            avx2.flag("/arch:AVX2");
        } else {
            avx2.flag("-mavx2")
                .flag("-mbmi2")
                .flag("-mbmi")
                .flag("-mlzcnt")
                .flag("-mssse3");
        }
        // Compiled before the baseline archive so GNU ld resolves libdeflate_adler32 in one pass.
        avx2.compile("xiaohu_native_deflate_avx2");
    }
    let lib = root.join("lib");
    cc::Build::new()
        .include(&root)
        // (Its atomics, `stdatomic.h`, need C11: `/std:c11` under MSVC.)
        .std("c11")
        .files([
            lib.join("utils.c"),
            lib.join("x86").join("cpu_features.c"),
            lib.join("arm").join("cpu_features.c"),
            lib.join("deflate_decompress.c"),
            lib.join("zlib_decompress.c"),
            lib.join("adler32.c"),
            manifest_dir.join("c").join("cpu_check.c"),
        ])
        .warnings(false)
        .opt_level(2)
        .compile("xiaohu_native_deflate");
}
