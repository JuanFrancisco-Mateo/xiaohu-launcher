// The pixel side of the foliage pairs (define XIAOHU_PAIR_HALVES; README, "Foliage pairs with fewer
// numbers a vertex"): adc5c689b0552cc2 + 64ea0f3428db6a24, 89a622617919c92a + 6539386abadf88c7,
// 903776ba469c8bac + 47ec43235084505f and fe660f2d6d57de76 + b0e293b1b8fa5a77.
// What the mesh programs no longer send is made here with their own arithmetic, at the three corners
// where it is not linear, and mixed as the rasterizer mixes: equal corners give their own value to the
// bit, others may differ in the last bits.
#include "host_forms.hlsli"

float pair_lmul(float a, float b)
{
    return select(min(abs(a), abs(b)) < asfloat(0x00800000u), 0.0f, a * b);
}

float3 pair_lmul3(float3 a, float3 b)
{
    return select(min(abs(a), abs(b)) < asfloat(0x00800000u), float3(0.0f, 0.0f, 0.0f), a * b);
}

// (`cross_exact` of the mesh programs)
float3 pair_cross(float3 a, float3 b)
{
    return float3(
        mad(a.y, b.z, -pair_lmul(a.z, b.y)),
        mad(a.z, b.x, -pair_lmul(a.x, b.z)),
        mad(a.x, b.y, -pair_lmul(a.y, b.x))
    );
}

float pair_mix(float3 corners, float3 bary)
{
    return corners.x + (corners.y - corners.x) * bary.y + (corners.z - corners.x) * bary.z;
}

float3 pair_mix3(float3 a, float3 b, float3 c, float3 bary)
{
    return a + (b - a) * bary.y + (c - a) * bary.z;
}

// Bytes of a word as the mesh programs turn them into floats.
float3 pair_tint(uint word)
{
    return float3(
        float(word & 0xffu) * asfloat(0x3b808081u),
        float((word >> 8u) & 0xffu) * asfloat(0x3b808081u),
        float((word >> 16u) & 0xffu) * asfloat(0x3b808081u)
    );
}

float pair_fade(uint byteVal)
{
    return float(byteVal) * asfloat(0x3b808081u);
}
