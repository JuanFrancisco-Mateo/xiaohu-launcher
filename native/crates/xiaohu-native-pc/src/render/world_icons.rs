//! `XIAOHU_NATIVE_FG_WORLD_ICONS=1` (off): the engine's icons that hang on a place in the world, in the pictures frame generation makes. From Classic's
//! `world_icons.rs` (GPL-3.0-or-later).
//!
//! The engine draws its interface into a picture of its own. A generated picture lies between two of the engine's and shows the world half way; the
//! interface laid over it is that of the later one, whole. What is fixed to the screen is right that way. An icon over a person, a car or a door is not:
//! it is ahead of its place by half the way it goes in a frame, and right again in the engine's own picture, so it shakes against the world as soon as
//! the camera turns.
//!
//! Here the card compares the interface with the one before (`shaders/world_icons.hlsl`): the small pieces that stand free in both, look the same and are
//! in another place now. The present draws the interface of a generated picture without those, and each of them where it was on its way
//! (`screen_moved.rs`). Everything else stays as it is: a piece that is large, touches another, changed, or is not found again.
//!
//! Not for a present without a picture of its own for the interface (3840x2160), nor for Streamline's and Intel's pictures, which get their interface there.
use std::sync::{Mutex, OnceLock};
use std::thread::JoinHandle;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::core::Interface;

use super::generate::{self, Lie};
use super::passes::{self, Pass};
use crate::d3d::err;

const CODE: [&[u8]; 3] = [
    include_bytes!("../../shaders/world_icons_0.dxil"),
    include_bytes!("../../shaders/world_icons_1.dxil"),
    include_bytes!("../../shaders/world_icons_2.dxil"),
];
/// The most cells the interface is cut into, across and down.
const GRID: [u32; 2] = [96, 54];
/// The bounds of what is in a cell are seven bits each.
const MOST_CELL: u32 = 127;
/// Bytes of a `Thing` in the program, and how many there are.
const THING: u64 = 288;
const THINGS: u64 = 64;
/// How many pieces move at the most, and the bytes of what is found: a head, and 32 each.
pub(super) const MOVES: u32 = 16;
const FOUND: u64 = 16 + MOVES as u64 * 32;
const WORDS: usize = 20;

pub(super) fn on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| xiaohu_native_core::switch::on("XIAOHU_NATIVE_FG_WORLD_ICONS")) && seen::their_turn()
}

/// How an interface of `size` is cut: a cell's side in texels, and cells across and down. None: too large, or hardly there.
fn grid(size: [u32; 2]) -> Option<(u32, [u32; 2])> {
    if size[0] < 640 || size[1] < 360 {
        return None;
    }
    let cell = size[0].div_ceil(GRID[0]).max(size[1].div_ceil(GRID[1]));
    (cell <= MOST_CELL).then(|| (cell, size.map(|s| s.div_ceil(cell))))
}

/// How much of the way back to the frame before an icon is in generated picture `i` (from 0) of `each`.
pub(super) fn way_back(i: usize, each: u32) -> f32 {
    1.0 - (i as f32 + 1.0) / (each as f32 + 1.0)
}

/// The rows of `to_earlier` (vectors are rows) that a far place's x, y and w come from: only the camera's turn is left of it.
fn turn_rows(m: &[[f32; 4]; 4], inverted: bool) -> [[f32; 4]; 3] {
    let far = if inverted { 0.0 } else { 1.0 };
    [0, 1, 3].map(|k| [m[0][k], m[1][k], m[2][k] * far + m[3][k], 0.0])
}

/// A buffer of ours on the card that programs write.
fn buffer(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    committed(device, &heap, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON)
}

fn committed(device: &ID3D12Device, heap: &D3D12_HEAP_PROPERTIES, bytes: u64, flags: D3D12_RESOURCE_FLAGS, state: D3D12_RESOURCE_STATES) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made) }.map_err(err("a buffer for the interface's icons"))?;
    made.ok_or_else(|| "no buffer for the interface's icons".into())
}

/// What the pieces of one frame that moved are written to, and its pictures are drawn from.
pub(super) fn moves(device: &ID3D12Device) -> Result<ID3D12Resource, String> {
    buffer(device, FOUND)
}

struct Kept {
    passes: [Pass; 3],
    flags: ID3D12Resource,
    cells: ID3D12Resource,
    /// The pieces of the interface before, and of the one looked at now, by turns.
    things: [ID3D12Resource; 2],
}

impl Kept {
    fn new(device: &ID3D12Device) -> Result<Kept, String> {
        let pass = |code| Pass::with_buffers(device, code, WORDS as u32, 1, 0, [1, 4]);
        let cells = u64::from(GRID[0] * GRID[1]) * 4;
        Ok(Kept {
            passes: [pass(CODE[0])?, pass(CODE[1])?, pass(CODE[2])?],
            flags: buffer(device, cells)?,
            cells: buffer(device, cells)?,
            things: [buffer(device, THING * THINGS)?, buffer(device, THING * THINGS)?],
        })
    }
}

/// What goes from frame to frame. It stays for as long as the window does: lists on their way have it.
#[derive(Default)]
pub(super) struct Icons {
    kept: Option<Kept>,
    /// A thread of its own makes the programs: the one that shows frames is not to wait for them.
    making: Option<JoinHandle<Result<Kept, String>>>,
    broken: bool,
    turn: usize,
    /// The other of `things` is of the frame before this one, whose interface had this size.
    before: Option<[u32; 2]>,
}

/// The interface of a frame, and how the camera turned to it.
pub(super) struct Look<'a> {
    /// At home.
    pub(super) over: &'a ID3D12Resource,
    pub(super) format: DXGI_FORMAT,
    /// How much of the picture's width it takes, in the middle ([`super::laid::Wanted::places`]).
    pub(super) fit: f32,
    pub(super) to_earlier: [[f32; 4]; 4],
    pub(super) inverted: bool,
    /// The frame before has nothing to do with this one.
    pub(super) reset: bool,
}

impl Icons {
    /// The next look has nothing before it.
    pub(super) fn anew(&mut self) {
        self.before = None;
    }

    /// Whether all of it is there; the first time it is made.
    pub(super) fn ready(&mut self, device: &ID3D12Device) -> bool {
        if self.kept.is_some() || self.broken {
            return self.kept.is_some();
        }
        let made = match self.making.take() {
            Some(making) if !making.is_finished() => {
                self.making = Some(making);
                return false;
            }
            Some(making) => making.join().unwrap_or_else(|_| Err("its thread ended early".into())),
            None => {
                let device = device.clone();
                match std::thread::Builder::new().name("pc-icons".into()).spawn(move || Kept::new(&device)) {
                    Ok(making) => {
                        self.making = Some(making);
                        return false;
                    }
                    Err(e) => Err(format!("no thread makes them: {e}")),
                }
            }
        };
        match made {
            Ok(kept) => {
                tracing::info!("frame generation: icons that hang on the world go with it in generated pictures (XIAOHU_NATIVE_FG_WORLD_ICONS)");
                self.kept = Some(kept);
            }
            Err(why) => {
                tracing::warn!("frame generation: icons that hang on the world stay as they are: {why}");
                self.broken = true;
            }
        }
        self.kept.is_some()
    }

    /// Records the look at a frame's interface; what moved goes into `moves`. False: nothing is recorded, and the interface is to be drawn as it is.
    ///
    /// # Safety
    /// `list` is open, and all that is named lives until it has run, as does this.
    pub(super) unsafe fn record(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, look: &Look, moves: &ID3D12Resource) -> bool {
        // SAFETY: a plain question about a live texture.
        let desc = unsafe { look.over.GetDesc() };
        let size = [desc.Width as u32, desc.Height];
        let before = self.before.take();
        let sane = look.to_earlier.iter().flatten().all(|v| v.is_finite());
        let (Some(kept), Some((cell, [across, down]))) = (&mut self.kept, grid(size)) else { return false };
        let follows = before == Some(size) && !look.reset && sane;
        self.turn = 1 - self.turn;
        // (By how much the picture is wider than the interface: 0 for as wide.)
        let wider = if look.fit < 1.0 { 1.0 / look.fit } else { 0.0 };
        let mut words = [0; WORDS];
        words[..8].copy_from_slice(&[size[0], size[1], cell, across, down, u32::from(!follows), wider.to_bits(), 0]);
        if follows {
            for (to, row) in words[8..].chunks_exact_mut(4).zip(turn_rows(&look.to_earlier, look.inverted)) {
                to.copy_from_slice(&row.map(f32::to_bits));
            }
        }
        // SAFETY: live buffers.
        let at = |b: &ID3D12Resource| unsafe { b.GetGPUVirtualAddress() };
        let [now, last] = [self.turn, 1 - self.turn].map(|i| at(&kept.things[i]));
        let (flags, cells) = (at(&kept.flags), at(&kept.cells));
        let seen = [Some((look.over, passes::plain(look.format)))];
        // SAFETY: the caller's; ours live as long as this.
        unsafe {
            generate::turn(list, &[look.over], Lie::Home, Lie::Read);
            let groups = [[across.div_ceil(8), down.div_ceil(8)], [across, down], [1, 1]];
            for (pass, groups) in kept.passes.iter_mut().zip(groups) {
                pass.run_with(device, list, &words, &seen, &[], &[last, flags, cells, now, at(moves)], groups);
                passes::written(list);
            }
            generate::turn(list, &[look.over], Lie::Read, Lie::Home);
            seen::looks(device, list, look.over, moves, follows);
        }
        self.before = Some(size);
        true
    }
}

/// `XIAOHU_NATIVE_FG_WORLD_ICONS_TEST=1`: twelve round marks of ours in the interface, twenty metres round the place the camera was at first, laid where the
/// engine's camera of each frame sees them, as an icon of the engine's is. For looking at it where no such icon is at hand. With a folder in the place of 1
/// it is also written down where they are and what the card found of it ([`seen`]).
pub(super) mod marks {
    use super::*;
    use crate::render::generate::View;

    const AROUND: usize = 12;
    const FAR: f64 = 20.0;
    /// The side of a mark in an interface 3840 texels wide.
    const SIDE: u32 = 64;
    const PITCH: u32 = 1024;

    pub(crate) fn asked() -> bool {
        seen::marks()
    }

    /// The marks' places round `camera`, whose up axis is `up`: in the plane of the two axes of the world that lie flattest.
    fn places(camera: [f64; 3], up: [f64; 3]) -> [[f64; 3]; AROUND] {
        let tall = (0..3).max_by(|&a, &b| up[a].abs().total_cmp(&up[b].abs())).unwrap_or(2);
        std::array::from_fn(|i| {
            let (s, c) = (i as f64 / AROUND as f64 * std::f64::consts::TAU).sin_cos();
            let mut at = camera;
            at[(tall + 1) % 3] += FAR * c;
            at[(tall + 2) % 3] += FAR * s;
            at
        })
    }

    /// Where a camera has a place, in its clip space divided; none: behind it.
    fn sees(view: &View, at: [f64; 3]) -> Option<[f64; 2]> {
        let through = |v: [f64; 4], m: &generate::M4| -> [f64; 4] { std::array::from_fn(|j| (0..4).map(|k| v[k] * m[k][j]).sum()) };
        let clip = through(through([at[0], at[1], at[2], 1.0], &view.from_world), &view.to_clip);
        (clip[3] > 1e-3).then(|| [clip[0] / clip[3], clip[1] / clip[3]])
    }

    /// The first texel of a mark `side` wide whose middle is at `seen`; none: not whole in the interface.
    pub(super) fn corner(seen: [f64; 2], size: [u32; 2], fit: f32, side: u32) -> Option<[u32; 2]> {
        let uv = [(seen[0] * 0.5) / f64::from(fit) + 0.5, 0.5 - seen[1] * 0.5];
        let at = [0, 1].map(|i| uv[i] * f64::from(size[i]) - f64::from(side) * 0.5);
        let whole = [0, 1].iter().all(|&i| at[i] >= 2.0 && at[i] + f64::from(side) + 2.0 <= f64::from(size[i]));
        whole.then(|| at.map(|v| v.round() as u32))
    }

    /// A disc in magenta with a green ring, its colours multiplied by how much it covers, as the interface's are.
    pub(super) fn texel(x: u32, y: u32, side: u32) -> [u8; 4] {
        let half = f64::from(side) * 0.5;
        let far = (f64::from(x) + 0.5 - half).hypot(f64::from(y) + 0.5 - half) / half;
        let covers = ((0.96 - far) * half * 0.5).clamp(0.0, 1.0);
        let colour = if far > 0.68 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 1.0] };
        let byte = |v: f64| (v * covers * 255.0).round() as u8;
        [byte(colour[0]), byte(colour[1]), byte(colour[2]), byte(1.0)]
    }

    /// Lays the marks into `over`, ours, which was just copied into and is to be again. (Only one of eight bits a colour.)
    ///
    /// # Safety
    /// An open list; `over` lives until it has run.
    pub(crate) unsafe fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, over: &ID3D12Resource, fit: f32, view: &View) {
        /// Where the camera was, and the marks round that.
        type Round = ([f64; 3], [[f64; 3]; AROUND]);
        static ROUND: Mutex<Option<Round>> = Mutex::new(None);
        /// The marks by device and size. (They stay: a list on its way may have one. The device is kept with them: its address is nobody else's until then.)
        static DRAWN: Mutex<Vec<(ID3D12Device, u32, ID3D12Resource)>> = Mutex::new(Vec::new());
        // SAFETY: a plain question about a live texture.
        let desc = unsafe { over.GetDesc() };
        let format = passes::plain(desc.Format);
        if !matches!(format, DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_B8G8R8A8_UNORM) {
            static TOLD: std::sync::Once = std::sync::Once::new();
            TOLD.call_once(|| tracing::warn!("frame generation: no marks in an interface of format {}", format.0));
            return;
        }
        let row = |i: usize| [0, 1, 2].map(|j| view.to_world[i][j]);
        let (camera, up) = (row(3), row(1));
        let places = {
            let mut round = ROUND.lock().unwrap_or_else(|e| e.into_inner());
            let near = |at: &[f64; 3]| (0..3).map(|i| (at[i] - camera[i]).powi(2)).sum::<f64>().sqrt() <= 4.0 * FAR;
            let known = (*round).filter(|(at, _)| near(at));
            round.insert(known.unwrap_or_else(|| (camera, places(camera, up)))).1
        };
        let size = [desc.Width as u32, desc.Height];
        let side = (SIDE * size[0] / 3840).clamp(16, PITCH / 4);
        let mut drawn = DRAWN.lock().unwrap_or_else(|e| e.into_inner());
        // (Another device: nothing of the one before runs any more.)
        drawn.retain(|(of, ..)| of.as_raw() == device.as_raw());
        if !drawn.iter().any(|&(_, of, _)| of == side) {
            let Ok(made) = upload(device, side) else { return };
            drawn.push((device.clone(), side, made));
        }
        let Some((.., buffer)) = drawn.iter().find(|&&(_, of, _)| of == side) else { return };
        let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: side, Height: side, Depth: 1, RowPitch: PITCH };
        let laid: Vec<_> = places.iter().enumerate().filter_map(|(i, &place)| Some((i, corner(sees(view, place)?, size, fit, side)?))).collect();
        seen::begins(over, size, side, &laid);
        for (_, at) in laid {
            // SAFETY: the caller's list; borrowed pointers nobody releases, and the mark lies whole in the texture.
            unsafe {
                // (Behind the copy of the whole interface, and of a mark that may lie under this one: copies wait for each other only if told.)
                generate::turn(list, &[over], Lie::CopiedInto, Lie::CopiedInto);
                let from = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(buffer),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint } },
                };
                let to = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: std::mem::transmute_copy(over),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
                };
                list.CopyTextureRegion(&to, at[0], at[1], 0, &from, None);
            }
        }
    }

    /// A mark in ordinary memory, which stays.
    fn upload(device: &ID3D12Device, side: u32) -> Result<ID3D12Resource, String> {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_UPLOAD, ..Default::default() };
        let buffer = committed(device, &heap, u64::from(PITCH * side), D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_GENERIC_READ)?;
        let mut at = std::ptr::null_mut();
        // SAFETY: a buffer of so many bytes, which no list reads yet.
        unsafe {
            buffer.Map(0, None, Some(&mut at)).map_err(err("a mark"))?;
            let texels = std::slice::from_raw_parts_mut(at.cast::<u8>(), (PITCH * side) as usize);
            for (y, row) in (0..side).zip(texels.chunks_exact_mut(PITCH as usize)) {
                (0..side).zip(row.chunks_exact_mut(4)).for_each(|(x, to)| to.copy_from_slice(&texel(x, y, side)));
            }
            buffer.Unmap(0, None);
        }
        Ok(buffer)
    }
}

#[path = "world_icons_seen.rs"]
pub(super) mod seen;

#[cfg(test)]
#[path = "world_icons_tests.rs"]
pub(super) mod tests;
