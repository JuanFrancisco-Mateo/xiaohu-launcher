// The entries of `by_hash::SHADOW_ATLAS`: data only, read by the code there. They hold only beside
// the seven replacements of the same path in their `linear-atlas/` builds
// (`by_hash::use_linear_shadow_atlas`): what the byte is and why stands in
// `shaders/replace/linear_shadow_atlas.hlsli`. A program's cache key takes what applies to it
// (`crate::emit::rules_for`).
//
// The title's byte is `min(class, 3) << 6 | round(63 sqrt(v))`, ours `round(63 v) << 2 | (3 - class)`.
&[
    // eb9a057a81d18c42, CS_TraceShadowRays_ScreenSpaceOnlyFullRes: `round(63 sqrt(v5))`, class 0
    // (0x60d0-0x60ec), stored at 0x6404 and 0x6410. The square root goes. Room for the shift: EXEC is
    // saved twice, into s[36:37] (0x60d8) and s[6:7] (0x60dc); the second goes, and its one reader
    // (0x6318) takes s[36:37], which nothing writes in between. No branch goes into 0x60d0..0x60f0.
    Code {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        from: 0x60d0,
        to: 0x60d4,
        every_host: true,
        words: &[0xBEA4_047E], // s_mov_b64 s[36:37], exec
    },
    Code {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        from: 0x60d8,
        to: 0x60f0,
        every_host: true,
        words: &[
            0xD54B_0005, 0x03C2_0AFF, 0x427C_0000, // v_fma_f32 v5, 63.0, v5, 0.5
            0x7E0A_0F05, // v_cvt_u32_f32 v5, v5
            0xD76F_0005, 0x020D_0505, // v_lshl_or_b32 v5, v5, 2, 3
        ],
    },
    Code {
        len: 29632,
        fnv: 0x40c3_10aa_bce1_82f4,
        from: 0x6318,
        to: 0x631c,
        every_host: true,
        words: &[0xBEFE_0424], // s_mov_b64 exec, s[36:37]
    },
    // e6ac855a4cddb16d, CS_TraceShadowRays_ScreenSpaceOnlyCheckerboard, stores the lane's own value
    // (0x6ccc-0x6cec, class 0) and the other pixel's of the pair (0x6f50-0x6f94). At 0x6ccc the square
    // root goes, and `s_and_b32 s0, s80, exec_lo` with `s_and_b32 s39, exec_lo, s0` becomes one
    // instruction with the same s39 and SCC (s0 is written again before anything else reads it). At
    // 0x6f80 the class is a value between 0 and 1, rounded (0x6b9c, 0x6f54, 0x6f70): `v_min_u32 v7, 3,
    // v7` does nothing there, and its place takes `3 - class`.
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6ccc,
        to: 0x6cd0,
        every_host: true,
        words: &[0x8727_7E50], // s_and_b32 s39, s80, exec_lo
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6cd4,
        to: 0x6cf0,
        every_host: true,
        words: &[
            0xBEA4_037E, // s_mov_b32 s36, exec_lo
            0xD54B_0009, 0x03C2_12FF, 0x427C_0000, // v_fma_f32 v9, 63.0, v9, 0.5
            0x7E0A_0F09, // v_cvt_u32_f32 v5, v9
            0xD76F_0005, 0x020D_0505, // v_lshl_or_b32 v5, v5, 2, 3
        ],
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6f50,
        to: 0x6f54,
        every_host: true,
        words: &[0x7E0C_0307], // v_mov_b32 v6, v7
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6f80,
        to: 0x6f84,
        every_host: true,
        words: &[0x4C0E_0E83], // v_sub_nc_u32 v7, 3, v7
    },
    Code {
        len: 32896,
        fnv: 0x342a_9848_c7dc_1377,
        from: 0x6f94,
        to: 0x6f9c,
        every_host: true,
        words: &[0xD76F_0006, 0x041D_0506], // v_lshl_or_b32 v6, v6, 2, v7
    },
]
