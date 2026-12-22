fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");
    println!("cargo:rerun-if-changed=crates/maplelink-le/Cargo.toml");
    println!("cargo:rerun-if-changed=crates/maplelink-le/src/lib.rs");
    println!("cargo:rerun-if-changed=crates/maplelink-le/src/common.rs");

    compress_locales();

    #[cfg(target_os = "windows")]
    {
        // Restrict static DLL imports to System32 (mitigates DLL search-order hijacking
        // when portable MapleLink.exe runs from user-writable folders like Downloads).
        println!("cargo:rustc-link-arg=/DEPENDENTLOADFLAG:0x800");

        build_and_embed_locale_hook();

        // Note: `gpui` already embeds a Windows manifest (PerMonitorV2 DPI,
        // SegmentHeap, Common-Controls v6), so we only embed the app icon here
        // to avoid duplicate MANIFEST (ID 24) linker errors.
        let mut res = winresource::WindowsResource::new();
        res.set_icon("icons/icon.ico");
        if let Err(e) = res.compile() {
            println!("cargo:warning=winresource compile failed: {e}");
        }
    }
}

#[cfg(target_os = "windows")]
fn build_and_embed_locale_hook() {
    use std::env;
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::Command;

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());

    let hook_manifest = manifest_dir.join("crates/maplelink-le/Cargo.toml");
    let hook_target_dir = out_dir.join("maplele-target");

    let status = Command::new(&cargo)
        .arg("build")
        .arg("--manifest-path")
        .arg(&hook_manifest)
        .arg("--release")
        .arg("--target-dir")
        .arg(&hook_target_dir)
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("RUSTFLAGS")
        .env_remove("RUSTC_WORKSPACE_WRAPPER")
        .env_remove("RUSTC_WRAPPER")
        .env_remove("CLIPPY_ARGS")
        .status()
        .expect("failed to invoke cargo for crates/maplelink-le");

    assert!(
        status.success(),
        "building crates/maplelink-le failed with {status}"
    );

    let dll_path = hook_target_dir.join("release/maple_le.dll");
    let dll_bytes = fs::read(&dll_path).unwrap_or_else(|e| {
        panic!(
            "failed to read built MapleLE DLL {}: {e}",
            dll_path.display()
        )
    });

    let gz_path = out_dir.join("maple_le.dll.gz");
    let mut encoder = flate2::write::GzEncoder::new(
        Vec::with_capacity(dll_bytes.len() / 2),
        flate2::Compression::best(),
    );
    encoder
        .write_all(&dll_bytes)
        .expect("gzip compress maple_le.dll");
    let gz_bytes = encoder.finish().expect("finish gzip maple_le.dll");

    // Only rewrite if changed so incremental builds stay fast.
    if fs::read(&gz_path).ok().as_deref() != Some(gz_bytes.as_slice()) {
        fs::write(&gz_path, &gz_bytes)
            .unwrap_or_else(|e| panic!("failed to write {}: {e}", gz_path.display()));
    }
}

fn compress_locales() {
    use std::env;
    use std::fs;
    use std::io::Write;
    use std::path::PathBuf;

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));

    for name in ["en-US.json", "zh-TW.json", "zh-CN.json"] {
        let rel = format!("locales/{name}");
        println!("cargo:rerun-if-changed={rel}");
        let src_bytes = fs::read(manifest_dir.join(&rel))
            .unwrap_or_else(|e| panic!("failed to read {rel}: {e}"));

        let mut encoder = flate2::write::GzEncoder::new(
            Vec::with_capacity(src_bytes.len() / 3),
            flate2::Compression::best(),
        );
        encoder
            .write_all(&src_bytes)
            .unwrap_or_else(|e| panic!("failed to gzip {rel}: {e}"));
        let gz_bytes = encoder
            .finish()
            .unwrap_or_else(|e| panic!("failed to finish gzip {rel}: {e}"));

        let gz_path = out_dir.join(format!("{name}.gz"));
        if fs::read(&gz_path).ok().as_deref() != Some(gz_bytes.as_slice()) {
            fs::write(&gz_path, &gz_bytes)
                .unwrap_or_else(|e| panic!("failed to write {}: {e}", gz_path.display()));
        }
    }
}
