//! What the commit does through the engine: its functions, called on the walk's thread as the engine's walk calls them, and its memory.
//! After EngineHook's (see [`super`]).
use xiaohu_native_ray_gather::commit::{Hands, RECORD, REQUEST};
use xiaohu_native_ray_gather::entry::Unported;
use xiaohu_native_ray_gather::mem::{Memory, Process};
use xiaohu_native_ray_gather::pieces::Geometry;

use super::{engines, given, place};

#[rustfmt::skip]
pub(super) type GeometryFn = extern "system" fn(
    usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize,
    usize, usize, usize, usize, usize, usize, usize, usize, usize, usize,
) -> usize;
pub(super) type InstanceFn = extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize, usize) -> usize;
pub(super) type EightFn = extern "system" fn(usize, usize, usize, usize, usize, usize, usize, usize) -> usize;
pub(super) type TailFn = extern "system" fn(usize) -> usize;
pub(super) type TaggedFn = extern "system" fn(usize, usize, usize) -> usize;

/// Room the engine's functions read and fill with aligned moves.
#[repr(C, align(32))]
struct Aligned<T>(T);

/// The engine's functions and memory, on the thread that runs the walk.
pub(super) struct Hand(Process);

impl Hand {
    /// # Safety
    /// The calling thread stands in the engine's walk, in whose place this is: it may read and write what that walk does.
    pub(super) unsafe fn new() -> Self {
        // SAFETY: by contract.
        Self(unsafe { Process::new() })
    }
}

impl Memory for Hand {
    #[inline(always)]
    fn bytes<const N: usize>(&self, at: u64) -> [u8; N] {
        self.0.bytes(at)
    }
    #[inline(always)]
    fn ask(&self, at: u64) {
        self.0.ask(at);
    }
}

impl Hands for Hand {
    #[inline]
    fn write(&mut self, at: u64, bytes: &[u8]) {
        // SAFETY: the commit writes where the engine's walk writes, its globals and the records its functions answered with, on the walk's thread and in its
        // place.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
    }
    fn build_record(&mut self, request: &mut [u8; REQUEST], out: &mut [u8; RECORD], third: u32, fourth: u32, fifth: u32, sixth: u8) {
        let (mut asked, mut made) = (Aligned(*request), Aligned([0u8; 0x80]));
        // SAFETY: called as the walk's head calls it: it reads the request and fills the record.
        (unsafe { engines::<extern "system" fn(*mut u8, *mut u8, u32, u32, u32, u8) -> usize>(place::BUILD_RECORD) })(
            asked.0.as_mut_ptr(),
            made.0.as_mut_ptr(),
            third,
            fourth,
            fifth,
            sixth,
        );
        *request = asked.0;
        out.copy_from_slice(&made.0[..RECORD]);
    }
    fn given(&mut self, arm: Unported, scene: u64, record: u64, rest: [u64; 6]) -> u32 {
        let [a3, a4, a5, a6, a7, a8] = rest.map(|x| x as usize);
        // SAFETY: the engine's function for this kind, with the walk's arguments. None takes more than these.
        (unsafe { engines::<EightFn>(given(arm)) })(scene as usize, record as usize, a3, a4, a5, a6, a7, a8) as u32
    }
    fn scene_instance(&mut self, scene: u64, record: [u64; 3], geometry: u64) -> u32 {
        let (record, rows) = (Aligned(record), [[0u8; 16]; 4]);
        self.instance(scene, &raw const record.0 as u64, geometry, &rows, 0, 0, 0x40, 0, 0, [0; 4])
    }
    fn tail(&mut self, scene: u64) {
        // SAFETY: the walk's last function.
        (unsafe { engines::<TailFn>(place::TAIL) })(scene as usize);
    }
    fn geometry(&mut self, scene: u64, entity: u64, piece: u64, a: &Geometry, local: &mut u16) -> u64 {
        // SAFETY: with the arguments the walk's own function for a piece has for it.
        (unsafe { engines::<GeometryFn>(place::GEOMETRY) })(
            scene as usize,
            entity as usize,
            piece as usize,
            a.level as usize,
            &raw mut *local as usize,
            a.v528 as usize,
            a.v530 as usize,
            a.flags as usize,
            a.a9 as usize,
            a.which as usize,
            a.v318 as usize,
            a.v5a8 as usize,
            0,
            0,
            0,
            a.attached as usize,
            a.counted as usize,
            a.a18.into(),
            a.bit56.into(),
            a.a20.into(),
            a.a21 as usize,
        ) as u64
    }
    fn instance(&mut self, scene: u64, record: u64, geometry: u64, rows: &[[u8; 16]; 4], a5: u32, a6: u8, mask: u8, a8: u32, a9: u64, last: [u8; 4]) -> u32 {
        let rows = Aligned(*rows);
        let [a10, a11, a12, a13] = last.map(usize::from);
        // SAFETY: as the walk calls it.
        (unsafe { engines::<InstanceFn>(place::INSTANCE) })(
            scene as usize,
            record as usize,
            geometry as usize,
            &raw const rows.0 as usize,
            a5 as usize,
            a6.into(),
            mask.into(),
            a8 as usize,
            a9 as usize,
            a10,
            a11,
            a12,
            a13,
        ) as u32
    }
    fn near(&mut self, scene: u64, record: u64, a3: u32, a4: u32, a5: u16, a6: u32, out: Option<&mut u32>, a8: u8) -> bool {
        let out = out.map_or(0, |out| &raw mut *out as usize);
        // SAFETY: as the walk calls it.
        (unsafe { engines::<EightFn>(place::NEAR) })(scene as usize, record as usize, a3 as usize, a4 as usize, a5.into(), a6 as usize, out, a8.into()) as u8 != 0
    }
    fn entity_record(&mut self, entity: u64) -> u64 {
        // SAFETY: as the walk calls it.
        (unsafe { engines::<extern "system" fn(u64) -> u64>(place::ENTITY_RECORD) })(entity)
    }
    fn tag_row(&mut self, entity: u64) {
        // SAFETY: as above.
        (unsafe { engines::<extern "system" fn(u64) -> usize>(place::TAG_ROW) })(entity);
    }
    fn touch(&mut self, table: u64, second_form: bool) {
        // SAFETY: as above.
        (unsafe { engines::<extern "system" fn(u64, u32) -> usize>(place::TOUCH[usize::from(second_form)]) })(table, 0);
    }
    fn height_place(&mut self, table: u64, key: i32) -> (u64, u32, bool) {
        #[repr(C)]
        struct Place {
            groups: u64,
            unused: u32,
            index: u32,
            made: u8,
        }
        let mut place = Aligned(Place { groups: 0, unused: 0, index: 0, made: 0 });
        // SAFETY: as above: the table, room for the answer, the key.
        (unsafe { engines::<extern "system" fn(u64, *mut Place, *const i32) -> usize>(place::HEIGHT_PLACE) })(table, &raw mut place.0, &raw const key);
        (place.0.groups, place.0.index, place.0.made == 1)
    }
    fn kind_record(&mut self, record: u64, pointer: u64, count: u32) {
        // SAFETY: as above.
        (unsafe { engines::<extern "system" fn(u64, u64, u32, u32) -> usize>(place::KIND_RECORD) })(record, pointer, count, 0);
    }
    fn handle_flag(&self, handle: u32) -> u32 {
        // SAFETY: it only reads, and the look asks it the same.
        (unsafe { engines::<extern "system" fn(u32) -> u32>(place::HANDLE_FLAG) })(handle)
    }
    fn tagged(&mut self, entity: u64, pointer: u64, count: u32) -> bool {
        // SAFETY: as the walk calls it.
        (unsafe { engines::<TaggedFn>(place::TAGGED) })(entity as usize, pointer as usize, count as usize) as u8 != 0
    }
    fn pool_room(&self) -> u32 {
        // SAFETY: a number that goes by the thread's kind, by the engine's own function.
        (unsafe { engines::<extern "system" fn() -> u32>(place::POOL_ROOM) })()
    }
    fn body_geometry(&mut self, entity: u64, body: u64, own: bool) -> u64 {
        // SAFETY: as the walk calls it.
        (unsafe { engines::<extern "system" fn(u64, u64) -> u64>(place::BODY_GEOMETRY_FOR[usize::from(own)]) })(entity, body)
    }
    fn curve(&self, kind: u8, size: f32, distance: f32) -> f32 {
        // SAFETY: as above.
        (unsafe { engines::<extern "system" fn(u8, f32, f32) -> f32>(place::CURVE) })(kind, size, distance)
    }
    fn mark(&mut self, body: u64, word: u32, number: u32) {
        let pair = [word, number];
        // SAFETY: as above: the body, and two words it reads.
        (unsafe { engines::<extern "system" fn(u64, *const [u32; 2]) -> usize>(place::MARK) })(body, &raw const pair);
    }
    fn grow_marked_rows(&mut self, capacity: u32) {
        // SAFETY: as above.
        (unsafe { engines::<extern "system" fn(u32) -> usize>(place::GROW_MARKED_ROWS) })(capacity);
    }
}
