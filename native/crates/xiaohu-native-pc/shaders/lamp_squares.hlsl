// How far the squares reach that the title's two programs for the lamps' shadow masks have work in (`render/lamp_squares.rs`).
//
// Both programs start a group for every square of 8 by 8 points. The first thing a group does is to look up what kind of square it is (bit 64: there is hair in
// it; the one program is for those, the other for the rest) and whether a lamp is listed for it, and to end, without having written anything, if it has no
// work. This asks the same two pictures the same two questions, a thread a square, and puts down how many groups across and down hold every square with work:
// the three numbers a dispatch is made of, 0 0 1 where there is none.
//
// Made with: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -Fo lamp_squares.dxil lamp_squares.hlsl
#define RS \
    "RootConstants(num32BitConstants=5, b0)," \
    "DescriptorTable(SRV(t0, flags=DESCRIPTORS_VOLATILE | DATA_VOLATILE))," \
    "DescriptorTable(SRV(t1, flags=DESCRIPTORS_VOLATILE | DATA_VOLATILE))," \
    "UAV(u0)"

cbuffer Each : register(b0)
{
    // What the title would have dispatched.
    uint2 groups;
    // 1: the squares with hair, 0: the others.
    uint hair;
    // Where the numbers of this run go, and where those of one much later will (bytes).
    uint at;
    uint clears;
};
// A texel for 16 by 16 points.
Texture2D<uint4> kinds : register(t0);
// The first layer, a texel for 8 by 8 points: where the square's list of lamps begins, all ones without one.
Texture3D<uint4> lamps : register(t1);
RWByteAddressBuffer numbers : register(u0);

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void main(uint3 square : SV_DispatchThreadID)
{
    bool is_kind = ((kinds.Load(int3(square.xy >> 1, 0)).x & 64) != 0) == (hair != 0);
    bool has_lamp = lamps.Load(int4(square.xy, 0, 0)).x != 0xffffffff;
    bool works = all(square.xy < groups) && is_kind && has_lamp;
    uint2 reach = WaveActiveMax(works ? square.xy + 1 : uint2(0, 0));
    if (WaveIsFirstLane())
    {
        if (reach.x != 0)
        {
            numbers.InterlockedMax(at, reach.x);
            numbers.InterlockedMax(at + 4, reach.y);
        }
        numbers.InterlockedMax(at + 8, 1);
    }
    if (all(square.xy == 0)) numbers.Store3(clears, uint3(0, 0, 0));
}
