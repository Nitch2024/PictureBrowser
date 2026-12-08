
#[cfg(windows)]
pub fn decode(path: &std::path::Path) -> Result<image::RgbaImage, String> {
    use windows::core::{HSTRING, Interface};
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;

    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).map_err(|e| e.message().to_string())?;
        let decoder = factory
            .CreateDecoderFromFilename(&HSTRING::from(path.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand)
            .map_err(|e| format!("Windows has no decoder for this file ({})", e.message()))?;
        let frame = decoder.GetFrame(0).map_err(|e| e.message().to_string())?;
        let converter = factory.CreateFormatConverter().map_err(|e| e.message().to_string())?;
        converter
            .Initialize(&frame.cast::<IWICBitmapSource>().map_err(|e| e.message().to_string())?, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)
            .map_err(|e| e.message().to_string())?;
        let (mut w, mut h) = (0u32, 0u32);
        converter.GetSize(&mut w, &mut h).map_err(|e| e.message().to_string())?;
        if w == 0 || h == 0 {
            return Err("empty image".into());
        }
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        converter.CopyPixels(std::ptr::null(), w * 4, &mut buf).map_err(|e| e.message().to_string())?;
        image::RgbaImage::from_raw(w, h, buf).ok_or_else(|| "bad pixel buffer".to_string())
    }
}

#[cfg(not(windows))]
pub fn decode(_path: &std::path::Path) -> Result<image::RgbaImage, String> {
    Err("HEIC needs the Windows imaging codecs on this build".into())
}
