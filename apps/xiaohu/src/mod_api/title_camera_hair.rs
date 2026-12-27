//! Strand hair under an editor's camera (`XIAOHU_EDITOR_TITLE_CAMERA=1`, build 1.0.2.1):
//! off with `XIAOHU_EDITOR_HAIR_VIEW=0`, to compare.
//!
//! **What goes wrong.** The title gives a person's strands to the picture in one function
//! (`0x3B0180`). It takes the head's place relative to the game's own camera (`0xA02CF70`),
//! but tests that place against the sides of the view it draws (`+0x490` of the view's
//! record), and that view holds the editor's camera. The distance at which strands are
//! dropped, and their number, come from the same place. So hair, beards and the hair of
//! arms are there only while the game's camera happens to stand near the editor's.
//!
//! **What this does.** The function takes the place the record itself says its sides are
//! relative to (`+0x400`, packed like the camera's). The one other reader of that origin,
//! the global that the shadow tests add to a head's place (`0x7C17890`, set at the start of
//! the frame from the game's camera), gets the same. The drawing adds the view's own place
//! already (`0xA1FAF7`). The strands' range takes the view's angle in place of the
//! camera's, so a head seen from afar through a long lens keeps its hair. With no editor's
//! camera both places are the same words, and the stubs leave what the title had.
//!
//! The strands are then placed like the world, so the constants of their programs need no
//! shift of ours any more ([`xiaohu_gpu::title_strands_follow_view`]).

/// The game's camera: its place (packed in cells of 32 m) and its angle.
const CAMERA_PLACE: usize = 0x0a02_cf70;
const CAMERA_FOV: usize = 0x0a02_cf90;
/// The views' records and the index of the one in use.
const VIEWS: usize = 0x0a94_bbb0;
const VIEW_INDEX: usize = 0x0a21_0d10;
const VIEW_BYTES: u32 = 0x730;
/// In a record: its origin, its vertical angle, whether it is relative to its origin.
const VIEW_ORIGIN: u32 = 0x400;
const VIEW_FOV: u32 = 0x6d8;
const VIEW_RELATIVE: u32 = 0x716;
/// The strands' origin in the world, and the constant (32, 32, 0, 0).
const STRANDS_ORIGIN: usize = 0x07c1_7890;
const CELLS: usize = 0x0615_9c90;

/// `vmovdqa xmm8, [CAMERA_PLACE]` in the function that gives a person's strands.
const PLACE_SITE: usize = 0x003b_073b;
const PLACE_CODE: [u8; 8] = [0xc5, 0x79, 0x6f, 0x05, 0x2d, 0xc8, 0xc7, 0x09];
/// `vmovss xmm6, [CAMERA_FOV]` where the strands' ranges of the frame are made.
const FOV_SITE: usize = 0x007f_e8c1;
const FOV_CODE: [u8; 8] = [0xc5, 0xfa, 0x10, 0x35, 0xc7, 0xe6, 0x82, 0x09];

/// Where the stubs find what they read and write.
#[derive(Clone, Copy)]
struct Places {
    camera_place: usize,
    camera_fov: usize,
    views: usize,
    view_index: usize,
    strands_origin: usize,
    cells: usize,
}

impl Places {
    fn of_image(base: usize) -> Self {
        Self {
            camera_place: base + CAMERA_PLACE,
            camera_fov: base + CAMERA_FOV,
            views: base + VIEWS,
            view_index: base + VIEW_INDEX,
            strands_origin: base + STRANDS_ORIGIN,
            cells: base + CELLS,
        }
    }
}

/// Position-independent code in the making; a way out jumps to the final `ret`.
#[derive(Default)]
struct Stub {
    code: Vec<u8>,
    outs: Vec<usize>,
}

impl Stub {
    fn put(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }
    /// `mov rax, imm64`.
    fn rax(&mut self, address: usize) {
        self.put(&[0x48, 0xb8]);
        self.put(&(address as u64).to_le_bytes());
    }
    /// `mov rdx, imm64`.
    fn rdx(&mut self, address: usize) {
        self.put(&[0x48, 0xba]);
        self.put(&(address as u64).to_le_bytes());
    }
    /// `je` to the end.
    fn out_if_equal(&mut self) {
        self.put(&[0x74, 0]);
        self.outs.push(self.code.len());
    }
    /// `rcx` = the record of the view in use; out if it is not relative to its origin.
    /// Then `xmm0` = its origin; out if that is the camera's place at `[rdx]`.
    fn view(&mut self, at: &Places) {
        self.rax(at.view_index);
        self.put(&[0x48, 0x63, 0x08]); // movsxd rcx, dword [rax]
        self.put(&[0x48, 0x69, 0xc9]); // imul rcx, rcx, VIEW_BYTES
        self.put(&VIEW_BYTES.to_le_bytes());
        self.rax(at.views);
        self.put(&[0x48, 0x01, 0xc1]); // add rcx, rax
        self.put(&[0x80, 0xb9]); // cmp byte [rcx+VIEW_RELATIVE], 0
        self.put(&VIEW_RELATIVE.to_le_bytes());
        self.put(&[0x00]);
        self.out_if_equal();
        self.put(&[0xc5, 0xf9, 0x6f, 0x81]); // vmovdqa xmm0, [rcx+VIEW_ORIGIN]
        self.put(&VIEW_ORIGIN.to_le_bytes());
        self.put(&[0xc5, 0xf9, 0x76, 0x0a]); // vpcmpeqd xmm1, xmm0, [rdx]
        self.put(&[0xc5, 0xf9, 0xd7, 0xc1]); // vpmovmskb eax, xmm1
        self.put(&[0x3d, 0xff, 0xff, 0x00, 0x00]); // cmp eax, 0xffff
        self.out_if_equal();
    }
    fn end(mut self) -> Vec<u8> {
        let end = self.code.len();
        for from in self.outs {
            debug_assert!(end - from < 0x80);
            self.code[from - 1] = (end - from) as u8;
        }
        self.code.push(0xc3); // ret
        self.code
    }
}

/// `xmm8` = the place the strands are relative to. Uses `rax`, `rcx`, `rdx`, `xmm0`,
/// `xmm1` and the flags: the title has just come back from a call (`0x3B06EA`) and writes
/// each of them again before it reads it. `xmm3` is in use there and stays.
fn place_stub(at: &Places) -> Vec<u8> {
    let mut stub = Stub::default();
    stub.rdx(at.camera_place);
    stub.put(&[0xc5, 0x79, 0x6f, 0x02]); // vmovdqa xmm8, [rdx]
    stub.view(at);
    stub.put(&[0xc5, 0x79, 0x6f, 0xc0]); // vmovdqa xmm8, xmm0
    // Its place in the world, made as at `0x7FEF12`.
    stub.put(&[0xc5, 0xf9, 0x69, 0xc8]); // vpunpckhwd xmm1, xmm0, xmm0
    stub.put(&[0xc5, 0xf1, 0x72, 0xe1, 0x10]); // vpsrad xmm1, xmm1, 16
    stub.put(&[0xc5, 0xf8, 0x5b, 0xc9]); // vcvtdq2ps xmm1, xmm1
    stub.put(&[0xc5, 0xf1, 0xc6, 0xc9, 0x03]); // vshufpd xmm1, xmm1, xmm1, 3
    stub.rax(at.cells);
    stub.put(&[0xc4, 0xe2, 0x79, 0x98, 0x08]); // vfmadd132ps xmm1, xmm0, [rax]
    stub.rax(at.strands_origin);
    stub.put(&[0xc5, 0xf8, 0x29, 0x08]); // vmovaps [rax], xmm1
    stub.end()
}

/// `xmm6` = the vertical angle the strands' ranges are made with. Uses what a call may:
/// one stands right before the site, and what the next one takes is set behind the site.
fn fov_stub(at: &Places) -> Vec<u8> {
    let mut stub = Stub::default();
    stub.rax(at.camera_fov);
    stub.put(&[0xc5, 0xfa, 0x10, 0x30]); // vmovss xmm6, [rax]
    stub.rdx(at.camera_place);
    stub.view(at);
    stub.put(&[0xc5, 0xfa, 0x10, 0xb1]); // vmovss xmm6, [rcx+VIEW_FOV]
    stub.put(&VIEW_FOV.to_le_bytes());
    stub.end()
}

/// Called at attach before title threads run, on the hash-verified image, once the hooks
/// of the view stand.
pub(super) fn install(base: usize, size: usize) {
    if std::env::var("XIAOHU_EDITOR_HAIR_VIEW").as_deref() == Ok("0") {
        tracing::info!(
            "editor world camera: strand hair stays with the game's camera (XIAOHU_EDITOR_HAIR_VIEW=0)"
        );
        return;
    }
    let stands = |site: usize, code: &[u8]| {
        size > site + code.len()
            // SAFETY: inside the mapped image.
            && unsafe { std::slice::from_raw_parts((base + site) as *const u8, code.len()) } == code
    };
    if size <= VIEWS + 4 * VIEW_BYTES as usize
        || !stands(PLACE_SITE, &PLACE_CODE)
        || !stands(FOV_SITE, &FOV_CODE)
    {
        tracing::warn!("editor world camera: strand hair signatures unavailable");
        return;
    }
    let at = Places::of_image(base);
    // SAFETY: whole instructions of the verified image that no branch enters but at their
    // first byte; the stubs keep what the title needs (see each); no title thread runs yet.
    if let Err(err) = unsafe {
        xiaohu_loader::call_stub_sized(base + PLACE_SITE, &PLACE_CODE, &place_stub(&at), false)
    } {
        tracing::warn!("editor world camera: strand hair hook unavailable: {err}");
        return;
    }
    // From here on the title places the strands like the world.
    xiaohu_gpu::title_strands_follow_view();
    // SAFETY: as above.
    let range = unsafe {
        xiaohu_loader::call_stub_sized(base + FOV_SITE, &FOV_CODE, &fov_stub(&at), false)
    };
    if let Err(err) = &range {
        tracing::warn!("editor world camera: strand hair range hook unavailable: {err}");
    }
    tracing::info!(range = range.is_ok(), "editor world camera: strand hair follows the view");
}

#[cfg(all(test, windows, target_arch = "x86_64"))]
mod tests {
    use super::*;
    use std::arch::asm;
    use std::arch::x86_64::{__m128, _mm_loadu_ps, _mm_setzero_ps, _mm_storeu_ps};
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, MEM_RESERVE, PAGE_EXECUTE_READWRITE, VirtualAlloc,
    };

    /// What the stubs read and write, laid out as the title has it.
    #[repr(C, align(32))]
    struct World {
        camera_place: [f32; 4],
        cells: [f32; 4],
        strands_origin: [f32; 4],
        camera_fov: [f32; 4],
        views: [[u32; VIEW_BYTES as usize / 4]; 2],
        view_index: i32,
    }

    impl World {
        fn new(index: i32) -> Box<Self> {
            Box::new(Self {
                camera_place: packed(-2400.0461, -5658.465, 7.8775635),
                cells: [32., 32., 0., 0.],
                strands_origin: [7.; 4],
                camera_fov: [50., 0., 0., 0.],
                views: [[0; VIEW_BYTES as usize / 4]; 2],
                view_index: index,
            })
        }
        fn at(&mut self) -> Places {
            Places {
                camera_place: (&raw const self.camera_place) as usize,
                camera_fov: (&raw const self.camera_fov) as usize,
                views: (&raw const self.views) as usize,
                view_index: (&raw const self.view_index) as usize,
                strands_origin: (&raw mut self.strands_origin) as usize,
                cells: (&raw const self.cells) as usize,
            }
        }
        fn view(&mut self, index: usize, origin: [f32; 4], fov: f32, relative: bool) {
            let view = &mut self.views[index];
            let first = VIEW_ORIGIN as usize / 4;
            view[first..first + 4].copy_from_slice(&origin.map(f32::to_bits));
            view[VIEW_FOV as usize / 4] = fov.to_bits();
            // The byte is the third of its word.
            view[VIEW_RELATIVE as usize / 4] = u32::from(relative) << 16;
        }
        fn origin(&self) -> [f32; 4] {
            // SAFETY: ours; a stub writes it behind the compiler's back.
            unsafe { (&raw const self.strands_origin).read_volatile() }
        }
    }

    fn packed(x: f32, y: f32, z: f32) -> [f32; 4] {
        let cell = |v: f32| (v / 32.).trunc();
        let bits = u32::from(cell(x) as i16 as u16) | u32::from(cell(y) as i16 as u16) << 16;
        [x - 32. * cell(x), y - 32. * cell(y), z, f32::from_bits(bits)]
    }

    const KEPT: [f32; 4] = [1.5, 2.5, 3.5, 4.5];

    /// Runs a stub; gives the words of `xmm8`, and `xmm6`. `xmm3` must stay.
    fn run(code: &[u8]) -> ([u32; 4], f32) {
        // SAFETY: a page of the test's own, never freed; every register the stub uses is
        // given up.
        unsafe {
            let page = VirtualAlloc(
                std::ptr::null(),
                0x1000,
                MEM_RESERVE | MEM_COMMIT,
                PAGE_EXECUTE_READWRITE,
            );
            assert!(!page.is_null() && code.len() <= 256);
            std::ptr::copy_nonoverlapping(code.as_ptr(), page.cast(), code.len());
            let mut place: __m128 = _mm_setzero_ps();
            let mut fov: __m128 = _mm_setzero_ps();
            let mut three = _mm_loadu_ps(KEPT.as_ptr());
            asm!("call {at}", at = in(reg) page,
                out("rax") _, out("rcx") _, out("rdx") _, out("xmm0") _, out("xmm1") _,
                inout("xmm3") three, inout("xmm6") fov, inout("xmm8") place);
            let (mut p, mut f, mut t) = ([0f32; 4], [0f32; 4], [0f32; 4]);
            _mm_storeu_ps(p.as_mut_ptr(), place);
            _mm_storeu_ps(f.as_mut_ptr(), fov);
            _mm_storeu_ps(t.as_mut_ptr(), three);
            assert_eq!(t, KEPT);
            (p.map(f32::to_bits), f[0])
        }
    }

    #[test]
    fn an_editors_view_places_the_strands_and_their_shadow_origin() {
        let mut world = World::new(1);
        let edited = packed(-2404.86, -5664.8906, 3.6146493);
        world.view(1, edited, 20., true);
        let at = world.at();
        assert_eq!(run(&place_stub(&at)).0, edited.map(f32::to_bits));
        let origin = world.origin();
        for (got, want) in origin.iter().zip([-2404.86f32, -5664.8906, 3.6146493]) {
            assert!((got - want).abs() < 0.001, "{origin:?}");
        }
        assert_eq!(run(&fov_stub(&at)).1, 20.);
    }

    #[test]
    fn without_an_editors_camera_everything_stays_the_titles() {
        for (other, relative) in [(None, true), (Some(packed(1., 2., 3.)), false)] {
            let mut world = World::new(0);
            let native = world.camera_place;
            // The view's angle can differ alone (our wider angle for play).
            world.view(0, other.unwrap_or(native), 71., relative);
            let at = world.at();
            assert_eq!(run(&place_stub(&at)).0, native.map(f32::to_bits));
            assert_eq!(world.origin(), [7.; 4]);
            assert_eq!(run(&fov_stub(&at)).1, 50.);
        }
    }

    #[test]
    fn the_sites_read_what_the_stubs_stand_in_for() {
        let target = |site: usize, code: &[u8; 8]| {
            let rel = i32::from_le_bytes(code[4..].try_into().unwrap());
            (site + 8).wrapping_add_signed(rel as isize)
        };
        assert_eq!(target(PLACE_SITE, &PLACE_CODE), CAMERA_PLACE);
        assert_eq!(target(FOV_SITE, &FOV_CODE), CAMERA_FOV);
        assert_eq!((VIEWS + VIEW_ORIGIN as usize) % 16, 0);
    }
}
