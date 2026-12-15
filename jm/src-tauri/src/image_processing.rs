use image::ImageFormat;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

pub(super) fn validate(bytes: &[u8]) -> Result<ImageFormat, String> {
    let format = image::guess_format(bytes).map_err(|e| format!("invalid image format: {e}"))?;
    image::load_from_memory_with_format(bytes, format)
        .map_err(|e| format!("decode image failed: {e}"))?;
    Ok(format)
}

pub(crate) fn mime_from_format(fmt: ImageFormat) -> &'static str {
    match fmt {
        ImageFormat::Jpeg => "image/jpeg",
        ImageFormat::Png => "image/png",
        ImageFormat::WebP => "image/webp",
        _ => "application/octet-stream",
    }
}

pub(crate) fn descramble_image_bytes(
    bytes: &[u8],
    num: i64,
) -> Result<(Vec<u8>, ImageFormat), String> {
    descramble_image_bytes_with_cancel(bytes, num, None)
}

pub(crate) fn descramble_image_bytes_with_cancel(
    bytes: &[u8],
    num: i64,
    cancel: Option<&AtomicBool>,
) -> Result<(Vec<u8>, ImageFormat), String> {
    let started = Instant::now();
    if num <= 1 {
        let fmt = validate(bytes)?;
        return Ok((bytes.to_vec(), fmt));
    }

    let fmt_in = image::guess_format(bytes).unwrap_or(ImageFormat::Jpeg);
    let img = image::load_from_memory(bytes).map_err(|e| format!("decode image failed: {e}"))?;

    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let num_u32 = num as u32;
    if num_u32 <= 1 || h == 0 || w == 0 {
        return Ok((bytes.to_vec(), fmt_in));
    }

    let rem = h % num_u32;
    let copy_height = h / num_u32;

    let mut blocks: Vec<(u32, u32)> = Vec::with_capacity(num_u32 as usize);
    let mut total_h = 0u32;
    for i in 0..num_u32 {
        let mut end = copy_height * (i + 1);
        if i == num_u32 - 1 {
            end += rem;
        }
        blocks.push((total_h, end));
        total_h = end;
    }

    let src = rgba.as_raw();
    let mut dst = vec![0u8; src.len()];
    let row_bytes = (w * 4) as usize;

    let mut y = 0u32;
    for (start, end) in blocks.into_iter().rev() {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err("cancelled".to_string());
        }
        let seg_h = end.saturating_sub(start);
        for dy in 0..seg_h {
            if dy % 64 == 0 && cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
                return Err("cancelled".to_string());
            }
            let src_y = start + dy;
            let dst_y = y + dy;
            let src_off = (src_y as usize) * row_bytes;
            let dst_off = (dst_y as usize) * row_bytes;
            dst[dst_off..dst_off + row_bytes].copy_from_slice(&src[src_off..src_off + row_bytes]);
        }
        y += seg_h;
    }

    let out_rgba = image::RgbaImage::from_raw(w, h, dst).ok_or("image buffer create failed")?;

    let fmt_out = if fmt_in == ImageFormat::Jpeg {
        ImageFormat::Jpeg
    } else {
        ImageFormat::Png
    };

    if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
        return Err("cancelled".to_string());
    }

    let mut out_bytes = Vec::new();
    if fmt_out == ImageFormat::Jpeg {
        let rgb = image::DynamicImage::ImageRgba8(out_rgba).to_rgb8();
        image::DynamicImage::ImageRgb8(rgb)
            .write_to(&mut Cursor::new(&mut out_bytes), fmt_out)
            .map_err(|e| format!("encode image failed: {e}"))?;
    } else {
        image::DynamicImage::ImageRgba8(out_rgba)
            .write_to(&mut Cursor::new(&mut out_bytes), fmt_out)
            .map_err(|e| format!("encode image failed: {e}"))?;
    }

    logd!(
        "[tauri][img] descramble done num={} fmt_in={:?} fmt_out={:?} in={}B out={}B cost_ms={}",
        num,
        fmt_in,
        fmt_out,
        bytes.len(),
        out_bytes.len(),
        started.elapsed().as_millis()
    );

    Ok((out_bytes, fmt_out))
}
