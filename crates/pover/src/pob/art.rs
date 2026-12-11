//! The passive tree's pictures, read from Path of Building's own files: each tree version's folder (`TreeData/0_5`)
//! holds sheets of pictures. Up to the 0_5 tree they're zstd-compressed DDS texture arrays (BC1 or BC7), a picture
//! taking a layer or a part of one, each layer with its smaller copies (mipmaps); from the 1_0 tree, WebP pictures
//! with the pictures side by side. Pover reads the pictures its drawing uses, each from its smallest copy still about
//! 64 pixels wide, as images GPUI paints.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use gpui::RenderImage;
use pover_core::pob::ArtPlace;
use smallvec::SmallVec;

/// The width a picture is read at: its smallest copy at least this wide (or its largest).
const WIDTH: u32 = 64;

/// Pictures by name: lit (allocated passives' icons, frames, jewels) and dimmed (icons of passives not allocated).
#[derive(Default, Clone)]
pub struct Art {
    pub lit: HashMap<String, Arc<RenderImage>>,
    pub dim: HashMap<String, Arc<RenderImage>>,
}

impl Art {
    /// A picture lit, or dimmed (the lit one when it has no dimmed copy).
    pub fn get(&self, name: &str, lit: bool) -> Option<&Arc<RenderImage>> {
        if !lit && let Some(image) = self.dim.get(name) {
            return Some(image);
        }
        self.lit.get(name)
    }

    pub fn is_empty(&self) -> bool {
        self.lit.is_empty()
    }

    /// These pictures added (the ones already in kept).
    pub fn merged(&self, more: Art) -> Art {
        let mut out = self.clone();
        for (name, image) in more.lit {
            out.lit.entry(name).or_insert(image);
        }
        for (name, image) in more.dim {
            out.dim.entry(name).or_insert(image);
        }
        out
    }
}

/// A picture's width and height, and its BGRA pixels.
type Pixels = (u32, u32, Vec<u8>);

/// How a sheet keeps its pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Format {
    Bc1,
    Bc7,
    Rgba,
    Bgra,
}

impl Format {
    /// The bytes of a copy `w` × `h` pixels wide.
    fn bytes(self, w: u32, h: u32) -> usize {
        let blocks = w.div_ceil(4) as usize * h.div_ceil(4) as usize;
        match self {
            Format::Bc1 => blocks * 8,
            Format::Bc7 => blocks * 16,
            Format::Rgba | Format::Bgra => w as usize * h as usize * 4,
        }
    }
}

/// A sheet of pictures: a DDS texture array.
#[derive(Debug)]
struct Sheet<'a> {
    width: u32,
    height: u32,
    mips: u32,
    layers: u32,
    format: Format,
    data: &'a [u8],
}

fn u32_at(bytes: &[u8], at: usize) -> Result<u32, String> {
    let b = bytes.get(at..at + 4).ok_or("the file is cut short")?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// A DDS file's pictures: its header read (with the DX10 one, for texture arrays), its pixels left where they are.
fn parse(bytes: &[u8]) -> Result<Sheet<'_>, String> {
    if bytes.get(..4) != Some(b"DDS ".as_slice()) {
        return Err("not a DDS file".into());
    }
    let height = u32_at(bytes, 12)?;
    let width = u32_at(bytes, 16)?;
    let mips = u32_at(bytes, 28)?.max(1);
    let four_cc = bytes.get(84..88).ok_or("the file is cut short")?;
    let (format, layers, start) = if four_cc == b"DX10" {
        let format = match u32_at(bytes, 128)? {
            70..=72 => Format::Bc1,
            97..=99 => Format::Bc7,
            27..=29 => Format::Rgba,
            87 | 90 | 91 => Format::Bgra,
            other => return Err(format!("pixel format {other} not read")),
        };
        (format, u32_at(bytes, 140)?.max(1), 148)
    } else if four_cc == b"DXT1" {
        (Format::Bc1, 1, 128)
    } else {
        return Err(format!("pixel format {:?} not read", String::from_utf8_lossy(four_cc)));
    };
    if width == 0 || height == 0 || width > 16384 || height > 16384 || mips > 16 {
        return Err(format!("a picture {width}×{height} with {mips} copies"));
    }
    Ok(Sheet { width, height, mips, layers, format, data: &bytes[start..] })
}

impl Sheet<'_> {
    fn size(&self, mip: u32) -> (u32, u32) {
        ((self.width >> mip).max(1), (self.height >> mip).max(1))
    }

    /// The copy a picture `width` pixels wide (in the full size) is read from: the smallest still [`WIDTH`] wide.
    fn mip(&self, width: u32) -> u32 {
        (0..self.mips).rev().find(|&m| (width >> m) >= WIDTH).unwrap_or(0)
    }

    /// A layer's picture (from 0) at copy `mip`, as BGRA pixels, with its size.
    fn pixels(&self, layer: u32, mip: u32) -> Result<Pixels, String> {
        if layer >= self.layers || mip >= self.mips {
            return Err(format!("no picture {layer} (copy {mip}) in {} of them", self.layers));
        }
        let stride: usize = (0..self.mips).map(|m| self.format.bytes(self.size(m).0, self.size(m).1)).sum();
        let skip: usize = (0..mip).map(|m| self.format.bytes(self.size(m).0, self.size(m).1)).sum();
        let (w, h) = self.size(mip);
        let start = layer as usize * stride + skip;
        let data = self.data.get(start..start + self.format.bytes(w, h)).ok_or("the file is cut short")?;
        let mut out = vec![0u8; w as usize * h as usize * 4];
        match self.format {
            Format::Bc1 | Format::Bc7 => {
                let mut pixels = vec![0u32; w as usize * h as usize];
                let decode = if self.format == Format::Bc1 {
                    // BC1's one-bit alpha: the icons' corners are see-through.
                    texture2ddecoder::decode_bc1a
                } else {
                    texture2ddecoder::decode_bc7
                };
                decode(data, w as usize, h as usize, &mut pixels)?;
                // The decoder's pixels are BGRA in memory, as GPUI takes them.
                for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(&pixels) {
                    *o = p.to_le_bytes();
                }
            }
            Format::Bgra => out.copy_from_slice(data),
            Format::Rgba => {
                for (o, p) in out.as_chunks_mut::<4>().0.iter_mut().zip(data.as_chunks::<4>().0) {
                    *o = [p[2], p[1], p[0], p[3]];
                }
            }
        }
        Ok((w, h, out))
    }

    /// A picture: a layer (from 1), all of it or the part `rect` (in pixels of the full size), as BGRA pixels with
    /// its size.
    fn picture(&self, place: ArtPlace) -> Result<Pixels, String> {
        let layer = place.layer.checked_sub(1).ok_or("no layer")?;
        let Some([x, y, w, h]) = place.rect else {
            return self.pixels(layer, self.mip(self.width));
        };
        let mip = self.mip(w);
        let (lw, lh, pixels) = self.pixels(layer, mip)?;
        crop(&pixels, (lw, lh), [x >> mip, y >> mip, (w >> mip).max(1), (h >> mip).max(1)])
    }
}

/// The part `[x, y, width, height]` of a picture `size` wide, as BGRA pixels with its size (cut to the picture).
fn crop(pixels: &[u8], size: (u32, u32), [x, y, w, h]: [u32; 4]) -> Result<Pixels, String> {
    let (pw, ph) = size;
    let (w, h) = (w.min(pw.saturating_sub(x)), h.min(ph.saturating_sub(y)));
    if w == 0 || h == 0 {
        return Err(format!("a part at {x},{y} outside a picture {pw}×{ph}"));
    }
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for row in y..y + h {
        let start = (row as usize * pw as usize + x as usize) * 4;
        out.extend_from_slice(pixels.get(start..start + w as usize * 4).ok_or("the picture is cut short")?);
    }
    Ok((w, h, out))
}

/// A picture with a dimmed copy of it when `dim`.
fn images(w: u32, h: u32, pixels: Vec<u8>, dim: bool) -> Result<(Arc<RenderImage>, Option<Arc<RenderImage>>), String> {
    let dimmed = dim.then(|| image(w, h, dimmed(&pixels))).transpose()?;
    Ok((image(w, h, pixels)?, dimmed))
}

/// A WebP sheet's pictures side by side, as BGRA pixels with its size.
fn webp(bytes: &[u8]) -> Result<Pixels, String> {
    let rgba =
        image::load_from_memory_with_format(bytes, image::ImageFormat::WebP).map_err(|e| e.to_string())?.into_rgba8();
    let (w, h) = rgba.dimensions();
    let mut pixels = rgba.into_raw();
    for p in pixels.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    Ok((w, h, pixels))
}

/// A picture of a WebP sheet: its part, halved (as a mipmap would be) while it stays [`WIDTH`] wide.
fn sprite(sheet: &Pixels, place: ArtPlace) -> Result<Pixels, String> {
    let (sw, sh, pixels) = sheet;
    let rect = place.rect.unwrap_or([0, 0, *sw, *sh]);
    let (w, h, part) = crop(pixels, (*sw, *sh), rect)?;
    let mut scale = 1;
    while w / (scale * 2) >= WIDTH {
        scale *= 2;
    }
    if scale == 1 {
        return Ok((w, h, part));
    }
    let buffer = image::RgbaImage::from_raw(w, h, part).ok_or("a picture of the wrong size")?;
    let (nw, nh) = ((w / scale).max(1), (h / scale).max(1));
    let small = image::imageops::resize(&buffer, nw, nh, image::imageops::FilterType::Triangle);
    Ok((nw, nh, small.into_raw()))
}

fn image(w: u32, h: u32, pixels: Vec<u8>) -> Result<Arc<RenderImage>, String> {
    let buffer = image::RgbaImage::from_raw(w, h, pixels).ok_or("a picture of the wrong size")?;
    Ok(Arc::new(RenderImage::new(SmallVec::from_elem(image::Frame::new(buffer), 1))))
}

/// An icon as PoB draws a passive not allocated: half as bright, its colours a little greyed.
fn dimmed(pixels: &[u8]) -> Vec<u8> {
    let mut out = pixels.to_vec();
    for p in out.as_chunks_mut::<4>().0 {
        let (b, g, r) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
        let grey = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        for c in &mut p[..3] {
            *c = ((f32::from(*c) * 0.6 + grey * 0.4) * 0.5).round() as u8;
        }
    }
    out
}

/// A sheet's file, uncompressed.
fn read(path: &Path) -> Result<Vec<u8>, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if path.extension().is_some_and(|e| e == "zst") {
        let mut out = Vec::new();
        ruzstd::decoding::StreamingDecoder::new(bytes.as_slice())
            .map_err(|e| e.to_string())?
            .read_to_end(&mut out)
            .map_err(|e| e.to_string())?;
        Ok(out)
    } else {
        Ok(bytes)
    }
}

/// The pictures `names` from the sheets of `folder` (PoB's TreeData folder of the tree version): `sheets` gives each
/// sheet's pictures and where they are. Each sheet is read once; the pictures not found are left out. The icons
/// (the "skills…" sheets) get a dimmed copy too; the "skills-disabled…" sheets are the same pictures, not read.
pub fn load(folder: &Path, sheets: &HashMap<String, HashMap<String, ArtPlace>>, names: &HashSet<String>) -> Art {
    let mut art = Art::default();
    let mut files: Vec<&String> = sheets.keys().filter(|f| !f.starts_with("skills-disabled")).collect();
    // The same picture in two sheets: the larger copy (sheets are named "skills_64_64…", "skills_128_128…").
    files.sort_by_key(|f| std::cmp::Reverse(f.split('_').nth(1).and_then(|w| w.parse::<u32>().ok()).unwrap_or(0)));
    for file in files {
        let icons = file.starts_with("skills");
        let wanted: Vec<(&String, ArtPlace)> = sheets[file]
            .iter()
            .filter(|(name, place)| place.layer > 0 && names.contains(*name) && !art.lit.contains_key(*name))
            .map(|(name, place)| (name, *place))
            .collect();
        if wanted.is_empty() {
            continue;
        }
        let bytes = match read(&folder.join(file)) {
            Ok(b) => b,
            Err(e) => {
                log::warn!("tree pictures {file}: {e}");
                continue;
            }
        };
        // A WebP sheet is one picture, decoded once; a DDS sheet's layers are decoded as they're asked for.
        let read_picture: Box<dyn Fn(ArtPlace) -> Result<Pixels, String> + '_> = if file.ends_with(".webp") {
            match webp(&bytes) {
                Ok(sheet) => Box::new(move |place| sprite(&sheet, place)),
                Err(e) => {
                    log::warn!("tree pictures {file}: {e}");
                    continue;
                }
            }
        } else {
            match parse(&bytes) {
                Ok(sheet) => Box::new(move |place| sheet.picture(place)),
                Err(e) => {
                    log::warn!("tree pictures {file}: {e}");
                    continue;
                }
            }
        };
        for (name, place) in wanted {
            match read_picture(place).and_then(|(w, h, pixels)| images(w, h, pixels, icons)) {
                Ok((lit, dim)) => {
                    art.lit.insert(name.clone(), lit);
                    if let Some(dim) = dim {
                        art.dim.insert(name.clone(), dim);
                    }
                }
                Err(e) => log::warn!("tree picture {name} in {file}: {e}"),
            }
        }
    }
    art
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A DDS header for a texture array: DX10, `format` (DXGI), `layers` pictures `w` × `h` with `mips` copies.
    fn header(w: u32, h: u32, mips: u32, format: u32, layers: u32) -> Vec<u8> {
        let mut out = vec![0u8; 148];
        out[..4].copy_from_slice(b"DDS ");
        out[4..8].copy_from_slice(&124u32.to_le_bytes());
        out[12..16].copy_from_slice(&h.to_le_bytes());
        out[16..20].copy_from_slice(&w.to_le_bytes());
        out[28..32].copy_from_slice(&mips.to_le_bytes());
        out[84..88].copy_from_slice(b"DX10");
        out[128..132].copy_from_slice(&format.to_le_bytes());
        out[140..144].copy_from_slice(&layers.to_le_bytes());
        out
    }

    #[test]
    fn a_layer_is_read_from_its_copy_about_64_wide() {
        // Two RGBA layers, 128 wide with copies of 64, 32 and 16: each layer's copies follow it.
        let mut file = header(128, 128, 4, 28, 2);
        let sizes: Vec<usize> = [128usize, 64, 32, 16].iter().map(|s| s * s * 4).collect();
        for layer in 0..2u8 {
            for (mip, size) in sizes.iter().enumerate() {
                // Red: the layer; green: the copy.
                file.extend((0..size / 4).flat_map(|_| [layer, mip as u8, 7, 255]));
            }
        }
        let sheet = parse(&file).unwrap();
        assert_eq!((sheet.layers, sheet.mips, sheet.format), (2, 4, Format::Rgba));
        assert_eq!(sheet.mip(sheet.width), 1);
        let (w, h, pixels) = sheet.picture(ArtPlace { layer: 2, rect: None }).unwrap();
        assert_eq!((w, h), (64, 64));
        // BGRA: blue first.
        assert_eq!(&pixels[..4], &[7, 1, 1, 255]);
        // A part of the layer 128 wide is read from the copy of 64 too, its place halved; one 100 wide from the full
        // size (its half would be under 64).
        let (w, h, pixels) = sheet.picture(ArtPlace { layer: 1, rect: Some([0, 8, 128, 64]) }).unwrap();
        assert_eq!((w, h, pixels[1]), (64, 32, 1));
        let (w, h, pixels) = sheet.picture(ArtPlace { layer: 1, rect: Some([10, 20, 100, 90]) }).unwrap();
        assert_eq!((w, h, pixels[1]), (100, 90, 0));
        assert!(sheet.pixels(2, 0).is_err());
        assert!(sheet.picture(ArtPlace { layer: 0, rect: None }).is_err());
        assert!(parse(b"PNG not a DDS file").is_err());
    }

    #[test]
    fn a_part_is_cut_from_its_picture() {
        // 3 × 2 pixels, each pixel's first byte its place.
        let pixels: Vec<u8> = (0..6u8).flat_map(|i| [i, 0, 0, 255]).collect();
        let (w, h, part) = crop(&pixels, (3, 2), [1, 0, 2, 2]).unwrap();
        assert_eq!((w, h), (2, 2));
        assert_eq!(part.as_chunks::<4>().0.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![1, 2, 4, 5]);
        // Cut to the picture; outside it, nothing.
        assert_eq!(crop(&pixels, (3, 2), [2, 1, 5, 5]).unwrap().2[0], 5);
        assert!(crop(&pixels, (3, 2), [3, 0, 1, 1]).is_err());
    }

    #[test]
    fn a_webp_sheets_pictures_are_read_by_their_part() {
        // A sheet of two pictures side by side, 160 × 70: red on the left, blue on the right.
        let mut sheet = image::RgbaImage::new(160, 70);
        for (x, _, p) in sheet.enumerate_pixels_mut() {
            *p = if x < 80 { image::Rgba([255, 0, 0, 255]) } else { image::Rgba([0, 0, 255, 128]) };
        }
        let mut bytes = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut bytes)
            .encode(sheet.as_raw(), 160, 70, image::ExtendedColorType::Rgba8)
            .unwrap();
        let read = webp(&bytes).unwrap();
        assert_eq!((read.0, read.1), (160, 70));
        // BGRA, the right picture kept at its size (80 isn't twice 64).
        let (w, h, pixels) = sprite(&read, ArtPlace { layer: 1, rect: Some([80, 0, 80, 70]) }).unwrap();
        assert_eq!((w, h), (80, 70));
        assert_eq!(&pixels[..4], &[255, 0, 0, 128]);
        // The whole sheet is halved once: 160 wide is twice 64 and more.
        let (w, h, _) = sprite(&read, ArtPlace { layer: 1, rect: None }).unwrap();
        assert_eq!((w, h), (80, 35));
    }

    #[test]
    fn bc_copies_take_whole_blocks() {
        assert_eq!(Format::Bc1.bytes(64, 64), 16 * 16 * 8);
        assert_eq!(Format::Bc7.bytes(2, 2), 16);
        assert_eq!(Format::Bc7.bytes(76, 78), 19 * 20 * 16);
    }

    /// Reads every picture of the trees `POVER_TREES` names (as "0_5,1_0") with the Path of Building installed, and
    /// checks the drawing's icons and frames are there and see-through around:
    /// `POVER_WORKER_EXE=<abs path>/target/debug/pover.exe POVER_TREES=0_5,1_0 cargo test -p pover reads_pobs_pictures
    /// -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn reads_pobs_pictures() {
        use pover_core::pob::{Request, TreeData};
        let install = pover_core::pob::find_install(None).expect("Path of Building installed");
        let client = crate::pob::Pob::new(install.dir.clone(), crate::win32::shell::documents());
        for version in std::env::var("POVER_TREES").expect("POVER_TREES").split(',') {
            let data: TreeData =
                futures::executor::block_on(client.get(Request::TreeOf { version: version.into() })).unwrap();
            assert_eq!(data.version, version);
            let folder = install.dir.join(&data.folder);
            let names: HashSet<String> = data.sheets.values().flat_map(|n| n.keys().cloned()).collect();
            let art = load(&folder, &data.sheets, &names);
            let drawn: HashSet<&String> =
                data.nodes.iter().flat_map(|n| n.icon.iter().chain(n.frames.iter().flatten())).collect();
            let missing: Vec<&&String> = drawn.iter().filter(|n| !art.lit.contains_key(n.as_str())).collect();
            println!(
                "{version}: {} sheets, {} pictures named, {} read ({} dimmed); the drawing's {}, {} missing {:?}",
                data.sheets.len(),
                names.len(),
                art.lit.len(),
                art.dim.len(),
                drawn.len(),
                missing.len(),
                missing.iter().take(5).collect::<Vec<_>>()
            );
            assert!(missing.len() * 50 < drawn.len(), "{version}");
            // A dimmed icon is darker.
            let name = art.dim.keys().next().unwrap();
            let sum = |i: &Arc<RenderImage>| i.as_bytes(0).unwrap().iter().map(|&b| u64::from(b)).sum::<u64>();
            assert!(sum(&art.dim[name]) < sum(&art.lit[name]));
            let frame = &art.lit["PSSkillFrame"];
            let px = frame.as_bytes(0).unwrap();
            // A frame's corner is see-through, its ring not.
            println!("  PSSkillFrame {}×{}", frame.size(0).width.0, frame.size(0).height.0);
            assert_eq!(px[3], 0);
            assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] > 200));
        }
    }
}
