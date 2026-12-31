//! Prepared pieces that lie on the drive packed once more, for players without room for all of them as they are once unpacked: with LZ4's block format ([`quick`]), which a thread
//! unpacks several times as fast as what the game's own files have. Only with `XIAOHU_NATIVE_TEXTURES_AHEAD_PACKED=1`, off by itself.
//!
//! **On the drive** it is a store like the first one ([`super::prepared`]), by the same code, in a folder of its own beside that one's parts ([`FOLDER`]). Its parts begin with another
//! number: a version that does not know them never looks into that folder, and if somebody lays its files beside the others, they are "of another way to unpack" and void. A piece has
//! the same [`super::prepared::Id`] here and there.
//!
//! **A piece** begins with eight bytes: how it is packed, and how many bytes come of it. What would not get an eighth smaller lies there as it is: it costs no unpacking then. The sum in
//! the index is over the bytes that come of it. So what is given out has always been looked at whole, whatever became of the file; that unpacking itself keeps within its places
//! needs no sum, for each length is looked at before it is used.
use xiaohu_native_deflate::quick;
use zlib_rs::crc32::crc32;

/// Where they lie in the folder of what is prepared.
pub(super) const FOLDER: &str = "packed";
/// Goes up when pieces are laid out in another way.
pub(super) const LAYOUT: u32 = 1;

/// How a piece begins: these letters, and how many bytes come of it. (Other letters: a way to pack nobody here knows, and the piece counts as not there.)
pub(super) const HEAD: usize = 8;
const PLAIN: [u8; 4] = *b"XPK0";
const QUICK: [u8; 4] = *b"XPK1";

/// Whether there are to be such pieces: the command makes them, and the game takes them.
pub(super) fn on() -> bool {
    !cfg!(test) && xiaohu_native_core::switch::on("XIAOHU_NATIVE_TEXTURES_AHEAD_PACKED")
}

/// What a thread needs that packs.
#[derive(Default)]
pub(super) struct Packer {
    quick: quick::Packer,
    again: Vec<u8>,
}

impl Packer {
    /// A piece as it is to be laid in. Nothing: there is nothing in it, or it is too long.
    pub(super) fn pack(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        /// What only one piece in many has needed goes again.
        const KEPT: usize = 16 << 20;
        let long = u32::try_from(bytes.len()).ok().filter(|&long| long > 0 && long < u32::MAX - HEAD as u32)?;
        let packed = self.quick.pack(bytes).filter(|packed| packed.len() <= bytes.len() - bytes.len() / 8);
        // (Unpacked once here, so that nobody has to do it in the game to know that it is right.)
        let packed = packed.filter(|packed| {
            self.again.clear();
            self.again.resize(bytes.len(), 0);
            quick::unpack(packed, &mut self.again).is_ok() && self.again == bytes
        });
        self.again.clear();
        self.again.shrink_to(KEPT);
        let (letters, stored) = packed.as_deref().map_or((PLAIN, bytes), |packed| (QUICK, packed));
        Some([&letters[..], &long.to_le_bytes(), stored].concat())
    }
}

/// Puts what comes of a piece into the beginning of `out`, and says how many bytes that is. Nothing: it is no such piece, is longer than its place, or `sum` is not the sum over what came
/// of it. (`out` may have anything in it then.)
pub(super) fn unpack(stored: &[u8], out: &mut [u8], sum: u32) -> Option<usize> {
    let (head, stored) = stored.split_at_checked(HEAD)?;
    let long = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let out = out.get_mut(..long).filter(|out| !out.is_empty())?;
    if head[..4] == QUICK {
        quick::unpack(stored, out).ok()?;
    } else if head[..4] == PLAIN && stored.len() == long {
        out.copy_from_slice(stored);
    } else {
        return None;
    }
    (crc32(0, out) == sum).then_some(long)
}

/// What a piece will take here, more or less, from how long it is in the game's file and unpacked: this way to pack takes some three eighths more than the game's. (Reckoned from blocks of
/// a mod's textures, never measured on the game's own. What a store holds in the end goes by what is laid in.)
pub(super) fn guess(stored: u32, bytes: u32) -> u32 {
    stored.saturating_add(stored / 8 * 3).min(bytes).saturating_add(HEAD as u32)
}

#[cfg(test)]
#[path = "packed_tests.rs"]
mod tests;
