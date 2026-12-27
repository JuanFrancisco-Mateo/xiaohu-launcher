// linear_shadow_atlas.hlsli: the ray-traced lamp shadows' atlas with the light where the lighting reads it.
//
// The seven programs that include this file write and read an atlas of bytes, 8 x 8 pixels a tile, for the shadows of
// lamps ("Ray-traced local shadows" above low; low does not run them). The title keeps a byte of it as
// `min(class, 3) << 6 | round(63 sqrt(v))`: v is the light, class how settled the pixel is. But its lighting reads the
// same byte whole, as `byte / 255` (1cd9bc634417a981 at 0x2a98-0x2ab0): a settled pixel in full shadow (0xC0) is lit at
// three quarters, a half shadow too brightly, and tiles of unlike classes show as blocks.
//
// With XIAOHU_LINEAR_SHADOW_ATLAS (builds of their own in `linear-atlas/`) the byte is `round(63 v) << 2 | (3 - class)`
// in every place that stores or reads it. The lighting then reads v to within 3 / 255, and a settled pixel adds nothing.
// Two more things go with it:
// - the two filters (b1eb5db361c10621, c07823591d4c66c0) store the mean of nine values where the title stores the root
//   of their sum, which runs over;
// - a settled pixel takes a new ray at a tenth and not at a third: it gets one only every few frames, and the filter
//   leaves narrow half shadows alone, so their edges stayed grainy.
//
// All seven or none: `shader_replace::settle_shadow_atlas`. The two translated programs that write the atlas
// (eb9a057a81d18c42, e6ac855a4cddb16d) take the same byte with them (`emit/by_hash/shadow_atlas.rs`).
// The layout is another project's; see CREDITS.md.

// (2: the build for cards that want the ray queries' committed hits behind a branch, `intel/linear-atlas/`.)
#if defined(XIAOHU_LINEAR_SHADOW_ATLAS) && !defined(XIAOHU_COMMITTED_GUARD)
#if XIAOHU_LINEAR_SHADOW_ATLAS == 2
#define XIAOHU_COMMITTED_GUARD 1
#endif
#endif
