// Rust 2021 | crates/core/src/assets.rs | image asset records and validation | all targets
use crate::error::ModelError;

pub const MAX_ASSET_BYTES: usize = 25 * 1024 * 1024;
pub const MAX_IMAGE_DIM: u32 = 16_384;
pub const MAX_ASSETS: usize = 500;
pub const MAX_ASSET_NAME_LEN: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageFormat {
    Png,
    Jpeg,
}

impl ImageFormat {
    pub fn sniff(bytes: &[u8]) -> Option<ImageFormat> {
        const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        if bytes.starts_with(&PNG_MAGIC) {
            Some(ImageFormat::Png)
        } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
            Some(ImageFormat::Jpeg)
        } else {
            None
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            ImageFormat::Png => "png",
            ImageFormat::Jpeg => "jpg",
        }
    }

    pub fn mime(self) -> &'static str {
        match self {
            ImageFormat::Png => "image/png",
            ImageFormat::Jpeg => "image/jpeg",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    /// File name inside the project and export bundle (`assets/<name>`).
    pub name: String,
    pub format: ImageFormat,
    pub width: u32,
    pub height: u32,
    pub bytes: Vec<u8>,
    /// Filled in by the user after uploading the image to Roblox.
    pub roblox_asset_id: Option<u64>,
}

impl Asset {
    pub fn from_bytes(name: String, bytes: Vec<u8>) -> Result<Asset, ModelError> {
        if !is_valid_asset_name(&name) {
            return Err(ModelError::InvalidAsset(format!("bad file name '{name}'")));
        }
        if bytes.len() > MAX_ASSET_BYTES {
            return Err(ModelError::InvalidAsset(format!(
                "larger than {} MiB",
                MAX_ASSET_BYTES / (1024 * 1024)
            )));
        }
        let format = ImageFormat::sniff(&bytes).ok_or_else(|| {
            ModelError::InvalidAsset("only PNG and JPEG images are supported".into())
        })?;
        let extension_matches = match format {
            ImageFormat::Png => name.ends_with(".png"),
            ImageFormat::Jpeg => name.ends_with(".jpg") || name.ends_with(".jpeg"),
        };
        if !extension_matches {
            return Err(ModelError::InvalidAsset(format!(
                "file extension of '{name}' does not match its content"
            )));
        }
        let size = imagesize::blob_size(&bytes)
            .map_err(|e| ModelError::InvalidAsset(format!("cannot read image size: {e}")))?;
        let width = u32::try_from(size.width).unwrap_or(u32::MAX);
        let height = u32::try_from(size.height).unwrap_or(u32::MAX);
        if width == 0 || height == 0 || width > MAX_IMAGE_DIM || height > MAX_IMAGE_DIM {
            return Err(ModelError::InvalidAsset(format!(
                "image size {width}x{height} is outside 1..={MAX_IMAGE_DIM}"
            )));
        }
        Ok(Asset {
            name,
            format,
            width,
            height,
            bytes,
            roblox_asset_id: None,
        })
    }

    /// `rbxassetid://<id>` once the user has recorded the uploaded asset id.
    pub fn roblox_url(&self) -> Option<String> {
        self.roblox_asset_id.map(|id| format!("rbxassetid://{id}"))
    }
}

/// `[A-Za-z0-9][A-Za-z0-9._-]*` ending in .png/.jpg/.jpeg, no "..", at most 100 bytes.
pub fn is_valid_asset_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_ASSET_NAME_LEN || name.contains("..") {
        return false;
    }
    let starts_alphanumeric = name
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric());
    let charset_ok = name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    let extension_ok = [".png", ".jpg", ".jpeg"]
        .iter()
        .any(|ext| name.ends_with(ext));
    starts_alphanumeric && charset_ok && extension_ok
}

/// Turns an arbitrary path or file name into a valid asset name for `format`.
pub fn suggest_asset_name(raw: &str, format: ImageFormat) -> String {
    let file = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let stem = match file.rfind('.') {
        Some(i) if i > 0 => &file[..i],
        _ => file,
    };
    let mut cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        cleaned.push_str("image");
    }
    if !cleaned.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        cleaned.insert(0, 'i');
    }
    cleaned.truncate(80); // ASCII only, so any byte index is a char boundary
    format!("{cleaned}.{}", format.extension())
}

#[cfg(test)]
pub(crate) mod test_images {
    /// 1x1 RGBA PNG.
    pub const PNG_1X1: [u8; 67] = [
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
}

#[cfg(test)]
mod tests {
    use super::test_images::PNG_1X1;
    use super::*;

    #[test]
    fn names_are_validated() {
        for ok in ["logo.png", "a-b_c.jpg", "x1.jpeg"] {
            assert!(is_valid_asset_name(ok), "{ok}");
        }
        for bad in [
            "", ".png", "../x.png", "a b.png", "a/b.png", "a..b.png", "a.gif", "-a.png",
        ] {
            assert!(!is_valid_asset_name(bad), "{bad}");
        }
    }

    #[test]
    fn suggested_names_are_always_valid() {
        for raw in [
            "C:\\pics\\My Photo (1).PNG",
            "/tmp/élan.jpg",
            "...",
            "",
            ".hidden",
            "a/b/",
        ] {
            let name = suggest_asset_name(raw, ImageFormat::Png);
            assert!(is_valid_asset_name(&name), "{raw:?} -> {name:?}");
        }
        assert_eq!(
            suggest_asset_name("C:\\pics\\My Photo.png", ImageFormat::Png),
            "My_Photo.png"
        );
    }

    #[test]
    fn png_dimensions_are_read() {
        let asset = Asset::from_bytes("dot.png".into(), PNG_1X1.to_vec()).unwrap();
        assert_eq!((asset.width, asset.height), (1, 1));
        assert_eq!(asset.format, ImageFormat::Png);
        assert_eq!(asset.roblox_url(), None);
    }

    #[test]
    fn mismatched_or_unknown_content_is_rejected() {
        assert!(Asset::from_bytes("dot.jpg".into(), PNG_1X1.to_vec()).is_err());
        assert!(Asset::from_bytes("dot.png".into(), b"not an image".to_vec()).is_err());
        assert!(Asset::from_bytes("dot.png".into(), PNG_1X1[..12].to_vec()).is_err());
    }
}
