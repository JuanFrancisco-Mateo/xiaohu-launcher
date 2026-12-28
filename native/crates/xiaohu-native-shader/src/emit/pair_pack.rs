//! A mesh program and a pixel program that hand their 16-bit values on two in a number, as the title's own do.
//!
//! A core of an NVIDIA card has 48 KB for what its mesh groups give out, a group holds its part (numbers a vertex times declared vertices) for
//! its whole life, and only whole groups fit. On the console most values between the two programs are halves, two in a number; D3D12 weighs no halves
//! of that kind, so the translation hands each on as a real number of its own, and the groups are far larger than the console's. Here both programs
//! go back to the title's way. (Ours, from the translating engine, GPL-3.0-or-later; there each pair is made when a pipeline wants it, and it took
//! 0.15 ms off a frame in the city on an RTX 4070.)
//!
//! A pack is made before anybody knows the pairs. So what goes together follows from the title's signature alone ([`Plan`]), which is the same on
//! both sides of whatever it compiled together, and any two programs with a packed form and the same values fit:
//!
//! * the elements of two columns or more that are 16-bit reals on the console, by name and number; each takes a word for every two of its columns
//!   (the first in the low half; nought where a column has no partner);
//! * word `i` stands in column `i % 4` of the element `HALVES<i / 4>`: whole numbers, not weighed;
//! * `HALVES<k>` takes the place of the `k`th of those elements in the signature, so that nothing more is declared; the packed elements behind
//!   them stay declared, and nobody writes or reads them, which costs no room;
//! * the pixel program takes the words of the three corners, makes the halves reals again (exactly what the mesh program had) and weighs them with
//!   `SV_Barycentrics`: a + (b - a) y + (c - a) z. Equal corners give their value to the bit; elsewhere the last bits may differ from the card's
//!   own weighing. A value that is not weighed is that of the first corner.
//!
//! Behind a mesh program a value is found by its name, in whatever row either program has it (`render/values.rs`), and the rows are chosen for each
//! program by itself.
//!
//! A program of which a packed value is written or read in another way than this knows has no packed form.

use std::cell::RefCell;

use super::bitcode::{Attr, Bin, Cast, V};
use super::container::{MESH_OUTPUT_LIMIT, SigElement, mesh_output_bytes};
use super::shader::{Shader, flags};
use super::signature;
use crate::ShaderError;
use crate::dxbc::{Container, FourCC};

/// The name of the elements that carry two halves a number.
pub const HALVES: &str = "HALVES";
/// The rows a program may have.
const ROWS: u32 = 32;
/// Weighed at the pixel's centre, and not at all (`D3D_INTERPOLATION_MODE`).
const LINEAR: u8 = 2;
const CONSTANT: u8 = 1;
/// The kind of `SV_Barycentrics`, and the type of a real number.
const BARYCENTRICS: u8 = 28;
const REAL: u8 = 9;
/// So many numbers a vertex fewer make it worth while: four were what a pair had to save in the translating engine.
const LEAST: usize = 4;

type Why = &'static str;

/// What the two programs agree on without knowing each other.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    /// The elements that go two in a number, by their place in the program's signature, in the order of their names and numbers.
    packed: Vec<usize>,
    /// The word of the first column of each, and all words.
    first: Vec<usize>,
    words: usize,
}

impl Plan {
    /// `None`: too little to win.
    fn of(list: &[SigElement]) -> Option<Plan> {
        let mut packed: Vec<usize> = (0..list.len()).filter(|&i| list[i].half && list[i].kind == 0 && list[i].comp == REAL && list[i].cols >= 2).collect();
        packed.sort_by_key(|&i| (list[i].name.to_ascii_lowercase(), list[i].index));
        let (mut first, mut words, mut halves) = (Vec::new(), 0, 0);
        for &i in &packed {
            first.push(words);
            words += usize::from(list[i].cols).div_ceil(2);
            halves += usize::from(list[i].cols);
        }
        (halves - words >= LEAST).then_some(Plan { packed, first, words })
    }

    /// The word and the half of a column of a packed element.
    fn place(&self, id: usize, col: u8) -> Option<(usize, bool)> {
        let at = self.packed.iter().position(|&p| p == id)?;
        Some((self.first[at] + usize::from(col / 2), col % 2 == 1))
    }

    /// The element and the column a word stands in.
    fn stands(&self, word: usize) -> (usize, u8) {
        (self.packed[word / 4], (word % 4) as u8)
    }

    /// `list` with the words in it. (There is always an element for them: each has at most two words, and four go into one.)
    fn declared(&self, list: &[SigElement]) -> Result<Vec<SigElement>, Why> {
        if list.iter().any(|e| e.name.eq_ignore_ascii_case(HALVES)) {
            return Err("an element of this name");
        }
        let mut out = list.to_vec();
        let mut behind = list.iter().filter_map(|e| e.row).max().map_or(0, |r| r + 1);
        for k in 0..self.words.div_ceil(4) {
            let id = self.packed[k];
            let Some(own) = list[id].row else { return Err("an element without a register") };
            // (A register holds values of one kind: with another beside it the words get one of their own.)
            let row = if list.iter().filter(|e| e.row == Some(own)).count() == 1 {
                own
            } else {
                behind += 1;
                behind - 1
            };
            let cols = (self.words - 4 * k).min(4) as u8;
            out[id] = SigElement { name: HALVES.into(), index: k as u32, kind: 0, comp: 5, interp: CONSTANT, row: Some(row), col: 0, cols, usage: 0, half: false };
        }
        for &id in &self.packed[self.words.div_ceil(4)..] {
            out[id].usage = 0;
        }
        if behind > ROWS { Err("no row left") } else { Ok(out) }
    }
}

/// A value between two programs of the console: its name in small letters, number, columns, type (`D3D_REGISTER_COMPONENT_TYPE` as DXIL has it), and
/// whether it has 16 bits.
pub type Value = (String, u32, u8, u8, bool);

/// The values the console's program in `container` hands on (`outputs`) or takes, if a packed form of it is worth making. Two programs with the very same
/// ones, and no others, fit each other in that form: where the words lie follows from all of the list.
pub fn worth(container: &[u8], outputs: bool) -> Result<Option<Vec<Value>>, ShaderError> {
    let c = Container::parse(container)?;
    let part = c.part(if outputs { FourCC::OSG1 } else { FourCC::ISG1 });
    let list = part.map_or_else(|| Ok(Vec::new()), |p| signature(p.data))?;
    if Plan::of(&list).is_none() {
        return Ok(None);
    }
    let mut all: Vec<_> = list.iter().filter(|e| e.kind == 0).map(|e| (e.name.to_ascii_lowercase(), e.index, e.cols, e.comp, e.half)).collect();
    all.sort();
    Ok(Some(all))
}

thread_local! {
    /// Set while this thread's programs are to be packed; then what became of the last one.
    static ASKED: RefCell<Option<Result<(), Why>>> = const { RefCell::new(None) };
}

/// Runs `f`, which translates one program, with that program in the packed form. An error where it has none.
pub fn with<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    /// (Also where the translation panics.)
    struct Over;
    impl Drop for Over {
        fn drop(&mut self) {
            ASKED.set(None);
        }
    }
    let _over = Over;
    ASKED.set(Some(Err("its clean-up is off")));
    let made = f()?;
    ASKED.with_borrow(|done| done.unwrap_or(Err("nobody asked"))).map(|()| made).map_err(|why| format!("no form with halves two in a number: {why}"))
}

/// Called for every program once its clean-up is done: whether it was changed.
pub(super) fn at_finish(s: &mut Shader) -> bool {
    if ASKED.with_borrow(Option::is_none) {
        return false;
    }
    let done = match (s.mesh.is_some(), s.pixel) {
        _ if s.handed.is_some() || s.read_alone => Err("half of a joined pair"),
        (true, _) => stores(s),
        (_, true) => loads(s),
        _ => Err("neither a mesh nor a pixel program"),
    };
    ASKED.set(Some(done));
    done.is_ok()
}

/// A column a mesh program stores: the instruction, the word's half it goes to, and its value.
struct Store {
    inst: u32,
    high: bool,
    value: V,
}

/// Makes the mesh program `s` hand its halves on in words. (Nothing is changed before all of it is known to go.)
fn stores(s: &mut Shader) -> Result<(), Why> {
    let plan = Plan::of(&s.outputs).ok_or("too few halves")?;
    let outputs = plan.declared(&s.outputs)?;
    let m = s.mesh.ok_or("no mesh program")?;
    if mesh_output_bytes(&outputs, &s.prims, m.max_vertices, m.max_primitives) > MESH_OUTPUT_LIMIT {
        return Err("more than a mesh program may declare");
    }
    let accesses = s.m.signature_accesses().ok_or("a signature access at a computed place")?;
    // The stores of a word in one place of the program and for one vertex belong together.
    let mut together: Vec<((usize, usize, V), Vec<Store>)> = Vec::new();
    let mut written = vec![0u8; plan.words];
    for a in accesses.iter().filter(|a| a.code == 171) {
        let Some((word, high)) = plan.place(a.id as usize, a.col) else { continue };
        let (Some(value), Some(vertex)) = (a.value, a.vertex) else { return Err("a store without its value") };
        if !s.m.exact_half(value) {
            return Err("a number that is no half");
        }
        written[word] |= 1 << u8::from(high);
        let key = (word, a.block, vertex);
        let store = Store { inst: a.inst, high, value };
        match together.iter_mut().find(|t| t.0 == key) {
            Some(t) if t.1.iter().any(|o| o.high == high) => return Err("a half written twice"),
            Some(t) => t.1.push(store),
            None => together.push((key, vec![store])),
        }
    }
    let halves = |t: &[Store]| t.iter().fold(0u8, |all, one| all | 1 << u8::from(one.high));
    if together.iter().any(|((word, ..), t)| halves(t) != written[*word]) {
        return Err("two halves written in two places");
    }
    s.outputs = outputs;
    let (i32t, f32t, void) = (s.t.i32, s.t.f32, s.t.void);
    for ((word, block, vertex), of) in together {
        // In front of the later of the two.
        let last = match &of[..] {
            [a, b] if s.m.comes_before(block, a.inst, b.inst) => b.inst,
            [a, ..] => a.inst,
            [] => continue,
        };
        let tail = s.m.cut_before(block, last);
        let mut number = None;
        for one in &of {
            let real = if s.m.type_of(one.value) == f32t { one.value } else { s.m.cast(block, Cast::Bitcast, one.value, f32t) };
            // Exact: it is a half's value.
            let mut half = s.op(block, "legacyF32ToF16", Attr::ReadNone, i32t, 130, &[real]);
            if one.high {
                let by = s.m.i32(16);
                half = s.m.bin(block, Bin::Shl, half, by);
            }
            number = Some(number.map_or(half, |n| s.m.bin(block, Bin::Or, n, half)));
        }
        // (The title's own number, with both halves in their places.)
        let place = |high: bool| of.iter().find(|o| o.high == high).and_then(|o| s.m.half_place(o.value));
        let number = match (place(false), place(true)) {
            (Some((low, false)), Some((up, true))) if low == up && s.m.type_of(low) == i32t => low,
            _ => number.ok_or("a word of nothing")?,
        };
        let (id, col) = plan.stands(word);
        let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), number, vertex];
        s.op(block, "storeVertexOutput.i32", Attr::NoUnwind, void, 171, &args);
        s.outputs[id].usage |= 1 << col;
        s.m.put_back(block, tail);
        s.m.take_out(block, &of.iter().map(|o| o.inst).collect::<Vec<_>>());
    }
    Ok(())
}

/// Makes the pixel program `s` take its halves out of words. (As [`stores`].)
fn loads(s: &mut Shader) -> Result<(), Why> {
    let plan = Plan::of(&s.inputs).ok_or("too few halves")?;
    let mut inputs = plan.declared(&s.inputs)?;
    let accesses = s.m.signature_accesses().ok_or("a signature access at a computed place")?;
    // Each read of a packed half: where, of which word, and whether it is weighed.
    let mut reads = Vec::new();
    for a in accesses.iter().filter(|a| matches!(a.code, 4 | 87..=89 | 137)) {
        let Some(place) = plan.place(a.id as usize, a.col) else { continue };
        match (a.code, s.inputs[a.id as usize].interp) {
            (4, LINEAR) => reads.push((a.block, a.inst, place, true)),
            (4, CONSTANT) => reads.push((a.block, a.inst, place, false)),
            _ => return Err("a number not read at the pixel's centre"),
        }
    }
    let weighs = reads.iter().any(|r| r.3);
    let (i32t, f32t) = (s.t.i32, s.t.f32);
    if reads.iter().any(|r| s.m.type_of(V::Inst(r.1)) != f32t) {
        return Err("a half read as another kind of number");
    }
    // The weights at the pixel's centre: the program's own element, or one more.
    let known: Vec<usize> = (0..inputs.len()).filter(|&i| inputs[i].kind == BARYCENTRICS).collect();
    let own = known.iter().copied().find(|&i| inputs[i].interp == LINEAR || inputs[i].usage == 0);
    let weights = match own {
        _ if !weighs => 0,
        Some(i) if inputs[i].col != 0 || inputs[i].cols < 3 => return Err("weights without all three"),
        Some(i) => i,
        None if known.len() >= 2 => return Err("weights of a third kind"),
        None => {
            let index = known.len() as u32;
            inputs.push(SigElement { name: "SV_Barycentrics".into(), index, kind: BARYCENTRICS, comp: REAL, interp: LINEAR, row: None, col: 0, cols: 3, usage: 0, half: false });
            inputs.len() - 1
        }
    };
    s.inputs = inputs;
    if weighs {
        s.inputs[weights].row = None;
        s.inputs[weights].interp = LINEAR;
        s.inputs[weights].usage |= 0b110;
    }
    // (The numbers of the corners are asked for by the same feature.)
    if !reads.is_empty() {
        s.flags |= flags::BARYCENTRICS;
    }
    for (block, inst, (word, high), weighed) in reads {
        let (id, col) = plan.stands(word);
        s.inputs[id].usage |= 1 << col;
        let tail = s.m.cut_before(block, inst);
        let corner = |s: &mut Shader, k: u8| {
            let args = [s.m.i32(id as u32), s.m.i32(0), s.m.i8(col), s.m.i8(k)];
            let mut number = s.op(block, "attributeAtVertex.i32", Attr::ReadNone, i32t, 137, &args);
            if high {
                let by = s.m.i32(16);
                number = s.m.bin(block, Bin::LShr, number, by);
            }
            s.op(block, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[number])
        };
        let first = corner(s, 0);
        let mut sum = first;
        if weighed {
            for (k, there) in [1u8, 2].map(|k| (k, corner(s, k))) {
                let args = [s.m.i32(weights as u32), s.m.i32(0), s.m.i8(k), s.m.undef(i32t)];
                let weight = s.op(block, "loadInput.f32", Attr::ReadNone, f32t, 4, &args);
                let far = s.m.bin(block, Bin::Sub, there, first);
                sum = s.op(block, "tertiary.f32", Attr::ReadNone, f32t, 46, &[weight, far, sum]);
            }
        }
        s.m.stand_in(block, inst, sum);
        s.m.put_back(block, tail);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::bitcode::{Term, pred};
    use super::super::shader::Mesh;
    use super::*;

    fn element(name: &str, index: u32, kind: u8, comp: u8, interp: u8, row: u32, cols: u8, half: bool) -> SigElement {
        SigElement { name: name.into(), index, kind, comp, interp, row: Some(row), col: 0, cols, usage: 0, half }
    }

    /// What goes between the two: a colour, a normal of three columns and two texture places of four, all halves; a place of 32 bits; and a half alone.
    fn between(interp: u8) -> Vec<SigElement> {
        vec![
            element("TEXCOORD", 0, 0, 9, interp, 1, 4, true),
            element("TEXCOORD", 1, 0, 9, interp, 2, 4, false),
            element("COLOR", 0, 0, 9, interp, 3, 4, true),
            element("TEXCOORD", 2, 0, 9, interp, 4, 3, true),
            element("TEXCOORD", 3, 0, 9, interp, 5, 4, true),
            element("TEXCOORD", 4, 0, 9, interp, 6, 1, true),
        ]
    }

    /// `odd`: one of the halves is no half. `ways`: the colour is written on two ways through the program.
    fn mesh(odd: bool, ways: bool) -> Vec<u8> {
        let mut s = Shader::new(false);
        s.threads = Some([128, 1, 1]);
        s.mesh = Some(Mesh { max_vertices: 128, max_primitives: 128, topology: 2 });
        s.outputs.push(element("SV_Position", 0, 3, 9, 4, 0, 4, false));
        s.outputs.extend(between(2));
        let (b, i32t, f32t, void) = (s.entry, s.t.i32, s.t.f32, s.t.void);
        let k = s.m.i32(128);
        s.op(b, "setMeshOutputCounts", Attr::NoUnwind, void, 168, &[k, k]);
        let lane = s.op(b, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let store = |s: &mut Shader, b: usize, id: u32, col: u8, v: V| {
            s.outputs[id as usize].usage |= 1 << col;
            let args = [s.m.i32(id), s.m.i32(0), s.m.i8(col), v, lane];
            s.op(b, "storeVertexOutput.f32", Attr::NoUnwind, void, 171, &args);
        };
        let place = s.m.cast(b, Cast::UiToFp, lane, f32t);
        (0..4).for_each(|col| store(&mut s, b, 0, col, place));
        let (then, other, join) = (s.m.new_block(), s.m.new_block(), s.m.new_block());
        for id in 1..=6u32 {
            for col in 0..s.outputs[id as usize].cols {
                // Two halves of one word, then of the next: what the title packs.
                let k = s.m.i32(0x9e37_79b1u32.wrapping_mul(id * 4 + u32::from(col / 2)));
                let word = s.m.bin(b, Bin::Mul, lane, k);
                let v = if s.outputs[id as usize].half && !(odd && (id, col) == (4, 2)) {
                    let by = s.m.i32(16);
                    let half = if col % 2 == 1 { s.m.bin(b, Bin::LShr, word, by) } else { word };
                    s.op(b, "legacyF16ToF32", Attr::ReadNone, f32t, 131, &[half])
                } else {
                    s.m.cast(b, Cast::UiToFp, word, f32t)
                };
                if ways && id == 3 {
                    store(&mut s, then, id, col, v);
                    let one = s.m.f32(1.0f32.to_bits());
                    store(&mut s, other, id, col, one);
                } else {
                    store(&mut s, b, id, col, v);
                }
            }
        }
        let z = s.m.i32(0);
        s.op(b, "emitIndices", Attr::NoUnwind, void, 169, &[lane, z, z, z]);
        let seven = s.m.i32(7);
        let c = s.m.cmp(b, pred::IULT, lane, seven);
        s.m.terminate(b, Term::CondBr(c, then, other));
        s.m.terminate(then, Term::Br(join));
        s.m.terminate(other, Term::Br(join));
        s.m.terminate(join, Term::Ret);
        s.finish()
    }

    /// Reads all of it and the front face, and writes a sum. In other rows than the mesh program has them: they are found by name.
    fn pixel(interp: u8) -> Vec<u8> {
        let mut s = Shader::new(true);
        s.inputs.push(element("SV_Position", 0, 3, 9, 4, 0, 4, false));
        s.inputs.extend(between(interp).into_iter().rev());
        s.inputs.push(element("SV_IsFrontFace", 0, 13, 5, 1, 7, 1, false));
        s.outputs.push(element("SV_Target", 0, 16, 9, 0, 0, 4, false));
        let (b, i32t, f32t, void) = (s.entry, s.t.i32, s.t.f32, s.t.void);
        let load = |s: &mut Shader, id: u32, col: u8, int: bool| {
            s.inputs[id as usize].usage |= 1 << col;
            let args = [s.m.i32(id), s.m.i32(0), s.m.i8(col), s.m.undef(i32t)];
            let (name, ty) = if int { ("loadInput.i32", i32t) } else { ("loadInput.f32", f32t) };
            s.op(b, name, Attr::ReadNone, ty, 4, &args)
        };
        let front = load(&mut s, 7, 0, true);
        let mut sum = s.m.cast(b, Cast::UiToFp, front, f32t);
        for id in 1..=6u32 {
            for col in 0..s.inputs[id as usize].cols {
                let v = load(&mut s, id, col, false);
                sum = s.m.bin(b, Bin::Add, sum, v);
            }
        }
        for col in 0..4u8 {
            s.outputs[0].usage |= 1 << col;
            let args = [s.m.i32(0), s.m.i32(0), s.m.i8(col), sum];
            s.op(b, "storeOutput.f32", Attr::NoUnwind, void, 5, &args);
        }
        s.m.terminate(b, Term::Ret);
        s.finish()
    }

    /// The values of a finished program's own: name, number, columns, and those that are written or read.
    fn rows(dxil: &[u8], input: bool) -> Vec<(String, u32, u8, u8)> {
        let c = Container::parse(dxil).unwrap();
        let part = c.part(if input { FourCC::ISG1 } else { FourCC::OSG1 }).unwrap().data;
        let list = signature(part).unwrap().into_iter().zip(0..).filter(|(e, _)| e.kind == 0);
        let used = |e: &SigElement, i: usize| {
            let said = part[8 + 32 * i + 25] >> e.col;
            (if input { said } else { !said }) & ((1 << e.cols) - 1)
        };
        list.map(|(e, i)| (e.name.clone(), e.index, e.cols, used(&e, i))).collect()
    }

    fn validate(mut dxil: Vec<u8>) {
        use super::super::validator::Validator;
        match Validator::load(Validator::default_path().as_deref()) {
            Ok(mut v) => _ = v.validate(&mut dxil).expect("dxil.dll accepts the packed program"),
            Err(e) => eprintln!("no dxil.dll ({e}): not validated"),
        }
    }

    /// Fifteen halves in eight words, each element's by itself, by name and number, the same on both sides.
    #[test]
    fn both_programs_have_the_same_words_without_knowing_each_other() {
        for ways in [false, true] {
            for interp in [LINEAR, CONSTANT] {
                let (ms, ps) = (with(|| Ok(mesh(false, ways))).expect("a mesh program"), with(|| Ok(pixel(interp))).expect("a pixel program"));
                for (input, of) in [(false, rows(&ms, false)), (true, rows(&ps, true))] {
                    let one = |name: &str, i: u32| of.iter().find(|r| r.0.eq_ignore_ascii_case(name) && r.1 == i).map(|r| (r.2, r.3));
                    assert_eq!([0, 1, 2].map(|i| one(HALVES, i)), [Some((4, 0b1111)), Some((4, 0b1111)), None], "input {input}");
                    // Their places in the signature were the colour's and the first texture place's; the other two are declared and idle.
                    assert_eq!((one("COLOR", 0), one("TEXCOORD", 0), one("TEXCOORD", 2), one("TEXCOORD", 3)), (None, None, Some((3, 0)), Some((4, 0))), "input {input}");
                    // What is of 32 bits, and a half that would have a word for itself, go as they were.
                    assert_eq!((one("TEXCOORD", 1), one("TEXCOORD", 4)), (Some((4, 0b1111)), Some((1, 1))), "input {input}");
                }
                validate(ms);
                validate(ps);
            }
        }
    }

    #[test]
    fn where_a_half_goes() {
        let list: Vec<_> = [element("SV_Position", 0, 3, 9, 4, 0, 4, false)].into_iter().chain(between(2)).collect();
        let plan = Plan::of(&list).unwrap();
        // COLOR0, TEXCOORD0, TEXCOORD2, TEXCOORD3.
        assert_eq!((&plan.packed[..], &plan.first[..], plan.words), (&[3, 1, 4, 5][..], &[0, 2, 4, 6][..], 8));
        assert_eq!([(3, 0), (3, 3), (1, 1), (4, 2), (5, 3)].map(|(id, col)| plan.place(id, col)), [Some((0, false)), Some((1, true)), Some((2, true)), Some((5, false)), Some((7, true))]);
        assert_eq!((plan.place(2, 0), plan.place(6, 0), plan.stands(5)), (None, None, (1, 1)));
        // Three numbers less are too few.
        assert!(Plan::of(&list[..3]).is_none());
    }

    /// A program nobody asks the form of is what it is without this pass; a number that is no half refuses the form.
    #[test]
    fn it_does_nothing_unasked_and_refuses_what_it_does_not_know() {
        let plain = mesh(false, false);
        assert!(with(|| Ok(mesh(false, false))).unwrap() != plain && plain == mesh(false, false));
        assert!(with(|| Ok(mesh(true, false))).unwrap_err().contains("no half"));
        // (Weighed at the sample.)
        assert!(with(|| Ok(pixel(6))).unwrap_err().contains("centre"));
        assert!(with(|| Err::<(), _>("no translation".to_owned())).is_err());
        assert!(ASKED.with_borrow(Option::is_none));
    }
}
