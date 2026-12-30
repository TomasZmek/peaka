//! Profilová fotka účtu (#246).
//!
//! Nahraný obrázek (JPEG, PNG, WebP, max. 5 MB) se ořízne na čtverec ze středu, zmenší na 256 px
//! a znovu uloží jako JPEG. Novým zakódováním zmizí všechna metadata (EXIF, poloha, model
//! fotoaparátu). Soubor leží v `data/auth/avatars/` pod názvem odvozeným ze jména účtu; servíruje se
//! jen přihlášeným. Obsah fotky ani jméno souboru se nelogují.
use super::Auth;
use anyhow::{bail, Context, Result};
use std::{io::Cursor, path::PathBuf};

/// Největší přijatý soubor.
pub const MAX_BYTES: usize = 5 * 1024 * 1024;
/// Strana uložené fotky v pixelech.
pub const SIZE: u32 = 256;
/// Největší rozměr zdrojového obrázku (ochrana proti „dekompresní bombě“).
const MAX_SIDE: u32 = 12_000;

/// Ořízne na čtverec, zmenší a zakóduje jako JPEG (bez metadat).
pub fn process(bytes: &[u8]) -> Result<Vec<u8>> {
    if bytes.len() > MAX_BYTES {
        bail!(crate::tr!("Fotka je větší než 5 MB."));
    }
    let mut reader = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().context("formát")?;
    if !matches!(reader.format(), Some(image::ImageFormat::Jpeg | image::ImageFormat::Png | image::ImageFormat::WebP)) {
        bail!(crate::tr!("Fotka musí být JPEG, PNG nebo WebP."));
    }
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    reader.limits(limits);
    let Ok(img) = reader.decode() else {
        bail!(crate::tr!("Fotku nejde přečíst."));
    };
    let side = img.width().min(img.height());
    if side < 32 {
        bail!(crate::tr!("Fotka je příliš malá."));
    }
    let square = img.crop_imm((img.width() - side) / 2, (img.height() - side) / 2, side, side);
    let small = square.resize_exact(SIZE, SIZE, image::imageops::FilterType::Lanczos3).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&small)?;
    Ok(out)
}

impl Auth {
    fn avatar_path(&self, name: &str) -> PathBuf {
        // jméno účtu jako hex: bezpečný název souboru pro jakékoli znaky
        let hex: String = name.bytes().map(|b| format!("{b:02x}")).collect();
        self.avatars.join(format!("{hex}.jpg"))
    }

    /// Uloží zpracovanou fotku účtu (atomicky přes dočasný soubor).
    pub fn save_avatar(&self, name: &str, bytes: &[u8]) -> Result<()> {
        let jpg = process(bytes)?;
        std::fs::create_dir_all(&self.avatars)?;
        let path = self.avatar_path(name);
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, jpg)?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    /// Fotka účtu (JPEG), nebo `None`.
    pub fn avatar(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.avatar_path(name)).ok()
    }

    /// Adresa fotky s verzí (`/api/v1/ucet/foto/<jméno>?v=<čas změny>`), nebo `None` bez fotky.
    pub fn avatar_url(&self, name: &str) -> Option<String> {
        let v = self.avatar_version(name)?;
        let enc: String = name.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
        Some(format!("/api/v1/ucet/foto/{enc}?v={v}"))
    }

    /// Verze fotky (čas změny v sekundách) pro adresu obrázku, nebo `None` bez fotky.
    pub fn avatar_version(&self, name: &str) -> Option<String> {
        let m = std::fs::metadata(self.avatar_path(name)).ok()?.modified().ok()?;
        Some(m.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs().to_string())
    }

    pub fn delete_avatar(&self, name: &str) -> Result<()> {
        match std::fs::remove_file(self.avatar_path(name)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, _| image::Rgb([(x % 255) as u8, 80, 160]));
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn orizne_a_zmensi() {
        let jpg = process(&png(800, 400)).unwrap();
        let img = image::load_from_memory(&jpg).unwrap();
        assert_eq!((img.width(), img.height()), (SIZE, SIZE));
        assert_eq!(image::guess_format(&jpg).unwrap(), image::ImageFormat::Jpeg);
        // JPEG bez segmentu APP1 (EXIF)
        assert!(!jpg.windows(4).any(|w| w == b"Exif"));
    }

    #[test]
    fn odmitne_spatny_vstup() {
        assert!(process(b"neni obrazek").is_err());
        assert!(process(&png(20, 20)).is_err(), "příliš malá");
        assert!(process(&vec![0u8; MAX_BYTES + 1]).is_err());
    }

    #[test]
    fn ulozeni_a_smazani() {
        let dir = std::env::temp_dir().join(format!("peaka-avatar-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let auth = Auth::open(&dir).unwrap();
        assert!(auth.avatar("eva/../x").is_none());
        auth.save_avatar("eva/../x", &png(300, 300)).unwrap();
        assert!(auth.avatar("eva/../x").is_some());
        assert!(auth.avatar_url("eva/../x").unwrap().starts_with("/api/v1/ucet/foto/eva%2F..%2Fx?v="));
        assert!(std::fs::read_dir(dir.join("avatars")).unwrap().all(|e| !e.unwrap().file_name().to_string_lossy().contains('/')));
        auth.delete_avatar("eva/../x").unwrap();
        auth.delete_avatar("eva/../x").unwrap();
        assert!(auth.avatar("eva/../x").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
