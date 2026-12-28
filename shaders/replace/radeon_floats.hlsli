#ifndef XIAOHU_RADEON_FLOATS_INCLUDED
#define XIAOHU_RADEON_FLOATS_INCLUDED

// What a Radeon makes cheapest of the console's floats. The build compiles a source that includes
// this file once more with XIAOHU_RADEON_FLOATS into `radeon/` (README, "Builds for a Radeon"); the
// ordinary build has none of it: there each macro below is its argument.
//
// The console's product gives zero for zero times anything. For two finite factors that is the plain
// product. The two differ only where a factor is infinite (or no number) and the other is zero, so
// a source uses the plain product there and says at the few places where an infinity can come up in
// what it works out itself what becomes of it:
// - RADEON_HELD(x): x is a reciprocal (or 1/sqrt) that may be one of zero. The largest number in
//   place of infinity: times zero it is zero again, times anything else it is as good as infinite.
// - RADEON_LOG2(x): the logarithm of what may be zero, for a power p * log2(x). As above, below.
// - RADEON_NUMBER(x): what goes into a picture of floats, which the next frame reads again: zero
//   for what is no number, so that nothing read from memory can stay there either.
// The build is strict (`-Gis`): without it the compiler may take these tests out.
#ifdef XIAOHU_RADEON_FLOATS
#define RADEON_HELD(x) min((x), asfloat(0x7f7fffffu))
#define RADEON_LOG2(x) max(log2(x), asfloat(0xff7fffffu))
#define RADEON_NUMBER(x) select(isnan(x), 0.0f, (x))
#else
#define RADEON_HELD(x) (x)
#define RADEON_LOG2(x) log2(x)
#define RADEON_NUMBER(x) (x)
#endif

#endif
