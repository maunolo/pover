//! Windows' own text recognition (`Windows.Media.Ocr`), for the Remnant reader the player turns on. It runs on a
//! thread of its own: the picture, and every copy made from it, is dropped before the lines are handed back.

use pover_core::remnant::{ReadLine, ReadWord};
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::DataWriter;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::HSTRING;

use super::capture::Picture;

/// The lines in a picture, in its own pixels. `lang` is the game client's language tag ("en-US", "pt-BR"); when
/// Windows can't read it, the Windows user's languages are used. `scale` enlarges the picture first: small
/// letters read badly.
pub fn read(picture: Picture, scale: u32, lang: &str) -> Result<Vec<ReadLine>, String> {
    let scale = scale.max(1);
    let (w, h, gray) = enlarge(picture, scale);
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let lines = recognize(w, h, gray, lang).map_err(|e| e.message());
    if com {
        unsafe { CoUninitialize() };
    }
    let k = scale as f32;
    lines.map(|lines| {
        lines
            .into_iter()
            .map(|line| {
                line.into_iter().map(|w| ReadWord { x: w.x / k, y: w.y / k, w: w.w / k, h: w.h / k, ..w }).collect()
            })
            .collect()
    })
}

/// In shades of grey (the letters' colour doesn't help), `scale` times larger, smoothly.
fn enlarge(picture: Picture, scale: u32) -> (i32, i32, Vec<u8>) {
    let (w, h) = (picture.w.max(0) as usize, picture.h.max(0) as usize);
    let lum: Vec<f32> = picture
        .bgra
        .as_chunks::<4>()
        .0
        .iter()
        .map(|p| 0.114 * p[0] as f32 + 0.587 * p[1] as f32 + 0.299 * p[2] as f32)
        .collect();
    drop(picture);
    let s = scale as usize;
    let (ow, oh) = (w * s, h * s);
    let mut out = Vec::with_capacity(ow * oh * 4);
    for y in 0..oh {
        let fy = ((y as f32 + 0.5) / s as f32 - 0.5).clamp(0.0, (h.max(1) - 1) as f32);
        let (y0, ty) = (fy as usize, fy.fract());
        let y1 = (y0 + 1).min(h.saturating_sub(1));
        for x in 0..ow {
            let fx = ((x as f32 + 0.5) / s as f32 - 0.5).clamp(0.0, (w.max(1) - 1) as f32);
            let (x0, tx) = (fx as usize, fx.fract());
            let x1 = (x0 + 1).min(w.saturating_sub(1));
            let at = |x: usize, y: usize| lum[y * w + x];
            let top = at(x0, y0) * (1.0 - tx) + at(x1, y0) * tx;
            let bottom = at(x0, y1) * (1.0 - tx) + at(x1, y1) * tx;
            let v = (top * (1.0 - ty) + bottom * ty).round().clamp(0.0, 255.0) as u8;
            out.extend_from_slice(&[v, v, v, 255]);
        }
    }
    (ow as i32, oh as i32, out)
}

fn recognize(w: i32, h: i32, bgra: Vec<u8>, lang: &str) -> windows::core::Result<Vec<ReadLine>> {
    let engine = Language::CreateLanguage(&HSTRING::from(lang))
        .ok()
        .filter(|l| OcrEngine::IsLanguageSupported(l).unwrap_or(false))
        .and_then(|l| OcrEngine::TryCreateFromLanguage(&l).ok())
        .map_or_else(OcrEngine::TryCreateFromUserProfileLanguages, Ok)?;
    let writer = DataWriter::new()?;
    writer.WriteBytes(&bgra)?;
    drop(bgra);
    let buffer = writer.DetachBuffer()?;
    let _ = writer.Close();
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h)?;
    drop(buffer);
    let result = engine.RecognizeAsync(&bitmap)?.get();
    let _ = bitmap.Close();
    let result = result?;
    let mut out = Vec::new();
    let lines = result.Lines()?;
    for i in 0..lines.Size()? {
        let words = lines.GetAt(i)?.Words()?;
        let mut line = Vec::new();
        for j in 0..words.Size()? {
            let word = words.GetAt(j)?;
            let r = word.BoundingRect()?;
            line.push(ReadWord { text: word.Text()?.to_string_lossy(), x: r.X, y: r.Y, w: r.Width, h: r.Height });
        }
        out.push(line);
    }
    Ok(out)
}

/// A PNG file's pixels (debug builds: the Remnant demo reads a screenshot instead of the screen).
#[cfg(debug_assertions)]
pub fn decode_png(bytes: &[u8]) -> Result<Picture, String> {
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder};
    use windows::Storage::Streams::{Buffer, DataReader, InMemoryRandomAccessStream};
    let run = || -> windows::core::Result<Picture> {
        let stream = InMemoryRandomAccessStream::new()?;
        let writer = DataWriter::CreateDataWriter(&stream)?;
        writer.WriteBytes(bytes)?;
        writer.StoreAsync()?.get()?;
        writer.FlushAsync()?.get()?;
        writer.DetachStream()?;
        stream.Seek(0)?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.get()?;
        let bitmap =
            decoder.GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)?.get()?;
        let (w, h) = (bitmap.PixelWidth()?, bitmap.PixelHeight()?);
        let size = (w * h * 4) as u32;
        let buffer = Buffer::Create(size)?;
        bitmap.CopyToBuffer(&buffer)?;
        let reader = DataReader::FromBuffer(&buffer)?;
        let mut bgra = vec![0u8; size as usize];
        reader.ReadBytes(&mut bgra)?;
        Ok(Picture { w, h, bgra })
    };
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let out = run().map_err(|e| e.message());
    if com {
        unsafe { CoUninitialize() };
    }
    out
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use pover_core::remnant::{area, find, names_for, scale};

    use super::*;

    /// `POVER_OCR_PICTURES`: screenshots of the game with the Runeshape Combinations window open, separated by `;`.
    /// Prints what Windows reads and the rewards found.
    #[test]
    #[ignore]
    fn reads_remnant_screenshots() {
        let files = std::env::var("POVER_OCR_PICTURES").expect("POVER_OCR_PICTURES");
        for file in files.split(';') {
            let picture = decode_png(&std::fs::read(file).unwrap()).unwrap();
            let (x, y, w, h) = area(picture.w, picture.h);
            let k = scale(picture.h);
            let start = Instant::now();
            let lines = read(picture.crop(x, y, w, h), k, "en-US").unwrap();
            println!("--- {} lines in {} ms", lines.len(), start.elapsed().as_millis());
            for line in &lines {
                println!("  {:?}", line.iter().map(|w| w.text.as_str()).collect::<Vec<_>>());
            }
            for r in find(&lines, &names_for(None)) {
                println!(
                    "  = {}x {} (ends at {:.0}, middle {:.0})",
                    r.qty,
                    r.name,
                    r.right + x as f32,
                    r.mid_y + y as f32
                );
            }
        }
    }
}
