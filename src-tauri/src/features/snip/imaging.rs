// Olah gambar lewat WinRT (Windows.Graphics.Imaging) dan GDI, tanpa crate gambar tambahan: PNG/JPEG dari
// piksel BGRA (tangkapan layar, thumbnail clipboard, ikon kantong) dan thumbnail dari file (wallpaper).
// Dipakai bersama oleh snip, clipboard, shelf, wallpaper.

use base64::Engine;
use std::path::Path;
use windows::core::{Interface, Result, HSTRING};
use windows::Foundation::{PropertyType, PropertyValue};
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapEncoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapPropertySet, BitmapTransform, BitmapTypedValue,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BitBlt, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, SRCCOPY,
};

#[derive(Clone, Copy)]
pub enum Format {
    Png,
    // Kualitas 0..1.
    Jpeg(f32),
}

// Gambar mentah: BGRA8, alpha lurus (bukan premultiplied), baris dari atas.
#[derive(Clone)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Pixels {
    // Potong persegi (dibatasi ke dalam gambar). None bila hasilnya kosong.
    pub fn crop(&self, x: u32, y: u32, width: u32, height: u32) -> Option<Pixels> {
        let x = x.min(self.width);
        let y = y.min(self.height);
        let width = width.min(self.width - x);
        let height = height.min(self.height - y);
        if width == 0 || height == 0 {
            return None;
        }
        let mut bgra = Vec::with_capacity((width * height * 4) as usize);
        for row in y..y + height {
            let start = ((row * self.width + x) * 4) as usize;
            bgra.extend_from_slice(&self.bgra[start..start + (width * 4) as usize]);
        }
        Some(Pixels { width, height, bgra })
    }
}

pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

fn log<T>(what: &str, result: Result<T>) -> Option<T> {
    result.map_err(|error| eprintln!("[zenopod] {what}: {}", error.message())).ok()
}

fn read_stream(stream: &InMemoryRandomAccessStream) -> Result<Vec<u8>> {
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

fn encoder(format: Format, stream: &InMemoryRandomAccessStream) -> Result<BitmapEncoder> {
    match format {
        Format::Png => BitmapEncoder::CreateAsync(BitmapEncoder::PngEncoderId()?, stream)?.join(),
        Format::Jpeg(quality) => {
            let options = BitmapPropertySet::new()?;
            let value = BitmapTypedValue::Create(&PropertyValue::CreateSingle(quality)?, PropertyType::Single)?;
            options.Insert(&HSTRING::from("ImageQuality"), &value)?;
            let options: windows_collections::IIterable<windows_collections::IKeyValuePair<HSTRING, BitmapTypedValue>> = options.cast()?;
            BitmapEncoder::CreateWithEncodingOptionsAsync(BitmapEncoder::JpegEncoderId()?, stream, &options)?.join()
        }
    }
}

fn encode_inner(image: &Pixels, format: Format, scale: Option<(u32, u32)>) -> Result<Vec<u8>> {
    let stream = InMemoryRandomAccessStream::new()?;
    let encoder = encoder(format, &stream)?;
    encoder.SetPixelData(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Straight, image.width, image.height, 96.0, 96.0, &image.bgra)?;
    if let Some((width, height)) = scale {
        let transform = encoder.BitmapTransform()?;
        transform.SetScaledWidth(width.max(1))?;
        transform.SetScaledHeight(height.max(1))?;
        transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    }
    encoder.FlushAsync()?.join()?;
    read_stream(&stream)
}

// Encode ke PNG/JPEG; scale = ukuran keluaran (diperbesar/diperkecil), None = ukuran asli.
pub fn encode(image: &Pixels, format: Format, scale: Option<(u32, u32)>) -> Option<Vec<u8>> {
    log("encode gambar", encode_inner(image, format, scale))
}

// Ukuran yang muat dalam kotak sisi terpanjang `side` (seperti resize({ width }) / ({ height }) Electron).
pub fn fit(width: u32, height: u32, side: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (side, side);
    }
    if width > height {
        (side, ((height as f64 * side as f64 / width as f64).round() as u32).max(1))
    } else {
        (((width as f64 * side as f64 / height as f64).round() as u32).max(1), side)
    }
}

fn thumbnail_inner(file: &Path, width: u32, quality: f32) -> Result<Vec<u8>> {
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(file.as_os_str()))?.join()?;
    let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
    let decoder = windows::Graphics::Imaging::BitmapDecoder::CreateAsync(&stream)?.join()?;
    let (w, h) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    if w == 0 || h == 0 {
        return Err(windows::core::Error::from_hresult(windows::Win32::Foundation::E_FAIL));
    }
    let height = ((h as f64 * width as f64 / w as f64).round() as u32).max(1);
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(width)?;
    transform.SetScaledHeight(height)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let data = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;
    let pixels = Pixels { width, height, bgra: data.DetachPixelData()?.to_vec() };
    encode_inner(&pixels, Format::Jpeg(quality), None)
}

// Thumbnail JPEG selebar `width` dari file gambar (JPG/PNG/WebP/BMP).
pub fn thumbnail(file: &Path, width: u32, quality: f32) -> Option<Vec<u8>> {
    log("thumbnail", thumbnail_inner(file, width, quality))
}

// ---------- GDI ----------

// Piksel dari HBITMAP 32-bit (BGRA, baris dari atas).
pub unsafe fn bitmap_pixels(dc: HDC, bitmap: HBITMAP, width: u32, height: u32) -> Option<Vec<u8>> {
    let mut info = BITMAPINFO::default();
    info.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width as i32,
        biHeight: -(height as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB.0,
        ..Default::default()
    };
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let lines = unsafe { GetDIBits(dc, bitmap, 0, height, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS) };
    (lines == height as i32).then_some(bgra)
}

// Tangkap persegi layar (koordinat fisik layar virtual). Alpha diisi penuh (GDI tidak mengisinya).
pub fn capture_screen(x: i32, y: i32, width: u32, height: u32) -> Option<Pixels> {
    if width == 0 || height == 0 {
        return None;
    }
    unsafe {
        let screen = GetDC(None);
        if screen.is_invalid() {
            return None;
        }
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width as i32, height as i32);
        let old = SelectObject(memory, bitmap.into());
        let copied = BitBlt(memory, 0, 0, width as i32, height as i32, Some(screen), x, y, SRCCOPY | CAPTUREBLT).is_ok();
        SelectObject(memory, old);
        let pixels = if copied { bitmap_pixels(memory, bitmap, width, height) } else { None };
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        let mut bgra = pixels?;
        for px in bgra.chunks_exact_mut(4) {
            px[3] = 255;
        }
        Some(Pixels { width, height, bgra })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crop_dibatasi_ke_dalam_gambar() {
        let image = Pixels { width: 4, height: 3, bgra: (0..48).collect() };
        let part = image.crop(2, 1, 10, 10).unwrap();
        assert_eq!((part.width, part.height), (2, 2));
        assert_eq!(&part.bgra[..4], &[24, 25, 26, 27]);
        assert!(image.crop(4, 0, 2, 2).is_none());
    }

    #[test]
    fn fit_sisi_terpanjang() {
        assert_eq!(fit(400, 200, 96), (96, 48));
        assert_eq!(fit(100, 300, 96), (32, 96));
    }

    #[test]
    fn encode_png_dan_jpeg() {
        let image = Pixels { width: 8, height: 8, bgra: vec![200; 256] };
        let png = encode(&image, Format::Png, Some((16, 16))).unwrap();
        assert_eq!(&png[..4], b"\x89PNG");
        let jpeg = encode(&image, Format::Jpeg(0.8), None).unwrap();
        assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    }
}
