//! Takes the "precise" marks off a compiled program (`radeon/` builds of the replacements).
//!
//! dxc's `-Gis` does two things: it leaves the fast-math flags off every float operation, and it marks
//! each multiply-add `!dx.precise`. The first is what the replacements need (their tests for "no
//! number" and infinity stay). The second makes AMD's compiler take a multiply-add apart into a
//! product and a sum, two instructions and two roundings, where the console and the translator's own
//! programs have one of each. dxc has no switch for the one without the other, so the marks are
//! taken out of the finished file here. Nothing else in it changes.
//!
//! A mark is a pair (kind, node) in a function's METADATA_ATTACHMENT block. The block is written anew
//! without the pairs of that kind; the lengths of the blocks around it, of the program and of the
//! container and the container's hash follow.

type Res<T> = Result<T, String>;

const MODULE_BLOCK: u32 = 8;
const FUNCTION_BLOCK: u32 = 12;
const METADATA_BLOCK: u32 = 15;
const ATTACHMENT_BLOCK: u32 = 16;
const KIND_RECORD: u32 = 6;
const ATTACHMENT_RECORD: u32 = 11;

/// `file` (a DXBC container of dxc) without its `dx.precise` marks, and how many there were.
pub fn without_precise(file: &[u8]) -> Res<(Vec<u8>, usize)> {
    let word = |at: usize| -> Res<usize> {
        let b = file.get(at..at + 4).ok_or("cut short")?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    if file.get(..4) != Some(b"DXBC") || word(24)? != file.len() {
        return Err("no DXBC container".into());
    }
    let mut parts: Vec<([u8; 4], Vec<u8>)> = Vec::new();
    let mut taken = 0;
    for part in 0..word(28)? {
        let at = word(32 + 4 * part)?;
        let data = file
            .get(at + 8..at + 8 + word(at + 4)?)
            .ok_or("cut short")?;
        let mut data = data.to_vec();
        let name = [file[at], file[at + 1], file[at + 2], file[at + 3]];
        if &name == b"DXIL" {
            // Version, words, "DXIL", version, place and length of the bitcode from "DXIL" on.
            if data.get(8..12) != Some(b"DXIL") || data.get(16..20) != Some(&[16, 0, 0, 0]) {
                return Err("an unknown program header".into());
            }
            let (code, n) = strip_module(&data[24..])?;
            taken = n;
            data.truncate(24);
            data[4..8].copy_from_slice(&(((24 + code.len()) / 4) as u32).to_le_bytes());
            data[20..24].copy_from_slice(&(code.len() as u32).to_le_bytes());
            data.extend(code);
        }
        parts.push((name, data));
    }
    // The program's own name (flags, 16 bytes) must not be the one of the file with the marks.
    let program = parts.iter().find(|p| &p.0 == b"DXIL").ok_or("no program")?;
    let digest = md5(&program.1[24..], false);
    if let Some(name) = parts
        .iter_mut()
        .find(|p| &p.0 == b"HASH" && p.1.len() == 20)
    {
        name.1[4..].copy_from_slice(&digest);
    }
    let mut out = file[..32].to_vec();
    let mut at = 32 + 4 * parts.len();
    for (_, data) in &parts {
        out.extend((at as u32).to_le_bytes());
        at += 8 + data.len();
    }
    out[24..28].copy_from_slice(&(at as u32).to_le_bytes());
    for (name, data) in &parts {
        out.extend(name);
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(data);
    }
    let hash = md5(&out[20..], true);
    out[4..20].copy_from_slice(&hash);
    Ok((out, taken))
}

/// One bitstream abbreviation's operand.
#[derive(Clone, Copy, Debug)]
enum Op {
    Literal(u64),
    Fixed(u32),
    Vbr(u32),
    Array,
    Char6,
    Blob,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn fixed(&mut self, bits: u32) -> Res<u64> {
        let mut v = 0u64;
        for i in 0..bits as usize {
            let bit = self.at + i;
            let byte = *self.bytes.get(bit / 8).ok_or("bitcode cut short")?;
            v |= u64::from(byte >> (bit % 8) & 1) << i;
        }
        self.at += bits as usize;
        Ok(v)
    }

    fn vbr(&mut self, bits: u32) -> Res<u64> {
        let (mut v, mut shift) = (0u64, 0);
        loop {
            let chunk = self.fixed(bits)?;
            v |= (chunk & ((1 << (bits - 1)) - 1)) << shift;
            if chunk >> (bits - 1) == 0 {
                return Ok(v);
            }
            shift += bits - 1;
            if shift > 63 {
                return Err("a number too long".into());
            }
        }
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(32);
    }

    fn one(&mut self, op: Op) -> Res<u64> {
        match op {
            Op::Literal(v) => Ok(v),
            Op::Fixed(0) | Op::Vbr(0) => Ok(0),
            Op::Fixed(n) => self.fixed(n),
            Op::Vbr(n) => self.vbr(n),
            Op::Char6 => self.fixed(6),
            Op::Array | Op::Blob => Err("an array in an array".into()),
        }
    }

    fn definition(&mut self) -> Res<Vec<Op>> {
        let mut ops = Vec::new();
        for _ in 0..self.vbr(5)? {
            ops.push(if self.fixed(1)? == 1 {
                Op::Literal(self.vbr(8)?)
            } else {
                match self.fixed(3)? {
                    1 => Op::Fixed(self.vbr(5)? as u32),
                    2 => Op::Vbr(self.vbr(5)? as u32),
                    3 => Op::Array,
                    4 => Op::Char6,
                    5 => Op::Blob,
                    n => return Err(format!("encoding {n}")),
                }
            });
        }
        Ok(ops)
    }

    /// The code and the numbers of a record.
    fn record(&mut self, id: u64, abbreviations: &[Vec<Op>]) -> Res<Vec<u64>> {
        let mut v = Vec::new();
        if id == 3 {
            v.push(self.vbr(6)?);
            for _ in 0..self.vbr(6)? {
                v.push(self.vbr(6)?);
            }
            return Ok(v);
        }
        let ops = abbreviations
            .get(id as usize - 4)
            .ok_or("an unknown abbreviation")?;
        let mut i = 0;
        while i < ops.len() {
            match ops[i] {
                Op::Array => {
                    let each = *ops.get(i + 1).ok_or("an array of nothing")?;
                    for _ in 0..self.vbr(6)? {
                        v.push(self.one(each)?);
                    }
                    i += 1;
                }
                Op::Blob => {
                    let n = self.vbr(6)? as usize;
                    self.align();
                    self.at += 8 * n;
                    self.align();
                }
                op => v.push(self.one(op)?),
            }
            i += 1;
        }
        Ok(v)
    }
}

#[derive(Default)]
struct Writer {
    words: Vec<u32>,
    bits: usize,
}

impl Writer {
    fn fixed(&mut self, v: u64, bits: u32) {
        for i in 0..bits {
            if self.bits % 32 == 0 {
                self.words.push(0);
            }
            if v >> i & 1 == 1 {
                *self.words.last_mut().unwrap() |= 1 << (self.bits % 32);
            }
            self.bits += 1;
        }
    }

    fn vbr(&mut self, mut v: u64, bits: u32) {
        let low = (1u64 << (bits - 1)) - 1;
        while v > low {
            self.fixed(v & low | (low + 1), bits);
            v >>= bits - 1;
        }
        self.fixed(v, bits);
    }
}

/// What a walk over the module collects.
#[derive(Default)]
struct Found {
    /// Per block id: the abbreviations BLOCKINFO gives it.
    known: std::collections::BTreeMap<u32, Vec<Vec<Op>>>,
    precise: Option<u64>,
    /// Blocks written anew: where their contents start and how long they are, in words, and the new ones.
    anew: Vec<(usize, usize, Vec<u32>)>,
    /// Of each block around one of them: the place of its length word, and the end of its contents.
    around: Vec<(usize, usize)>,
    taken: usize,
}

fn strip_module(code: &[u8]) -> Res<(Vec<u8>, usize)> {
    if code.get(..4) != Some(&[0x42, 0x43, 0xc0, 0xde]) || code.len() % 4 != 0 {
        return Err("no bitcode".into());
    }
    let mut found = Found::default();
    let mut r = Reader {
        bytes: code,
        at: 32,
    };
    while r.at + 32 <= code.len() * 8 {
        if r.fixed(2)? != 1 {
            return Err("no block at the top".into());
        }
        block(&mut r, &mut found)?;
    }
    let mut words: Vec<u32> = code
        .chunks_exact(4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    // (a block's contents always begin and end at a word)
    for &(start, len, ref new) in &found.anew {
        let less = len - new.len();
        words[start - 1] = new.len() as u32;
        for &(at, end) in &found.around {
            if at < start && start + len <= end {
                words[at] -= less as u32;
            }
        }
    }
    for (start, len, new) in found.anew.iter().rev() {
        words.splice(*start..start + len, new.iter().copied());
    }
    Ok((
        words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        found.taken,
    ))
}

/// Reads a block whose ENTER_SUBBLOCK id was read.
fn block(r: &mut Reader<'_>, found: &mut Found) -> Res<()> {
    let id = r.vbr(8)? as u32;
    let width = r.vbr(4)? as u32;
    r.align();
    let len = r.fixed(32)? as usize;
    let start = r.at / 32;
    let end = start + len;
    // (the names of the marks stand ahead of every function)
    if id == ATTACHMENT_BLOCK
        && let Some(precise) = found.precise
    {
        let taken = found.taken;
        let mut w = Writer::default();
        let mut kept = found.known.get(&id).cloned().unwrap_or_default();
        loop {
            match r.fixed(width)? {
                0 => break,
                1 => return Err("a block among the marks".into()),
                2 => kept.push(r.definition()?),
                n => {
                    let v = r.record(n, &kept)?;
                    if v[0] != u64::from(ATTACHMENT_RECORD) {
                        return Err("an unknown record among the marks".into());
                    }
                    // An odd number of values: the instruction's number first.
                    let lead = (v.len() - 1) % 2;
                    let mut new = v[..1 + lead].to_vec();
                    for pair in v[1 + lead..].chunks_exact(2) {
                        if pair[0] == precise {
                            found.taken += 1;
                        } else {
                            new.extend(pair);
                        }
                    }
                    if new.len() > 1 + lead {
                        w.fixed(3, width);
                        w.vbr(new[0], 6);
                        w.vbr(new.len() as u64 - 1, 6);
                        new[1..].iter().for_each(|&v| w.vbr(v, 6));
                    }
                }
            }
        }
        r.align();
        w.fixed(0, width);
        if found.taken != taken {
            found.anew.push((start, len, w.words));
        }
    } else if id == 0 || id == MODULE_BLOCK || id == METADATA_BLOCK || id == FUNCTION_BLOCK {
        found.around.push((start - 1, end));
        let mut about = None;
        let mut own = found.known.get(&id).cloned().unwrap_or_default();
        loop {
            match r.fixed(width)? {
                0 => break,
                1 => block(r, found)?,
                2 => {
                    let ops = r.definition()?;
                    match about {
                        Some(of) if id == 0 => found.known.entry(of).or_default().push(ops),
                        _ => own.push(ops),
                    }
                }
                n => {
                    let v = r.record(n, &own)?;
                    if id == 0 && v[0] == 1 {
                        about = v.get(1).map(|&of| of as u32);
                    }
                    if id == METADATA_BLOCK && v[0] == u64::from(KIND_RECORD) {
                        let name = v[2..].iter().map(|&c| c as u8);
                        if name.eq(b"dx.precise".iter().copied()) {
                            found.precise = Some(v[1]);
                        }
                    }
                }
            }
        }
        r.align();
    } else {
        r.at = end * 32;
    }
    if r.at != end * 32 {
        return Err(format!("block {id} ends elsewhere"));
    }
    Ok(())
}

/// MD5, or with `container` the form D3D12 checks: the last block carries the number of bits first and
/// `2 * bytes + 1` last.
fn md5(data: &[u8], container: bool) -> [u8; 16] {
    let bits = (data.len() as u32) << 3;
    let whole = data.len() / 64 * 64;
    let left = &data[whole..];
    let mut tail = Vec::with_capacity(128);
    if container && left.len() < 56 {
        tail.extend(bits.to_le_bytes());
    }
    tail.extend(left);
    tail.push(0x80);
    if container && left.len() >= 56 {
        tail.resize(64, 0);
        tail.extend(bits.to_le_bytes());
    }
    // (one word at the end in the container's form, two in the plain one)
    while tail.len() % 64 != if container { 60 } else { 56 } {
        tail.push(0);
    }
    if container {
        tail.extend((((data.len() as u32) << 1) | 1).to_le_bytes());
    } else {
        tail.extend(((data.len() as u64) << 3).to_le_bytes());
    }
    const TURN: [[u32; 4]; 4] = [
        [7, 12, 17, 22],
        [5, 9, 14, 20],
        [4, 11, 16, 23],
        [6, 10, 15, 21],
    ];
    let sines: Vec<u32> = (1..=64)
        .map(|i| (f64::from(i).sin().abs() * 4_294_967_296.0) as u32)
        .collect();
    let mut s = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for b in data[..whole].chunks_exact(64).chain(tail.chunks_exact(64)) {
        let x: Vec<u32> = b
            .chunks_exact(4)
            .map(|w| u32::from_le_bytes([w[0], w[1], w[2], w[3]]))
            .collect();
        let [mut a, mut b, mut c, mut d] = s;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => (b & c | !b & d, i),
                1 => (d & b | !d & c, (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), 7 * i % 16),
            };
            let r = a
                .wrapping_add(f)
                .wrapping_add(sines[i])
                .wrapping_add(x[g])
                .rotate_left(TURN[i / 16][i % 4]);
            (a, b, c, d) = (d, b.wrapping_add(r), b, c);
        }
        for (s, v) in s.iter_mut().zip([a, b, c, d]) {
            *s = s.wrapping_add(v);
        }
    }
    let mut out = [0; 16];
    for (o, s) in out.chunks_exact_mut(4).zip(s) {
        o.copy_from_slice(&s.to_le_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_of_known_texts() {
        let hex = |b: [u8; 16]| b.iter().map(|b| format!("{b:02x}")).collect::<String>();
        assert_eq!(hex(md5(b"", false)), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(
            hex(md5(b"message digest", false)),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
        let long =
            b"12345678901234567890123456789012345678901234567890123456789012345678901234567890";
        assert_eq!(hex(md5(long, false)), "57edf4a22be3c955ac49da2e2107b67a");
    }

    /// The container's form, against the translator's own (`xiaohu_shader`, `container::hash`): a wrong
    /// one and D3D12 refuses the program. The lengths are those where the padding changes.
    #[test]
    fn the_containers_hash_at_the_lengths_where_the_padding_changes() {
        let data: Vec<u8> = (0..63u32).map(|i| (i * 37 + 11) as u8).collect();
        for (n, want) in [
            (51, "4682e327a2a44686e34e442609d88ea0"),
            (52, "ed7e61193f0990f4f1410745da9b0d6b"),
            (55, "2bebc3f080efe5a1a52a5ba7b6046294"),
            (56, "8b2e5acf1370218dbe7676665a222418"),
            (63, "9191ccf121bbdcef238ff1a0758476f4"),
        ] {
            let hex: String = md5(&data[..n], true)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(hex, want, "{n} bytes");
        }
    }

    #[test]
    fn numbers_come_back_as_written() {
        let mut w = Writer::default();
        let values = [0u64, 1, 31, 32, 33, 1000, 1 << 20, (1 << 32) + 5];
        for v in values {
            w.fixed(5, 3);
            w.vbr(v, 6);
        }
        let bytes: Vec<u8> = w.words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let mut r = Reader {
            bytes: &bytes,
            at: 0,
        };
        for v in values {
            assert_eq!((r.fixed(3).unwrap(), r.vbr(6).unwrap()), (5, v));
        }
    }

    #[test]
    fn what_is_no_program_is_refused() {
        assert!(without_precise(b"").is_err());
        assert!(without_precise(&[0; 64]).is_err());
    }
}
