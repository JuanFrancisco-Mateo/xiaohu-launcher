//! What [`super`] makes, as files to look at: `XIAOHU_NATIVE_MVFG_SHOTS=<n>` writes a set of pictures (PNG) every so many frames, four sets at the most,
//! into the folder `XIAOHU_NATIVE_CAPTURE` names: `mvfg-<frame>-0-real.png`, the generated ones in their order, and the engine's next. The other pictures
//! of a run never show a generated one: a frame somebody wants a picture of is shown as it is.
//!
//! Without the interface, as the generator sees them. In HDR they are the stored numbers, which look pale. The frame a set is taken of takes longer.
use std::path::{Path, PathBuf};

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::d3d::err;

const SETS: u32 = 4;

pub(super) struct Shots {
    folder: PathBuf,
    every: u64,
    frames: u64,
    sets: u32,
    /// Sets whose list may still be on its way: after so many more frames it is not.
    waits: Vec<(u32, Vec<One>)>,
}

/// A picture in memory of the processor's.
struct One {
    file: PathBuf,
    memory: ID3D12Resource,
    lies: D3D12_SUBRESOURCE_FOOTPRINT,
}

/// What a set's pictures are called.
fn names(frame: u64, made: usize) -> Vec<String> {
    let middle = (1..=made).map(|k| format!("mvfg-{frame}-{k}-made-of-{made}.png"));
    std::iter::once(format!("mvfg-{frame}-0-real.png")).chain(middle).chain([format!("mvfg-{frame}-{}-real.png", made + 1)]).collect()
}

impl Shots {
    /// None: nobody wants any.
    pub(super) fn wanted() -> Option<Shots> {
        let every = std::env::var("XIAOHU_NATIVE_MVFG_SHOTS").ok()?.trim().parse().ok().filter(|&n: &u64| n > 0)?;
        let folder = std::env::var_os("XIAOHU_NATIVE_CAPTURE").map(PathBuf::from).filter(|f| f.is_dir());
        let Some(folder) = folder else {
            tracing::warn!("MVFG: no pictures of what it makes: XIAOHU_NATIVE_CAPTURE names no folder");
            return None;
        };
        tracing::info!("MVFG: what it makes is written down every {every} frames, {SETS} times");
        Some(Shots::to(folder, every))
    }

    fn to(folder: PathBuf, every: u64) -> Shots {
        Shots { folder, every, frames: 0, sets: 0, waits: Vec::new() }
    }

    /// A frame is recorded. Whether its pictures are wanted. (Sets the card is through with are written by a thread of their own.)
    pub(super) fn goes_on(&mut self) -> bool {
        self.frames += 1;
        self.waits.iter_mut().for_each(|(left, _)| *left = left.saturating_sub(1));
        for (_, set) in self.waits.extract_if(.., |(left, _)| *left == 0) {
            if let Err(e) = std::thread::Builder::new().name("pc-mvfg-shots".into()).spawn(move || set.iter().for_each(One::write)) {
                tracing::warn!("MVFG: a set of pictures is not written: {e}");
            }
        }
        self.sets < SETS && self.frames.is_multiple_of(self.every)
    }

    /// The set of this frame: the engine's picture before, those made, and its next. `runs`: that many frames later the list has run.
    ///
    /// # Safety
    /// `list` is open; the pictures are at home and live until it has run.
    pub(super) unsafe fn take(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, pictures: &[&ID3D12Resource], runs: u32) {
        self.sets += 1;
        let files = names(self.frames, pictures.len().saturating_sub(2));
        // SAFETY: the caller's.
        let set = pictures.iter().zip(files).map(|(picture, file)| unsafe { back(device, list, picture) }.map(|(memory, lies)| One { file: self.folder.join(file), memory, lies }));
        match set.collect() {
            Ok(set) => self.waits.push((runs, set)),
            Err(why) => tracing::warn!("MVFG: a set of pictures is not taken: {why}"),
        }
    }
}

/// Records a copy of `picture` into memory of the processor's.
///
/// # Safety
/// As [`Shots::take`].
unsafe fn back(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, picture: &ID3D12Resource) -> Result<(ID3D12Resource, D3D12_SUBRESOURCE_FOOTPRINT), String> {
    let (mut at, mut bytes) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
    let mut memory: Option<ID3D12Resource> = None;
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    // SAFETY: questions about a live texture, a plain creation, and a copy of all of it into a buffer made for that. (Copies read what is at home.)
    unsafe {
        device.GetCopyableFootprints(&picture.GetDesc(), 0, 1, 0, Some(&mut at), None, None, Some(&mut bytes));
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut memory).map_err(err("memory for a picture"))?;
        let memory = memory.ok_or("no memory for a picture")?;
        let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: kind, Anonymous: what };
        let from = place(picture, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
        let into = place(&memory, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: at });
        list.CopyTextureRegion(&into, 0, 0, 0, &from, None);
        Ok((memory, at.Footprint))
    }
}

/// Red, green and blue of eight bits each, of rows that lie `pitch` apart.
fn texels(all: &[u8], format: DXGI_FORMAT, [width, height]: [usize; 2], pitch: usize) -> Option<Vec<u8>> {
    let one: fn([u8; 4]) -> [u8; 3] = match super::passes::plain(format) {
        DXGI_FORMAT_R8G8B8A8_UNORM => |t| [t[0], t[1], t[2]],
        DXGI_FORMAT_B8G8R8A8_UNORM => |t| [t[2], t[1], t[0]],
        DXGI_FORMAT_R10G10B10A2_UNORM => |t| [2, 12, 22].map(|by| (u32::from_le_bytes(t) >> by) as u8),
        _ => return None,
    };
    let rows = all.chunks(pitch).take(height).flat_map(|row| row[..4 * width].chunks_exact(4));
    Some(rows.flat_map(|t| one([t[0], t[1], t[2], t[3]])).collect())
}

impl One {
    fn write(&self) {
        match self.png().and_then(|png| std::fs::write(&self.file, png).map_err(|e| e.to_string())) {
            Ok(()) => tracing::info!("MVFG: {} written", name(&self.file)),
            Err(why) => tracing::warn!("MVFG: {}: {why}", name(&self.file)),
        }
    }

    fn png(&self) -> Result<Vec<u8>, String> {
        let lies = &self.lies;
        let mut at = std::ptr::null_mut();
        // SAFETY: the card is through with it ([`Shots::goes_on`]); read within its size, while it is mapped.
        let texels = unsafe {
            self.memory.Map(0, None, Some(&mut at)).map_err(err("a picture"))?;
            let all = std::slice::from_raw_parts(at.cast::<u8>(), self.memory.GetDesc().Width as usize);
            let texels = texels(all, lies.Format, [lies.Width as usize, lies.Height as usize], lies.RowPitch as usize);
            self.memory.Unmap(0, None);
            texels
        };
        let texels = texels.ok_or_else(|| format!("a picture of format {} is not written down", lies.Format.0))?;
        Ok(super::super::pictures::png([lies.Width, lies.Height], &texels))
    }
}

fn name(file: &Path) -> std::borrow::Cow<'_, str> {
    file.file_name().unwrap_or_default().to_string_lossy()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_is_called_in_the_order_it_is_shown() {
        assert_eq!(names(400, 2), ["mvfg-400-0-real.png", "mvfg-400-1-made-of-2.png", "mvfg-400-2-made-of-2.png", "mvfg-400-3-real.png"]);
    }

    #[test]
    fn four_sets_are_wanted_and_no_more() {
        let mut shots = Shots::to(PathBuf::new(), 3);
        let mut at = Vec::new();
        for frame in 1..=30 {
            if shots.goes_on() {
                shots.sets += 1;
                at.push(frame);
            }
        }
        assert_eq!(at, [3, 6, 9, 12]);
    }

    #[test]
    fn colours_come_out_of_each_format_in_their_order() {
        // (Two texels in a row, and eight bytes that are nobody's.)
        let rows: Vec<u8> = [[1, 2, 3, 255, 4, 5, 6, 255], [9; 8], [7, 8, 9, 255, 10, 11, 12, 255], [9; 8]].concat();
        assert_eq!(texels(&rows, DXGI_FORMAT_R8G8B8A8_TYPELESS, [2, 2], 16).unwrap(), [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(texels(&rows, DXGI_FORMAT_B8G8R8A8_UNORM, [2, 1], 16).unwrap(), [3, 2, 1, 6, 5, 4]);
        let ten = (1023u32 | 512 << 10 | 4 << 20 | 3 << 30).to_le_bytes();
        assert_eq!(texels(&ten, DXGI_FORMAT_R10G10B10A2_UNORM, [1, 1], 4).unwrap(), [255, 128, 1]);
        assert!(texels(&ten, DXGI_FORMAT_R16G16B16A16_FLOAT, [1, 1], 8).is_none());
    }
}
