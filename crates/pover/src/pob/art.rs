//! The passive tree's pictures, read from Path of Building's own files: each tree version's folder (`TreeData/0_5`)
//! holds sheets of pictures, zstd-compressed DDS texture arrays (BC1 or BC7), one picture per layer with its smaller
//! copies (mipmaps). Pover reads the pictures its drawing uses, each from its smallest copy still about 64 pixels
//! wide, as images GPUI paints.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::sync::Arc;

use gpui::RenderImage;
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

    /// The copy a picture is read from: the smallest still [`WIDTH`] wide.
    fn mip(&self) -> u32 {
        (0..self.mips).rev().find(|&m| self.size(m).0 >= WIDTH).unwrap_or(0)
    }

    /// A layer's picture (from 0) at copy `mip`, as BGRA pixels, with its size.
    fn pixels(&self, layer: u32, mip: u32) -> Result<(u32, u32, Vec<u8>), String> {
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

    /// A layer's picture (from 0), and a dimmed copy of it when `dim`.
    fn images(&self, layer: u32, dim: bool) -> Result<(Arc<RenderImage>, Option<Arc<RenderImage>>), String> {
        let (w, h, pixels) = self.pixels(layer, self.mip())?;
        let dimmed = dim.then(|| image(w, h, dimmed(&pixels))).transpose()?;
        Ok((image(w, h, pixels)?, dimmed))
    }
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
/// sheet's pictures and their layers, from 1. Each sheet is read once; the pictures not found are left out. The icons
/// (the "skills…" sheets) get a dimmed copy too; the "skills-disabled…" sheets are the same pictures, not read.
pub fn load(folder: &Path, sheets: &HashMap<String, HashMap<String, u32>>, names: &HashSet<String>) -> Art {
    let mut art = Art::default();
    let mut files: Vec<&String> = sheets.keys().filter(|f| !f.starts_with("skills-disabled")).collect();
    // The same picture in two sheets: the larger copy (sheets are named "skills_64_64…", "skills_128_128…").
    files.sort_by_key(|f| std::cmp::Reverse(f.split('_').nth(1).and_then(|w| w.parse::<u32>().ok()).unwrap_or(0)));
    for file in files {
        let icons = file.starts_with("skills");
        let wanted: Vec<(&String, u32)> = sheets[file]
            .iter()
            .filter(|(name, _)| names.contains(*name) && !art.lit.contains_key(*name))
            .map(|(name, layer)| (name, *layer))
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
        let sheet = match parse(&bytes) {
            Ok(s) => s,
            Err(e) => {
                log::warn!("tree pictures {file}: {e}");
                continue;
            }
        };
        for (name, layer) in wanted {
            match sheet.images(layer.saturating_sub(1), icons) {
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
        assert_eq!(sheet.mip(), 1);
        let (w, h, pixels) = sheet.pixels(1, sheet.mip()).unwrap();
        assert_eq!((w, h), (64, 64));
        // BGRA: blue first.
        assert_eq!(&pixels[..4], &[7, 1, 1, 255]);
        assert!(sheet.pixels(2, 0).is_err());
        assert!(parse(b"PNG not a DDS file").is_err());
    }

    #[test]
    fn bc_copies_take_whole_blocks() {
        assert_eq!(Format::Bc1.bytes(64, 64), 16 * 16 * 8);
        assert_eq!(Format::Bc7.bytes(2, 2), 16);
        assert_eq!(Format::Bc7.bytes(76, 78), 19 * 20 * 16);
    }

    /// Reads every sheet of the tree version in PoB's folder (`POVER_TREE_DATA`, as
    /// `…\Path of Building Community (PoE2)\TreeData\0_5`) and checks the pictures are there and see-through around.
    #[test]
    #[ignore]
    fn reads_pobs_sheets() {
        let folder = std::path::PathBuf::from(std::env::var("POVER_TREE_DATA").expect("POVER_TREE_DATA"));
        let tree: serde_json::Value =
            serde_json::from_slice(&std::fs::read(folder.join("tree.json")).unwrap()).unwrap();
        let sheets: HashMap<String, HashMap<String, u32>> = serde_json::from_value(tree["ddsCoords"].clone()).unwrap();
        let sheets: HashMap<String, HashMap<String, u32>> = sheets
            .into_iter()
            .filter(|(f, _)| f.starts_with("skills") || f.starts_with("group-background") || f.starts_with("jewel"))
            .collect();
        for (file, names) in &sheets {
            let bytes = read(&folder.join(file)).unwrap();
            let sheet = parse(&bytes).unwrap();
            let stride: usize = (0..sheet.mips).map(|m| sheet.format.bytes(sheet.size(m).0, sheet.size(m).1)).sum();
            println!(
                "{file}: {:?} {}×{} {} copies, {} layers",
                sheet.format, sheet.width, sheet.height, sheet.mips, sheet.layers
            );
            assert_eq!(sheet.data.len(), stride * sheet.layers as usize, "{file}");
            assert!(names.values().all(|&l| l >= 1 && l <= sheet.layers), "{file}");
        }
        let names: HashSet<String> = sheets.values().flat_map(|n| n.keys().cloned()).collect();
        let art = load(&folder, &sheets, &names);
        println!("{} lit, {} dimmed", art.lit.len(), art.dim.len());
        assert!(art.lit.len() > 400 && art.dim.len() > 400);
        // A dimmed icon is darker.
        let name = art.dim.keys().next().unwrap();
        let sum = |i: &Arc<RenderImage>| i.as_bytes(0).unwrap().iter().map(|&b| u64::from(b)).sum::<u64>();
        assert!(sum(&art.dim[name]) < sum(&art.lit[name]));
        let frame = &art.lit["PSSkillFrame"];
        let px = frame.as_bytes(0).unwrap();
        // A frame's corner is see-through, its ring not.
        assert_eq!(px[3], 0);
        assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] == 255));
    }
}
