fn main() {
    println!("cargo:rerun-if-changed=icons/icon.ico");

    #[cfg(target_os = "windows")]
    {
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
