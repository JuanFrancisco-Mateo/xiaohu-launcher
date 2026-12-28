// Inputs a mesh program sends as two halves in one number, mixed here by the pixel program (README, "Pairs that send halves").
// The title's mesh program rounds these values to halves and packs them itself, so nothing is lost by sending them so;
// only the mix across the triangle is ours and not the rasterizer's: a last bit of a value may differ, and a value
// that is the same at the three corners stays that value to the bit.
// The layout: the halves the pixel program reads, by row and then column of its signature, two in a number (the first
// in the low half), four numbers in a row HALVESn behind the last row of the signature. A build may pack fewer than it
// reads, from the front: the numbers it reads of HALVESn are the ones the mesh program has to send.
#ifndef XIAOHU_PACKED_HALVES_HLSLI
#define XIAOHU_PACKED_HALVES_HLSLI
#ifdef XIAOHU_PACKED_HALVES
float xiaohu_mix_half(uint a, uint b, uint c, float2 bary)
{
    float3 h = f16tof32(uint3(a, b, c)); // the low 16 bits of each
    return h.x + (h.y - h.x) * bary.x + (h.z - h.x) * bary.y;
}
// Half `sh` (0 the low, 16 the high one) of number `c` of input `row`; `plain` is the input without the define.
#define XIAOHU_HALF_IN(plain, row, c, sh)     xiaohu_mix_half(GetAttributeAtVertex(row, 0).c >> sh, GetAttributeAtVertex(row, 1).c >> sh,                     GetAttributeAtVertex(row, 2).c >> sh, inp.bary.yz)
#else
#define XIAOHU_HALF_IN(plain, row, c, sh) (plain)
#endif
#endif
