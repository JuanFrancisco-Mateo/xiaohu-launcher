// Takes lone bright-blue dots out of the traced fog picture before the engine spreads each traced point over 5x5 others (src/render/smooth/fog.rs).
//
//   dxc -T cs_6_0 -E main -Gis -Fo fog_dots.dxil fog_dots.hlsl
//
// The engine traces fog in 8x4 tiles; on RX 9000 cards the first points of a tile can come out hundreds of times too blue.
// After the 5x5 spread those dots lose their sharp edge. Looking only at the first 4x2 points of each tile before the spread
// catches any point >8x bluer (by green) than the ring around those 8 and replaces it with the ring texel closest in depth.
cbuffer Constants : register(b0) {
    uint second;
};
Texture2D<float2> depths : register(t0);
RWTexture2D<float4> light : register(u0);
RWTexture2D<float4> clear : register(u1);

static const float TIMES = 8.0;
static const float SKY = 1e7;

float far(int2 p) {
    float2 d = depths[p];
    return second != 0 ? d.y : d.x;
}

float hue(int2 p) {
    float2 c = light[p].gb;
    return (c.y + 1e-4) / (c.x + 1e-4);
}

[numthreads(4, 2, 1)]
void main(uint2 tile : SV_GroupID, uint2 lane : SV_GroupThreadID) {
    uint2 size;
    light.GetDimensions(size.x, size.y);
    int2 first = int2(tile) * int2(8, 4), p = first + int2(lane), from = p;
    if (any(p >= int2(size)) || isnan(far(p))) return;
    float own = min(far(p), SKY), bluest = 0.0, off = 1e9;
    for (int y = -1; y <= 2; ++y) {
        for (int x = -1; x <= 4; ++x) {
            int2 q = first + int2(x, y);
            if ((x >= 0 && x < 4 && y >= 0 && y < 2) || any(q < 0) || any(q >= int2(size)) || isnan(far(q))) continue;
            bluest = max(bluest, hue(q));
            float apart = abs(min(far(q), SKY) - own);
            if (apart < off) {
                off = apart;
                from = q;
            }
        }
    }
    if (all(from == p) || hue(p) <= TIMES * bluest) return;
    light[p] = light[from];
    clear[p] = clear[from];
}