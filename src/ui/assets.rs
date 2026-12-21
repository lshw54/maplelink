//! Embedded image assets (app logo, MapleStory icon) and dynamic image decoder
//! for QR codes and captchas. Zero disk I/O for bundled assets.

use std::sync::{Arc, OnceLock};

use gpui::{Image, ImageFormat};

static APP_LOGO_BYTES: &[u8] = include_bytes!("../../icons/128x128.png");
#[cfg(target_os = "windows")]
static TRAY_ICON_PNG_BYTES: &[u8] = include_bytes!("../../icons/32x32.png");
static MAPLESTORY_ICO_BYTES: &[u8] = include_bytes!("../../icons/MapleStory.ico");

static APP_LOGO_IMG: OnceLock<Arc<Image>> = OnceLock::new();
static GAME_ICON_IMG: OnceLock<Arc<Image>> = OnceLock::new();

pub fn app_logo() -> Arc<Image> {
    APP_LOGO_IMG
        .get_or_init(|| Arc::new(Image::from_bytes(ImageFormat::Png, APP_LOGO_BYTES.to_vec())))
        .clone()
}

/// Bundled MapleStory `.ico` handed directly to GPUI's native ICO image decoder.
pub fn game_icon() -> Arc<Image> {
    GAME_ICON_IMG
        .get_or_init(|| {
            Arc::new(Image::from_bytes(
                ImageFormat::Ico,
                MAPLESTORY_ICO_BYTES.to_vec(),
            ))
        })
        .clone()
}

/// Decode arbitrary image bytes (PNG/JPEG/GIF/BMP/WebP/ICO/TIFF) into a GPUI
/// `Image` for QR codes and captchas without invoking `image::load_from_memory`.
pub fn image_from_data_uri_or_bytes(raw: &[u8]) -> Option<Arc<Image>> {
    let format = match image::guess_format(raw).ok()? {
        image::ImageFormat::Png => ImageFormat::Png,
        image::ImageFormat::Jpeg => ImageFormat::Jpeg,
        image::ImageFormat::Gif => ImageFormat::Gif,
        image::ImageFormat::Bmp => ImageFormat::Bmp,
        image::ImageFormat::WebP => ImageFormat::Webp,
        image::ImageFormat::Ico => ImageFormat::Ico,
        image::ImageFormat::Tiff => ImageFormat::Tiff,
        _ => return None,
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
    let decoder =
        image::codecs::png::PngDecoder::new(std::io::Cursor::new(TRAY_ICON_PNG_BYTES)).ok()?;
    let img = image::DynamicImage::from_decoder(decoder).ok()?;
    let rgba = img.into_rgba8();
    let (w, h) = rgba.dimensions();
    Some((rgba.into_raw(), w, h))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_assets_decode_cleanly() {
        assert_eq!(app_logo().format(), ImageFormat::Png);
        assert_eq!(game_icon().format(), ImageFormat::Ico);
        assert!(image_from_data_uri_or_bytes(APP_LOGO_BYTES).is_some());
        assert!(image_from_data_uri_or_bytes(MAPLESTORY_ICO_BYTES).is_some());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn tray_icon_is_32x32_rgba() {
        let (rgba, w, h) = tray_icon_rgba().expect("32x32 tray PNG decodes");
        assert_eq!((w, h), (32, 32));
        assert_eq!(rgba.len(), 32 * 32 * 4);
    }
}
