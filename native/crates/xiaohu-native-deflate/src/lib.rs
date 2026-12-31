//! libdeflate's whole-buffer zlib decompression (libdeflate 1.27, Eric Biggers, MIT), built from its source folder
//! by `build.rs`, behind a small safe type: one decompressor per thread.
//!
//! On x86_64 processors with AVX2 and BMI2 (detected at runtime via CPUID + XGETBV), decompression dispatches to a
//! `/arch:AVX2` translation unit, if `XIAOHU_NATIVE_DEFLATE_BMI2=1` asks for it (off until it was measured); else, and on
//! all other processors, the portable baseline TU is used.

pub mod quick;

use std::ffi::c_void;
use std::sync::OnceLock;

unsafe extern "C" {
    fn libdeflate_alloc_decompressor() -> *mut c_void;
    fn libdeflate_free_decompressor(d: *mut c_void);
    fn libdeflate_zlib_decompress_ex(
        d: *mut c_void,
        input: *const c_void,
        in_nbytes: usize,
        out: *mut c_void,
        out_nbytes_avail: usize,
        actual_in_nbytes_ret: *mut usize,
        actual_out_nbytes_ret: *mut usize,
    ) -> i32;
}

#[cfg(target_arch = "x86_64")]
unsafe extern "C" {
    fn xiaohu_deflate_has_avx2_bmi2() -> i32;
    fn xiaohu_zlib_decompress_avx2_ex(
        d: *mut c_void,
        input: *const c_void,
        in_nbytes: usize,
        out: *mut c_void,
        out_nbytes_avail: usize,
        actual_in_nbytes_ret: *mut usize,
        actual_out_nbytes_ret: *mut usize,
    ) -> i32;
}

/// Whether this processor and OS support the BMI2 / AVX2 decompression path.
pub fn has_bmi2() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        static HAS: OnceLock<bool> = OnceLock::new();
        // SAFETY: portable baseline CPUID/XGETBV probe; safe on every x86-64 processor.
        *HAS.get_or_init(|| unsafe { xiaohu_deflate_has_avx2_bmi2() != 0 })
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        false
    }
}

fn bmi2_allowed() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let said = std::env::var("XIAOHU_NATIVE_DEFLATE_BMI2").unwrap_or_default();
        matches!(said.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
    })
}

/// Whether [`Decompressor::zlib`] uses the BMI2 / AVX2 path (supported by the processor and asked for by `XIAOHU_NATIVE_DEFLATE_BMI2=1`).
pub fn uses_bmi2() -> bool {
    has_bmi2() && bmi2_allowed()
}

/// What a decompression ended with (`enum libdeflate_result`): 1 bad data, 2 short output (not given when the
/// actual size is asked for), 3 insufficient space.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Error(pub i32);

/// A decompressor (a few KB of tables); not shared between threads.
pub struct Decompressor {
    raw: *mut c_void,
    bmi2: bool,
}

impl Decompressor {
    pub fn new() -> Option<Decompressor> {
        // SAFETY: a plain call in the baseline TU; null when out of memory.
        let raw = unsafe { libdeflate_alloc_decompressor() };
        (!raw.is_null()).then_some(Decompressor { raw, bmi2: uses_bmi2() })
    }

    /// Decompresses the zlib stream at the start of `input` into `out`: the bytes written (the stream may be
    /// shorter than `out`; bytes after the stream in `input` are left alone). Its Adler-32 is checked.
    pub fn zlib(&mut self, input: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        if self.bmi2 {
            self.zlib_bmi2_unchecked(input, out)
        } else {
            self.zlib_plain(input, out)
        }
    }

    /// Always decompresses through the portable baseline TU (no `/arch:AVX2`).
    pub fn zlib_plain(&mut self, input: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        let (mut used, mut written) = (0usize, 0usize);
        // SAFETY: a live decompressor; the input and output hold what is passed.
        let r = unsafe {
            libdeflate_zlib_decompress_ex(
                self.raw,
                input.as_ptr().cast(),
                input.len(),
                out.as_mut_ptr().cast(),
                out.len(),
                &mut used,
                &mut written,
            )
        };
        if r == 0 { Ok(written) } else { Err(Error(r)) }
    }

    /// Decompresses through the BMI2 / AVX2 TU when this processor supports it; `None` on processors without AVX2+BMI2.
    pub fn zlib_bmi2(&mut self, input: &[u8], out: &mut [u8]) -> Option<Result<usize, Error>> {
        has_bmi2().then(|| self.zlib_bmi2_unchecked(input, out))
    }

    fn zlib_bmi2_unchecked(&mut self, input: &[u8], out: &mut [u8]) -> Result<usize, Error> {
        #[cfg(target_arch = "x86_64")]
        {
            let (mut used, mut written) = (0usize, 0usize);
            // SAFETY: caller verified `has_bmi2()`; `self.raw` has identical layout across both TUs; slices are valid.
            let r = unsafe {
                xiaohu_zlib_decompress_avx2_ex(
                    self.raw,
                    input.as_ptr().cast(),
                    input.len(),
                    out.as_mut_ptr().cast(),
                    out.len(),
                    &mut used,
                    &mut written,
                )
            };
            if r == 0 { Ok(written) } else { Err(Error(r)) }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            self.zlib_plain(input, out)
        }
    }
}

impl Drop for Decompressor {
    fn drop(&mut self) {
        // SAFETY: the decompressor this owns.
        unsafe { libdeflate_free_decompressor(self.raw) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Python's `zlib.compress(b"hello hello hello hello")`, then three bytes that are not the stream's.
    const HELLO: [u8; 19] = [
        0x78, 0x9c, 0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x01, 0x68, 0x03, 0x08,
        0xb1, 0x00, 0x00, 0x00,
    ];

    fn check_one(d: &mut Decompressor, run: impl Fn(&mut Decompressor, &[u8], &mut [u8]) -> Result<usize, Error>) {
        let text = b"hello hello hello hello";
        let stream = &HELLO[..16];
        let mut out = [0xaau8; 32];
        assert_eq!(run(d, stream, &mut out), Ok(text.len()));
        assert_eq!(&out[..text.len()], text);
        assert!(out[text.len()..].iter().all(|&b| b == 0xaa));
        // Trailing input is ignored. With an exact fit, guard the end of the output slice.
        out.fill(0xaa);
        assert_eq!(run(d, &HELLO, &mut out[..text.len()]), Ok(text.len()));
        assert_eq!(&out[..text.len()], text);
        assert!(out[text.len()..].iter().all(|&b| b == 0xaa));

        // Insufficient space, then bad data: cut short, a wrong checksum, no stream.
        out.fill(0xaa);
        assert_eq!(run(d, stream, &mut out[..text.len() - 1]), Err(Error(3)));
        assert!(out[text.len() - 1..].iter().all(|&b| b == 0xaa));
        assert_eq!(run(d, stream, &mut []), Err(Error(3)));
        assert_eq!(run(d, &stream[..15], &mut out), Err(Error(1)));
        assert_eq!(run(d, &stream[..5], &mut out), Err(Error(1)));
        let mut wrong = HELLO;
        wrong[15] ^= 1;
        assert_eq!(run(d, &wrong, &mut out), Err(Error(1)));
        assert_eq!(run(d, &[], &mut out), Err(Error(1)));
        assert_eq!(run(d, &[0; 16], &mut out), Err(Error(1)));
        // The decompressor is good for the next stream after an error.
        out.fill(0xaa);
        assert_eq!(run(d, stream, &mut out), Ok(text.len()));
        assert_eq!(&out[..text.len()], text);
    }

    #[test]
    fn zlib_stream_and_its_errors() {
        let mut d = Decompressor::new().unwrap();
        check_one(&mut d, Decompressor::zlib);
        check_one(&mut d, Decompressor::zlib_plain);
        if has_bmi2() {
            check_one(&mut d, |d, i, o| d.zlib_bmi2(i, o).unwrap());
        }
    }
}
