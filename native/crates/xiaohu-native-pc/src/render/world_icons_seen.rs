//! `XIAOHU_NATIVE_FG_WORLD_ICONS_TEST=<a folder that is there>`: one run that says whether icons that hang on the world go with it ([`super`]).
//!
//! The marks of `XIAOHU_NATIVE_FG_WORLD_ICONS_TEST=1` hang in the world, whose places we know. For [`TURN`] frames the icons go with the world, if they are to
//! at all, then for as many they stay as they were, by turns: the run is compared with itself. `icons.csv` in the folder gets, in texels of the interface,
//!
//! ```text
//! frame,<n>,<1: icons go with the world>,<width>,<height>,<a mark's side>
//! mark,<n>,<which>,<x>,<y>,<x in the frame before>,<y in the frame before>      its first texel
//! look,<n>,<1: compared with the frame before>,<moved>,<found>,<too many or broken>
//! piece,<n>,<left>,<top>,<right>,<bottom>,<dx>,<dy>                             what the card found to have moved; dx, dy lead back
//! made,<n>,<i from 0>,<file>                                                   a generated picture as the window got it
//! ```
//!
//! and of some frames while the camera turns the generated pictures are written beside it. A mark's true place in picture `i` of `each` is
//! [`super::way_back`] of the way back from where it is to where it was. Not for measuring how fast anything is.
use std::collections::{BTreeSet, VecDeque};
use std::fmt::Write as _;
use std::fs::File;
use std::io::Write as _;
use std::path::PathBuf;

use super::*;

const NAME: &str = "XIAOHU_NATIVE_FG_WORLD_ICONS_TEST";
/// So many frames with, then as many without.
const TURN: u64 = 150;
/// Pictures are written of frames in which a mark goes so many texels, no more often than every so many frames, and of so many frames in all.
const FAR: u32 = 8;
const APART: u64 = 20;
const MOST: u32 = 48;
/// Read-backs of looks that wait to be used again: a list may still hold the last of them.
const REST: usize = 4;

/// What the switch says.
enum Test {
    No,
    Marks,
    Into(PathBuf),
}

fn test() -> &'static Test {
    static SAID: OnceLock<Test> = OnceLock::new();
    SAID.get_or_init(|| match std::env::var_os(NAME).map(PathBuf::from).filter(|folder| folder.is_dir()) {
        Some(folder) => Test::Into(folder),
        None if xiaohu_native_core::switch::on(NAME) => Test::Marks,
        None => Test::No,
    })
}

/// Whether marks of ours are to be laid into the world.
pub(super) fn marks() -> bool {
    !matches!(test(), Test::No)
}

/// Does `f` with what is written down, if anything is.
fn with<T>(f: impl FnOnce(&mut Seen) -> T) -> Option<T> {
    static KEPT: OnceLock<Option<Mutex<Seen>>> = OnceLock::new();
    let kept = KEPT.get_or_init(|| {
        let Test::Into(folder) = test() else { return None };
        let seen = Seen::new(folder.clone()).inspect_err(|e| tracing::warn!("{NAME}: {}: {e}", folder.display())).ok()?;
        tracing::info!("frame generation: where icons are is written to {}; they go with the world for {TURN} frames, then not for as many", folder.display());
        Some(Mutex::new(seen))
    });
    kept.as_ref().map(|seen| f(&mut seen.lock().unwrap_or_else(|e| e.into_inner())))
}

/// Whether the icons may go with the world in this frame.
pub(super) fn their_turn() -> bool {
    with(|seen| goes(seen.frame)).unwrap_or(true)
}

/// [`Seen::begins`]
pub(super) fn begins(over: &ID3D12Resource, size: [u32; 2], side: u32, marks: &[(usize, [u32; 2])]) {
    with(|seen| seen.begins(over, size, side, marks));
}

/// [`Seen::looks`]
///
/// # Safety
/// `list` is open; `moves` was written by programs before it in this list and lives until it has run.
pub(super) unsafe fn looks(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, over: &ID3D12Resource, moves: &ID3D12Resource, follows: bool) {
    // SAFETY: the caller's.
    with(|seen| unsafe { seen.looks(device, list, over, moves, follows) });
}

/// Generated picture `i` (from 0) of the frame whose interface is `over` is drawn into `buffer`, which lies as a target and does so again after this.
///
/// # Safety
/// `list` is open, and `buffer` lives until it has run.
pub(in super::super) unsafe fn made(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, over: Option<&ID3D12Resource>, buffer: &ID3D12Resource, i: usize) {
    if let Some(over) = over {
        // SAFETY: the caller's.
        with(|seen| unsafe { seen.made(device, list, over, buffer, i) });
    }
}

fn goes(frame: u64) -> bool {
    (frame / TURN).is_multiple_of(2)
}

/// What the card writes for us, and then `mark` at `at`.
struct Waits {
    back: ID3D12Resource,
    at: u64,
    mark: u32,
    of: Of,
}

enum Of {
    Look { frame: u64, follows: bool },
    Picture { frame: u64, i: usize, laid: D3D12_SUBRESOURCE_FOOTPRINT },
}

pub(super) struct Seen {
    folder: PathBuf,
    lines: File,
    /// Frames since the start, from 1.
    frame: u64,
    /// Of which frame an interface is, by its address. (Each frame that waits to be shown has one of its own.)
    of: VecDeque<(usize, u64)>,
    /// Where the marks were in the frame before.
    marks: Vec<(usize, [u32; 2])>,
    waits: Vec<Waits>,
    free: VecDeque<ID3D12Resource>,
    /// Frames whose pictures are written, and those that were.
    wanted: VecDeque<u64>,
    taken: BTreeSet<(u64, usize)>,
    next: u64,
    left: u32,
}

impl Seen {
    pub(super) fn new(folder: PathBuf) -> std::io::Result<Seen> {
        let lines = File::create(folder.join("icons.csv"))?;
        let (of, free, wanted) = Default::default();
        Ok(Seen { folder, lines, frame: 0, of, marks: Vec::new(), waits: Vec::new(), free, wanted, taken: BTreeSet::new(), next: 0, left: MOST })
    }

    fn says(&mut self, lines: &str) {
        // (A full disk: the run goes on without.)
        _ = self.lines.write_all(lines.as_bytes());
    }

    /// The next frame, whose interface `over` got these marks: which they are, and the first texel of each.
    pub(super) fn begins(&mut self, over: &ID3D12Resource, size: [u32; 2], side: u32, marks: &[(usize, [u32; 2])]) {
        self.lands();
        self.frame += 1;
        let (frame, key) = (self.frame, over.as_raw() as usize);
        self.of.retain(|&(of, _)| of != key);
        self.of.push_back((key, frame));
        // (More than ever wait.)
        if self.of.len() > 16 {
            self.of.pop_front();
        }
        let (lines, far) = marked(frame, goes(frame), size, side, &self.marks, marks);
        self.says(&lines);
        self.marks = marks.to_vec();
        if far >= FAR && frame >= self.next && self.left > 0 {
            (self.next, self.left) = (frame + APART, self.left - 1);
            self.wanted.push_back(frame);
            if self.wanted.len() > 8 {
                self.wanted.pop_front();
            }
        }
    }

    fn frame_of(&self, over: &ID3D12Resource) -> Option<u64> {
        let key = over.as_raw() as usize;
        self.of.iter().find(|(of, _)| *of == key).map(|&(_, frame)| frame)
    }

    /// What the card found in the interface `over` is brought back too.
    ///
    /// # Safety
    /// As [`looks`].
    pub(super) unsafe fn looks(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, over: &ID3D12Resource, moves: &ID3D12Resource, follows: bool) {
        let Some(frame) = self.frame_of(over) else { return };
        let rested = if self.free.len() > REST { self.free.pop_front() } else { None };
        let Some(back) = rested.or_else(|| read_back(device, FOUND + 4).ok()) else { return };
        let (from, to) = ((D3D12_BARRIER_SYNC_COMPUTE_SHADING, D3D12_BARRIER_ACCESS_UNORDERED_ACCESS), (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_SOURCE));
        let all = D3D12_GLOBAL_BARRIER { SyncBefore: from.0, SyncAfter: to.0, AccessBefore: from.1, AccessAfter: to.1 };
        let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_GLOBAL, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pGlobalBarriers: &all } };
        let waits = Waits { back, at: FOUND, mark: frame as u32, of: Of::Look { frame, follows } };
        // SAFETY: the caller's list and buffer; ours is as long and stays until its mark is there.
        unsafe {
            list.Barrier(&[group]);
            list.CopyBufferRegion(&waits.back, 0, moves, 0, FOUND);
            waits.marked(list);
        }
        self.waits.push(waits);
    }

    /// # Safety
    /// As [`made`].
    pub(super) unsafe fn made(&mut self, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, over: &ID3D12Resource, buffer: &ID3D12Resource, i: usize) {
        let Some(frame) = self.frame_of(over).filter(|frame| self.wanted.contains(frame)) else { return };
        // (It may be drawn a second time, where the first was not shown.)
        if !self.taken.insert((frame, i)) {
            return;
        }
        let (mut place, mut bytes) = (D3D12_PLACED_SUBRESOURCE_FOOTPRINT::default(), 0);
        // SAFETY: questions about a live texture.
        unsafe { device.GetCopyableFootprints(&buffer.GetDesc(), 0, 1, 0, Some(&mut place), None, None, Some(&mut bytes)) };
        let at = bytes.next_multiple_of(4);
        let Ok(back) = read_back(device, at + 4) else { return };
        let waits = Waits { back, at, mark: 1, of: Of::Picture { frame, i, laid: place.Footprint } };
        // SAFETY: the caller's list and texture; borrowed pointers nobody releases, and a buffer made for all of the texture.
        unsafe {
            lies(list, buffer, TARGET, COPIED);
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(buffer),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&waits.back),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: place },
            };
            list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
            waits.marked(list);
            lies(list, buffer, COPIED, TARGET);
        }
        self.waits.push(waits);
    }

    /// Writes down what the card is through with.
    pub(super) fn lands(&mut self) {
        let (done, waits): (Vec<_>, Vec<_>) = std::mem::take(&mut self.waits).into_iter().partition(Waits::done);
        self.waits = waits;
        for Waits { back, of, .. } in done {
            match of {
                Of::Look { frame, follows } => {
                    if let Some(bytes) = read(&back) {
                        let words: Vec<u32> = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                        self.says(&found(frame, follows, &words));
                    }
                    self.free.push_back(back);
                }
                Of::Picture { frame, i, laid } => {
                    let name = format!("made-{frame}-{i}.png");
                    self.says(&format!("made,{frame},{i},{name}\n"));
                    let path = self.folder.join(name);
                    // (Packing it takes longer than a frame.)
                    let writes = move || {
                        let packed = read(&back).and_then(|bytes| colours(&laid, &bytes)).map(|texels| crate::render::pictures::png([laid.Width, laid.Height], &texels));
                        match packed.map(|file| std::fs::write(&path, file)) {
                            Some(Ok(())) => {}
                            Some(Err(e)) => tracing::warn!("{}: {e}", path.display()),
                            None => tracing::warn!("{}: a picture of format {} is not written down", path.display(), laid.Format.0),
                        }
                    };
                    if let Err(e) = std::thread::Builder::new().name("pc-icons-seen".into()).spawn(writes) {
                        tracing::warn!("{NAME}: {e}");
                    }
                }
            }
        }
    }
}

impl Waits {
    /// Says so behind what is in `list` until now.
    ///
    /// # Safety
    /// An open list; this lives until it has run.
    unsafe fn marked(&self, list: &ID3D12GraphicsCommandList7) {
        // SAFETY: the caller's; a word within the buffer, which can always be copied into.
        unsafe {
            let word = D3D12_WRITEBUFFERIMMEDIATE_PARAMETER { Dest: self.back.GetGPUVirtualAddress() + self.at, Value: self.mark };
            list.WriteBufferImmediate(1, &word, Some(&D3D12_WRITEBUFFERIMMEDIATE_MODE_MARKER_OUT));
        }
    }

    fn done(&self) -> bool {
        let mut p = std::ptr::null_mut();
        // SAFETY: a word within a buffer of ours that the card may be writing: read whole, in one go.
        unsafe {
            if self.back.Map(0, None, Some(&mut p)).is_err() {
                return false;
            }
            let word = p.cast::<u8>().add(self.at as usize).cast::<u32>().read_volatile();
            self.back.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
            word == self.mark
        }
    }
}

fn read_back(device: &ID3D12Device, bytes: u64) -> Result<ID3D12Resource, String> {
    let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    committed(device, &heap, bytes, D3D12_RESOURCE_FLAG_NONE, D3D12_RESOURCE_STATE_COPY_DEST)
}

/// All that is in a buffer the card is through with.
fn read(from: &ID3D12Resource) -> Option<Vec<u8>> {
    let mut p = std::ptr::null_mut();
    // SAFETY: a buffer of so many bytes, which no list writes now.
    unsafe {
        from.Map(0, None, Some(&mut p)).ok()?;
        let bytes = std::slice::from_raw_parts(p.cast::<u8>(), from.GetDesc().Width as usize).to_vec();
        from.Unmap(0, Some(&D3D12_RANGE { Begin: 0, End: 0 }));
        Some(bytes)
    }
}

type Lies = (D3D12_BARRIER_SYNC, D3D12_BARRIER_ACCESS, D3D12_BARRIER_LAYOUT);
pub(super) const TARGET: Lies = (D3D12_BARRIER_SYNC_RENDER_TARGET, D3D12_BARRIER_ACCESS_RENDER_TARGET, D3D12_BARRIER_LAYOUT_RENDER_TARGET);
const COPIED: Lies = (D3D12_BARRIER_SYNC_COPY, D3D12_BARRIER_ACCESS_COPY_SOURCE, D3D12_BARRIER_LAYOUT_COPY_SOURCE);

/// # Safety
/// An open list; the texture lies as `from` says and lives until it has run.
pub(super) unsafe fn lies(list: &ID3D12GraphicsCommandList7, texture: &ID3D12Resource, from: Lies, to: Lies) {
    let one = [D3D12_TEXTURE_BARRIER {
        SyncBefore: from.0,
        SyncAfter: to.0,
        AccessBefore: from.1,
        AccessAfter: to.1,
        LayoutBefore: from.2,
        LayoutAfter: to.2,
        // SAFETY: a borrowed pointer the barrier never releases.
        pResource: unsafe { std::mem::transmute_copy(texture) },
        Subresources: D3D12_BARRIER_SUBRESOURCE_RANGE { IndexOrFirstMipLevel: u32::MAX, ..Default::default() },
        Flags: D3D12_TEXTURE_BARRIER_FLAG_NONE,
    }];
    let group = D3D12_BARRIER_GROUP { Type: D3D12_BARRIER_TYPE_TEXTURE, NumBarriers: 1, Anonymous: D3D12_BARRIER_GROUP_0 { pTextureBarriers: one.as_ptr() } };
    // SAFETY: the caller's.
    unsafe { list.Barrier(&[group]) };
}

/// The lines of a frame and its marks, of which those count that were in the frame before too, and how far the one that went farthest went.
fn marked(frame: u64, goes: bool, [width, height]: [u32; 2], side: u32, before: &[(usize, [u32; 2])], now: &[(usize, [u32; 2])]) -> (String, u32) {
    let mut lines = format!("frame,{frame},{},{width},{height},{side}\n", u8::from(goes));
    let mut far = 0;
    for &(which, [x, y]) in now {
        if let Some(&(_, [was_x, was_y])) = before.iter().find(|(of, _)| *of == which) {
            _ = writeln!(lines, "mark,{frame},{which},{x},{y},{was_x},{was_y}");
            far = far.max(x.abs_diff(was_x)).max(y.abs_diff(was_y));
        }
    }
    (lines, far)
}

/// The lines of what the card found: a head of four words (moved, found, broken, moved), then eight to a piece.
fn found(frame: u64, follows: bool, words: &[u32]) -> String {
    let [moved, all, broken] = [0, 1, 2].map(|i| words.get(i).copied().unwrap_or(0));
    let mut lines = format!("look,{frame},{},{moved},{all},{broken}\n", u8::from(follows));
    for piece in words.get(4..).unwrap_or_default().chunks_exact(8).take(moved.min(MOVES) as usize) {
        let [dx, dy] = [piece[4], piece[5]].map(f32::from_bits);
        _ = writeln!(lines, "piece,{frame},{},{},{},{},{dx},{dy}", piece[0], piece[1], piece[2], piece[3]);
    }
    lines
}

/// Red, green and blue of a window's picture, eight bits each. (Of ten bits the upper eight.)
fn colours(laid: &D3D12_SUBRESOURCE_FOOTPRINT, bytes: &[u8]) -> Option<Vec<u8>> {
    let texel: fn(&[u8]) -> [u8; 3] = match laid.Format {
        DXGI_FORMAT_R8G8B8A8_UNORM | DXGI_FORMAT_R8G8B8A8_TYPELESS | DXGI_FORMAT_R8G8B8A8_UNORM_SRGB => |t| [t[0], t[1], t[2]],
        DXGI_FORMAT_B8G8R8A8_UNORM | DXGI_FORMAT_B8G8R8A8_TYPELESS | DXGI_FORMAT_B8G8R8A8_UNORM_SRGB => |t| [t[2], t[1], t[0]],
        DXGI_FORMAT_R10G10B10A2_UNORM | DXGI_FORMAT_R10G10B10A2_TYPELESS => |t| {
            let word = u32::from_le_bytes([t[0], t[1], t[2], t[3]]);
            [2, 12, 22].map(|by| (word >> by) as u8)
        },
        _ => return None,
    };
    let rows = bytes.chunks(laid.RowPitch as usize).take(laid.Height as usize);
    Some(rows.flat_map(|row| row[..4 * laid.Width as usize].chunks_exact(4)).flat_map(texel).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_and_without_go_by_turns() {
        assert_eq!([1, 149, 150, 299, 300].map(goes), [true, true, false, false, true]);
    }

    #[test]
    fn a_mark_counts_that_was_there_before() {
        let (lines, far) = marked(7, true, [1920, 1080], 32, &[(2, [100, 50]), (3, [900, 60])], &[(2, [88, 51]), (4, [10, 10])]);
        assert_eq!((lines.as_str(), far), ("frame,7,1,1920,1080,32\nmark,7,2,88,51,100,50\n", 12));
        assert_eq!(marked(1, false, [640, 360], 16, &[], &[(0, [5, 5])]), ("frame,1,0,640,360,16\n".into(), 0));
    }

    #[test]
    fn what_was_found_is_said_piece_by_piece() {
        let mut words = vec![1, 3, 0, 1, 917, 483, 962, 528, (-40f32).to_bits(), 5.5f32.to_bits(), 0, 0];
        words.extend([9; 40]);
        assert_eq!(found(12, true, &words), "look,12,1,1,3,0\npiece,12,917,483,962,528,-40,5.5\n");
        assert_eq!(found(13, false, &[0; 4]), "look,13,0,0,0,0\n");
        assert_eq!(found(14, false, &[]), "look,14,0,0,0,0\n");
    }

    #[test]
    fn a_picture_has_its_colours_in_order_and_no_ends_of_rows() {
        let laid = |format| D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: 1, Height: 2, Depth: 1, RowPitch: 8 };
        let rows = [1, 2, 3, 4, 99, 99, 99, 99, 5, 6, 7, 8];
        assert_eq!(colours(&laid(DXGI_FORMAT_R8G8B8A8_UNORM), &rows), Some(vec![1, 2, 3, 5, 6, 7]));
        assert_eq!(colours(&laid(DXGI_FORMAT_B8G8R8A8_UNORM), &rows), Some(vec![3, 2, 1, 7, 6, 5]));
        let ten = (1023u32 | 512 << 10 | 3 << 30).to_le_bytes();
        let laid = D3D12_SUBRESOURCE_FOOTPRINT { Height: 1, RowPitch: 4, ..laid(DXGI_FORMAT_R10G10B10A2_UNORM) };
        assert_eq!(colours(&laid, &ten), Some(vec![255, 128, 0]));
        assert_eq!(colours(&D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R16G16B16A16_FLOAT, ..laid }, &ten), None);
    }
}
