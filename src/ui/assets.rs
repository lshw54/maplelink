//! Embedded image assets (app logo, MapleStory icon) and dynamic image decoder
//! for QR codes and captchas. Zero disk I/O for bundled assets.

use std::sync::{Arc, OnceLock};

use gpui::{Image, ImageFormat};

static APP_LOGO_BYTES: &[u8] = include_bytes!("../../icons/app-logo.png");
static MAPLESTORY_ICO_BYTES: &[u8] = include_bytes!("../../icons/MapleStory.ico");

static APP_LOGO_IMG: OnceLock<Arc<Image>> = OnceLock::new();
static GAME_ICON_IMG: OnceLock<Arc<Image>> = OnceLock::new();

pub fn app_logo() -> Arc<Image> {
    APP_LOGO_IMG
        .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, APP_LOGO_BYTES.to_vec())))
        .clone()
}

/// Convert the bundled MapleStory `.ico` to a PNG-backed `gpui::Image` once at
/// startup so GPUI renders it crisp on DirectX 11.
pub fn game_icon() -> Arc<Image> {
    GAME_ICON_IMG
        .get_or_init(|| {
            if let Ok(dyn_img) = image::load_from_memory(MAPLESTORY_ICO_BYTES) {
                let mut png_bytes = Vec::new();
                if dyn_img
                    .write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png)
                    .is_ok()
                {
                    return Arc::new(Image::from_bytes(ImageFormat::Png, png_bytes));
                }
            }
            app_logo()
        })
        .clone()
}

/// Decode arbitrary image bytes (PNG/JPEG/GIF/BMP) or a `data:image/...;base64,...`
/// URI into a GPUI `Image` for QR codes and captchas.
pub fn image_from_data_uri_or_bytes(raw: &[u8]) -> Option<Arc<Image>> {
    let format = match image::guess_format(raw).ok()? {
        image::ImageFormat::Png => ImageFormat::Png,
        image::ImageFormat::Jpeg => ImageFormat::Jpeg,
        image::ImageFormat::Gif => ImageFormat::Gif,
        image::ImageFormat::Bmp => ImageFormat::Bmp,
        _ => {
            let dyn_img = image::load_from_memory(raw).ok()?;
            let mut png = Vec::new();
            dyn_img
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .ok()?;
            return Some(Arc::new(Image::from_bytes(ImageFormat::Png, png)));
        }
    };
    Some(Arc::new(Image::from_bytes(format, raw.to_vec())))
}

pub fn decode_data_uri(uri: &str) -> Option<Arc<Image>> {
    use base64::Engine;
    let (_, b64) = uri.split_once("base64,")?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .ok()?;
    image_from_data_uri_or_bytes(&bytes)
}

/// Raw RGBA pixels (32x32) of the embedded app icon for the Windows system tray.
#[cfg(target_os = "windows")]
pub fn tray_icon_rgba() -> Option<(Vec<u8>, u32, u32)> {
    let img = image::load_from_memory(APP_LOGO_BYTES).ok()?;
    let resized = img.resize_exact(32, 32, image::imageops::FilterType::Lanczos3);
    let rgba = resized.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((rgba.into_raw(), w, h))
}
