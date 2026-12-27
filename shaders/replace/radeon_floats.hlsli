#ifndef XIAOHU_RADEON_FLOATS_INCLUDED
#define XIAOHU_RADEON_FLOATS_INCLUDED

// The console's product, in which zero times anything is zero, as a Radeon makes it cheapest. The
// build compiles a source that includes this file once more with XIAOHU_RADEON_FLOATS into
// `radeon/` (README, "Builds for a Radeon"); the ordinary build has none of it.
#ifdef XIAOHU_RADEON_FLOATS
// The plain product, and zero where that is no number: zero times infinity, and also a number that
// was none before. So no new one can come up and stay in what a pass reads back from the frame
// before. The ordinary form tells zeros apart by two tests of the bits, which AMD's compiler makes
// five instructions of for each product; this is two.
float  radeon_mul(float a, float b)   { float p = a * b;  return isnan(p) ? 0.0f : p; }
float3 radeon_mul(float a, float3 b)  { float3 p = a * b; return select(isnan(p), 0.0f, p); }
float3 radeon_mul(float3 a, float3 b) { float3 p = a * b; return select(isnan(p), 0.0f, p); }
#endif

#endif
