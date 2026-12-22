//! Optional software rendering mode (Disable Hardware Acceleration).
//!
//! GPUI 0.3.0 initializes Direct3D 11 by enumerating DXGI adapters via
//! `IDXGIFactory::EnumAdapters(0..)` and picking the first hardware GPU that
//! succeeds. When the user enables `disable_hardware_acceleration` (or sets
//! `MAPLELINK_SOFTWARE_RENDER=1`), we detour `IDXGIFactory::EnumAdapters`
//! *before* GPUI starts so that index `0` returns Windows' built-in WARP CPU
//! software adapter (`Microsoft Basic Render Driver`) via
//! `IDXGIFactory4::EnumWarpAdapter`.
//!
//! Safety guarantees:
//! - When disabled (default), zero hooks are installed and `dxgi.dll` is not
//!   touched.
//! - Before installing the detour, we pre-verify that `CreateDXGIFactory2` and
//!   `IDXGIFactory4::EnumWarpAdapter` actually succeed on this system.
//! - If WARP somehow fails Direct3D device creation at runtime, subsequent
//!   indices (`1..`) transparently shift to original `EnumAdapters(index - 1)`
//!   so GPUI still falls back to a hardware GPU instead of failing to start.

#[cfg(target_os = "windows")]
mod imp {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::OnceLock;

    use retour::RawDetour;
    use windows_core::GUID;
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };

    // COM IIDs (frozen Windows DXGI ABI):
    // IDXGIFactory4: {1bc6ea02-ef36-464f-bf0c-21ca39e5168a}
    const IID_IDXGIFACTORY4: GUID = GUID::from_u128(0x1bc6ea02_ef36_464f_bf0c_21ca39e5168a);
    // IDXGIAdapter:  {2411e7e1-12ac-4ccf-bd14-9798e8534dc0}
    const IID_IDXGIADAPTER: GUID = GUID::from_u128(0x2411e7e1_12ac_4ccf_bd14_9798e8534dc0);

    // COM vtable slot indices (verified against Windows SDK / `windows` crate):
    // IUnknown:      0=QueryInterface, 1=AddRef, 2=Release
    // IDXGIObject:   3..=6
    // IDXGIFactory:  7=EnumAdapters
    // IDXGIFactory4: 27=EnumWarpAdapter
    const VTABLE_QUERY_INTERFACE: usize = 0;
    const VTABLE_RELEASE: usize = 2;
    const VTABLE_ENUM_ADAPTERS: usize = 7;
    const VTABLE_ENUM_WARP_ADAPTER: usize = 27;

    type CreateDxgiFactory2Fn =
        unsafe extern "system" fn(u32, *const GUID, *mut *mut c_void) -> i32;
    type QueryInterfaceFn =
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
    type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
    type EnumAdaptersFn = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type EnumWarpAdapterFn =
        unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;

    #[allow(dead_code)]
    struct DetourHolder(RawDetour);
    // `RawDetour` is only initialized once on the main thread before GPUI
    // starts and stays alive for the lifetime of the process.
    unsafe impl Send for DetourHolder {}
    unsafe impl Sync for DetourHolder {}

    static DETOUR: OnceLock<DetourHolder> = OnceLock::new();
    static ORIG_ENUM_ADAPTERS: OnceLock<EnumAdaptersFn> = OnceLock::new();

    thread_local! {
        static IN_HOOK: Cell<bool> = const { Cell::new(false) };
    }

    #[inline]
    unsafe fn vtable_entry(obj: *mut c_void, index: usize) -> *const c_void {
        let vtbl = *(obj as *const *const *const c_void);
        *vtbl.add(index)
    }

    #[inline]
    unsafe fn com_release(obj: *mut c_void) {
        if !obj.is_null() {
            let release: ReleaseFn = std::mem::transmute(vtable_entry(obj, VTABLE_RELEASE));
            release(obj);
        }
    }

    unsafe extern "system" fn hook_enum_adapters(
        this: *mut c_void,
        adapter_index: u32,
        pp_adapter: *mut *mut c_void,
    ) -> i32 {
        let Some(&orig) = ORIG_ENUM_ADAPTERS.get() else {
            return -2147467259; // E_FAIL
        };

        // Guard against re-entrancy in case DXGI internally calls EnumAdapters
        // while serving EnumWarpAdapter.
        let already_in_hook = IN_HOOK.with(|flag| flag.replace(true));
        if already_in_hook {
            return orig(this, adapter_index, pp_adapter);
        }

        struct ResetGuard;
        impl Drop for ResetGuard {
            fn drop(&mut self) {
                IN_HOOK.with(|flag| flag.set(false));
            }
        }
        let _guard = ResetGuard;

        if adapter_index == 0 && !this.is_null() && !pp_adapter.is_null() {
            let mut factory4: *mut c_void = ptr::null_mut();
            let qi: QueryInterfaceFn =
                std::mem::transmute(vtable_entry(this, VTABLE_QUERY_INTERFACE));
            if qi(this, &IID_IDXGIFACTORY4, &mut factory4) >= 0 && !factory4.is_null() {
                let enum_warp: EnumWarpAdapterFn =
                    std::mem::transmute(vtable_entry(factory4, VTABLE_ENUM_WARP_ADAPTER));
                let hr = enum_warp(factory4, &IID_IDXGIADAPTER, pp_adapter);
                com_release(factory4);
                if hr >= 0 && !(*pp_adapter).is_null() {
                    return hr;
                }
            }
            // If WARP unexpectedly failed here, fall through to hardware adapter 0.
            return orig(this, 0, pp_adapter);
        }

        // Index 1.. shifts to original 0.. so GPUI can still fall back to a
        // hardware GPU if WARP ever fails D3D11CreateDevice.
        orig(this, adapter_index.saturating_sub(1), pp_adapter)
    }

    pub fn install_warp_hook() -> Result<(), String> {
        if DETOUR.get().is_some() {
            return Ok(());
        }

        unsafe {
            let dxgi_w: Vec<u16> = "dxgi.dll\0".encode_utf16().collect();
            let dxgi = LoadLibraryExW(
                dxgi_w.as_ptr(),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if dxgi.is_null() {
                return Err("failed to load dxgi.dll".to_string());
            }

            let proc = GetProcAddress(dxgi, c"CreateDXGIFactory2".as_ptr() as *const u8);
            let Some(proc_fn) = proc else {
                return Err("CreateDXGIFactory2 not found in dxgi.dll".to_string());
            };
            let create_factory2: CreateDxgiFactory2Fn = std::mem::transmute(proc_fn);

            let mut factory4: *mut c_void = ptr::null_mut();
            let hr = create_factory2(0, &IID_IDXGIFACTORY4, &mut factory4);
            if hr < 0 || factory4.is_null() {
                return Err(format!(
                    "CreateDXGIFactory2(IDXGIFactory4) failed: 0x{:08x}",
                    hr as u32
                ));
            }

            // Pre-verify that Windows' WARP software adapter is actually available.
            let mut warp_adapter: *mut c_void = ptr::null_mut();
            let enum_warp: EnumWarpAdapterFn =
                std::mem::transmute(vtable_entry(factory4, VTABLE_ENUM_WARP_ADAPTER));
            let warp_hr = enum_warp(factory4, &IID_IDXGIADAPTER, &mut warp_adapter);
            if warp_hr < 0 || warp_adapter.is_null() {
                com_release(factory4);
                return Err(format!(
                    "IDXGIFactory4::EnumWarpAdapter unavailable: 0x{:08x}",
                    warp_hr as u32
                ));
            }
            com_release(warp_adapter);

            let enum_adapters_ptr = vtable_entry(factory4, VTABLE_ENUM_ADAPTERS);
            com_release(factory4);

            let detour = RawDetour::new(
                enum_adapters_ptr as *const (),
                hook_enum_adapters as *const (),
            )
            .map_err(|e| format!("failed to create DXGI EnumAdapters detour: {e}"))?;

            let trampoline: EnumAdaptersFn = std::mem::transmute(detour.trampoline());
            let _ = ORIG_ENUM_ADAPTERS.set(trampoline);

            detour
                .enable()
                .map_err(|e| format!("failed to enable DXGI EnumAdapters detour: {e}"))?;

            let _ = DETOUR.set(DetourHolder(detour));
            Ok(())
        }
    }
}

/// Enable CPU software rendering (WARP / Microsoft Basic Render Driver) when
/// requested by config (`disable_hardware_acceleration = true`) or the
/// `MAPLELINK_SOFTWARE_RENDER=1` environment variable.
///
/// Must be called on startup **before** `gpui_platform::application()` creates
/// its Direct3D 11 device.
pub fn enable_if_requested(disable_hardware_acceleration: bool) {
    let env_forced = std::env::var("MAPLELINK_SOFTWARE_RENDER")
        .map(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
        .unwrap_or(false);

    if !disable_hardware_acceleration && !env_forced {
        return;
    }

    #[cfg(target_os = "windows")]
    {
        match imp::install_warp_hook() {
            Ok(()) => {
                tracing::info!(
                    config = disable_hardware_acceleration,
                    env_forced,
                    "hardware acceleration disabled — forcing WARP software Direct3D 11 renderer"
                );
            }
            Err(e) => {
                tracing::warn!(
                    "failed to enable software rendering (falling back to default GPU): {e}"
                );
            }
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = env_forced;
        tracing::info!("disable_hardware_acceleration requested (no-op on non-Windows)");
    }
}
