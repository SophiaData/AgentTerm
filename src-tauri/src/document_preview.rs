use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Serialize;
use std::{fs::Metadata, path::Path};

#[derive(Debug, Serialize)]
#[serde(tag = "media", rename_all = "camelCase")]
pub enum BinaryPreview {
    Image { mime: &'static str, base64: String },
    Pdf { base64: String },
}

pub(crate) fn is_binary_extension(extension: &str) -> bool {
    matches!(extension, "png" | "jpg" | "jpeg" | "gif" | "webp" | "pdf")
}

pub(crate) fn is_link(metadata: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_type().is_symlink() || metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

pub(crate) fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default()
}

pub(crate) fn validate_media(extension: &str, bytes: &[u8]) -> Result<&'static str, String> {
    let mime = match extension {
        "png" if bytes.starts_with(b"\x89PNG\r\n\x1a\n") => "image/png",
        "jpg" | "jpeg" if bytes.starts_with(b"\xff\xd8\xff") => "image/jpeg",
        "gif" if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") => "image/gif",
        "webp" if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") => "image/webp",
        "pdf" if bytes.starts_with(b"%PDF-") => "application/pdf",
        _ => return Err("文件内容与图片或 PDF 格式不符".into()),
    };
    Ok(mime)
}

pub(crate) fn binary_preview(path: &Path, bytes: &[u8]) -> Result<Option<BinaryPreview>, String> {
    let extension = extension(path);
    if !is_binary_extension(&extension) {
        return Ok(None);
    }
    let mime = validate_media(&extension, bytes)?;
    let base64 = STANDARD.encode(bytes);
    Ok(Some(if extension == "pdf" {
        BinaryPreview::Pdf { base64 }
    } else {
        BinaryPreview::Image { mime, base64 }
    }))
}
