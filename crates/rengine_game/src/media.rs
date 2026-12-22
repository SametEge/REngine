//! Decoding of local asset files. A file is accepted by its content, never by its name,
//! and never makes the decoder open another file.

use base64::Engine;
use image::DynamicImage;
use rengine_core::Kind;

use crate::{LocalClip, MAX_GLB_BYTES, Model};

type Result<T> = std::result::Result<T, &'static str>;

/// The content is none of the supported types.
pub const FORMAT: &str = "Choose a GLB, glTF with embedded data, PNG, JPEG or PCM WAV file. Export other models from Blender as glTF Binary (.glb).";
/// The content is broken or incomplete.
pub const BAD: &str = "The file is damaged or refers to other files. Embed textures and buffers, then export it as GLB.";
/// The file or the whole project is too large.
pub const LIMIT: &str =
    "Import limit reached (64 MiB per file, 256 MiB in total, 32 assets, 4096 px).";

/// Content of one asset file, ready to be shown or played.
pub enum Media {
    /// Static geometry.
    Model(Model),
    /// Base color image.
    Texture(DynamicImage),
    /// Sound clip.
    Audio(LocalClip),
}

impl Media {
    /// Catalog type of the content.
    pub fn kind(&self) -> Kind {
        match self {
            Self::Model(_) => Kind::Model,
            Self::Texture(_) => Kind::Texture,
            Self::Audio(_) => Kind::Audio,
        }
    }
}

/// Usual file name extension of accepted content.
pub fn extension(data: &[u8]) -> &'static str {
    match data {
        [b'g', b'l', b'T', b'F', ..] => "glb",
        [b'R', b'I', b'F', b'F', ..] => "wav",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, ..] => "jpg",
        _ => "gltf",
    }
}

/// Convert a glTF document with embedded data to the binary form.
pub fn embedded(bytes: &[u8]) -> Result<Vec<u8>> {
    let mut doc: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| BAD)?;
    let buffers = doc["buffers"].as_array_mut().ok_or(BAD)?;
    if buffers.len() != 1 {
        return Err(BAD);
    }
    let uri = buffers[0]
        .as_object_mut()
        .ok_or(BAD)?
        .remove("uri")
        .ok_or(BAD)?;
    let mut bin = base64::engine::general_purpose::STANDARD
        .decode(
            uri.as_str()
                .and_then(|u| {
                    u.strip_prefix("data:application/octet-stream;base64,")
                        .or_else(|| u.strip_prefix("data:application/gltf-buffer;base64,"))
                })
                .ok_or(BAD)?,
        )
        .map_err(|_| BAD)?;
    let mut json = serde_json::to_vec(&doc).map_err(|_| BAD)?;
    json.resize(json.len().next_multiple_of(4), b' ');
    bin.resize(bin.len().next_multiple_of(4), 0);
    let len = json.len() + bin.len() + 28;
    if len > MAX_GLB_BYTES {
        return Err(LIMIT);
    }
    let mut out = b"glTF".to_vec();
    for n in [2, len as u32, json.len() as u32, 0x4e4f534a] {
        out.extend(n.to_le_bytes());
    }
    out.extend(json);
    out.extend((bin.len() as u32).to_le_bytes());
    out.extend(b"BIN\0");
    out.extend(bin);
    Ok(out)
}

/// Decode a model, texture or sound.
pub fn decode(data: &[u8]) -> Result<Media> {
    if data.len() > MAX_GLB_BYTES {
        return Err(LIMIT);
    }
    if data.starts_with(b"glTF") {
        return Model::from_glb(data).map(Media::Model).map_err(|_| BAD);
    }
    if data.iter().find(|c| !c.is_ascii_whitespace()) == Some(&b'{') {
        let model = Model::from_glb(&embedded(data)?);
        return model.map(Media::Model).map_err(|_| BAD);
    }
    if data.starts_with(b"RIFF") {
        return clip(data).map(Media::Audio);
    }
    let format = image::guess_format(data).map_err(|_| FORMAT)?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
        return Err(FORMAT);
    }
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(100 << 20);
    reader.limits(limits);
    reader
        .decode()
        .map(Media::Texture)
        .map_err(|_| "The image is damaged or larger than 4096 pixels.")
}

/// 16-bit samples behind the 44 byte header of a plain PCM file.
fn clip(data: &[u8]) -> Result<LocalClip> {
    if data.len() < 44
        || &data[8..16] != b"WAVEfmt "
        || data[20..22] != [1, 0]
        || !matches!(data[22..24], [1 | 2, 0])
        || data[34..36] != [16, 0]
        || &data[36..40] != b"data"
        || u32::from_le_bytes(data[40..44].try_into().map_err(|_| BAD)?) as usize != data.len() - 44
    {
        return Err("Use a 16-bit PCM WAV file.");
    }
    let rate = u32::from_le_bytes(data[24..28].try_into().map_err(|_| BAD)?);
    let align = usize::from(data[22]) * 2;
    if !(8000..=192000).contains(&rate)
        || data.len() <= 44
        || data.len() > 16 << 20
        || !(data.len() - 44).is_multiple_of(align)
        || data[32..34] != (align as u16).to_le_bytes()
        || data[28..32] != (rate * align as u32).to_le_bytes()
        || data[16..20] != 16u32.to_le_bytes()
        || data[4..8] != ((data.len() - 8) as u32).to_le_bytes()
    {
        return Err("Use a 16-bit PCM WAV file with 8–192 kHz and up to 16 MiB.");
    }
    LocalClip::decode(data).ok_or("Could not decode the WAV file.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_decides_the_type_and_the_extension() -> std::result::Result<(), &'static str> {
        let mut wav = b"RIFF".to_vec();
        wav.extend(196u32.to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16u32.to_le_bytes());
        wav.extend([1, 0, 1, 0]);
        wav.extend(8000u32.to_le_bytes());
        wav.extend(16000u32.to_le_bytes());
        wav.extend([2, 0, 16, 0]);
        wav.extend(b"data");
        wav.extend(160u32.to_le_bytes());
        wav.resize(204, 0);
        assert_eq!(decode(&wav)?.kind(), Kind::Audio);
        assert_eq!(extension(&wav), "wav");
        let mut png = std::io::Cursor::new(vec![]);
        DynamicImage::new_rgba8(3, 2)
            .write_to(&mut png, image::ImageFormat::Png)
            .map_err(|_| "png")?;
        assert_eq!(decode(png.get_ref())?.kind(), Kind::Texture);
        assert_eq!(extension(png.get_ref()), "png");
        for broken in [&b"glTF"[..], b"MZ program", b"RIFF", b"\xff\xd8", b"{}"] {
            assert!(decode(broken).is_err());
        }
        // A document that names another file is refused instead of followed.
        assert!(decode(br#"{"buffers":[{"uri":"../outside.bin"}]}"#).is_err());
        assert_eq!(extension(br#"{"asset":{}}"#), "gltf");
        Ok(())
    }
}
