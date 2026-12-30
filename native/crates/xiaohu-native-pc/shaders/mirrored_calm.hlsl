// A longer, steadier history for what surfaces and windows mirror by rays (src/render/smooth/mirrored.rs, which has the why). From Xiaohu Classic's
// refl_calm.hlsl (GPL-3.0-or-later), its form `on` in the quick set, with what that leaves of it.
//
//   dxc -T cs_6_0 -E main -Fo mirrored_calm.dxil mirrored_calm.hlsl
//   dxc -T cs_6_0 -E main -D COPY=1 -Fo mirrored_calm_copy.dxil mirrored_calm.hlsl
//
// Colours are blended as p = rgb / sqrt(luma): the luma of p is the square root of the colour's, so a bright sample weighs by its root (no exposure is
// needed) and p * luma(p) is the colour again.
#ifdef COPY
// The engine's picture aside, and back.
Texture2D<uint> from : register(t0);
RWTexture2D<uint> to : register(u0);
[numthreads(8, 8, 1)]
void main(uint3 at : SV_DispatchThreadID) {
    uint2 size;
    from.GetDimensions(size.x, size.y);
    if (all(at.xy < size)) to[at.xy] = from[at.xy];
}
#else
cbuffer Constants : register(b0)
{
    uint2 size;       // the image, pixels
    uint follows;     // the history holds the frame right before
    uint known;       // ROUGHNESS: `surfaces` is there; GREEN: the depth is in the second channel (the glass's own)
};
static const uint ROUGHNESS = 1, GREEN = 2;

Texture2D<float4> depths : register(t0);       // reversed: near 1 / distance, 0 for nothing
Texture2D<float4> vectors : register(t1);      // pixels, from this frame's point to the last frame's
Texture2D<float4> surfaces : register(t2);     // roughness in w
Texture2D<float4> colour_in : register(t3);    // p; in w 1 where it is no longer the title's own
Texture2D<uint> meta_in : register(t4);        // depth (16-bit float), frames held << 16
Texture2D<uint> title : register(t5);          // the title's image as it made it
SamplerState bilinear : register(s0);
RWTexture2D<uint> image : register(u0);        // R9G9B9E5 in 32 bits, as the title packs it
RWTexture2D<float4> colour_out : register(u1);
RWTexture2D<uint> meta_out : register(u2);

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Two pixels are of one surface where their depths differ by less than this part.
static const float SURFACE = 0.05;
// The same between the frame before and this one, where the camera may have come nearer.
static const float SURFACE_BEFORE = 0.1;
// Frames of history at most: on a mirror, where what is reflected has edges that move (leaves), and on a rough
// surface, where it is a broad glow and the noise is strongest; between them by the roughness.
static const float LONG_MIRROR = 16.0;
static const float LONG_ROUGH = 40.0;
static const float2 ROUGH = float2(0.12, 0.35);
// The part of the spread the mean of the title's image around a pixel may lie off the history's by chance; what is
// more is a change of what is reflected, and the history goes along with it.
static const float2 CHANCE = float2(0.3, 0.4);
// The history is held within this many deviations of that mean.
static const float HELD = 2.0;
// Frames of history at a motion of m pixels a frame: most / (1 + MOVING * m), for a mirror and for a rough surface:
// what a mirror shows moves otherwise than its surface.
static const float2 MOVING = float2(6.0, 3.0);

float3 unpack(uint v)
{
    return float3(float(v & 511u), float((v >> 9) & 511u), float((v >> 18) & 511u)) * exp2(float(int(v >> 27) - 24));
}

uint pack(float3 c)
{
    c = clamp(c, 0.0, 65408.0);
    const float peak = max(c.r, max(c.g, c.b));
    int exponent = max(-16, int(floor(log2(max(peak, 1e-10))))) + 1;
    float scale = exp2(float(exponent - 9));
    uint3 m = uint3(floor(c / scale + 0.5));
    if (max(m.r, max(m.g, m.b)) > 511u)
    {
        exponent += 1;
        scale *= 2.0;
        m = uint3(floor(c / scale + 0.5));
    }
    exponent = min(exponent, 16);
    m = min(m, 511u);
    return peak > 0.0 ? (uint(exponent + 15) << 27) | m.r | (m.g << 9) | (m.b << 18) : 0u;
}

float3 enter(float3 c) { return c / sqrt(dot(c, LUMA) + 1e-10); }
float3 leave(float3 p) { return p * max(dot(p, LUMA), 0.0); }

// The 28 x 28 around the group's 16 x 16: the title's image, the depth (0 outside), and the history where each pixel was (its frames in w, 0 for none of
// the same surface).
#define APRON 6
#define GROUP 16
#define WIDE (GROUP + 2 * APRON)
groupshared float3 tile[WIDE * WIDE];
groupshared float tile_depth[WIDE * WIDE];
groupshared float4 tile_before[WIDE * WIDE];
groupshared uint found;   // whether the group's own pixels have a surface: few have one of glass

bool same_before(uint meta, float depth)
{
    const float was = f16tof32(meta & 0xffffu);
    return was != 0.0 && abs(was - depth) <= SURFACE_BEFORE * depth;
}

// The depths of q, q + (1, 0), q + (0, 1) and q + (1, 1), 0 outside the image. (A gather at the corner they share gives them as w, z, x, y.)
float4 depths_at(int2 q)
{
    const int2 last = int2(size) - 1;
    const float2 corner = float2(q + 1) / float2(size);
    float4 d = (known & GREEN) != 0 ? depths.GatherGreen(bilinear, corner) : depths.GatherRed(bilinear, corner);
    d = d.wzxy;
    for (int n = 0; n < 4; n++)
    {
        const int2 at = q + int2(n & 1, n >> 1);
        if (any(at < 0) || any(at > last)) d[n] = 0.0;
    }
    return d;
}

// A pixel without a surface has an empty history: all zero, as the textures are made.
void none_at(uint2 p)
{
    if (meta_out[p] == 0u) return;
    colour_out[p] = 0.0;
    meta_out[p] = 0u;
}

// The history at `at` by Catmull-Rom in five bilinear taps, held to the four pixels around it.
float3 sharp_between(float2 at, float3 c00, float3 c10, float3 c01, float3 c11)
{
    const float2 t1 = floor(at);
    const float2 f = at - t1;
    const float2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    const float2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    const float2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    const float2 w3 = f * f * (-0.5 + 0.5 * f);
    const float2 w12 = w1 + w2;
    const float2 texel = 1.0 / float2(size);
    const float2 p0 = (t1 - 0.5) * texel;
    const float2 p3 = (t1 + 2.5) * texel;
    const float2 p12 = (t1 + 0.5 + w2 / w12) * texel;
    float3 sum = colour_in.SampleLevel(bilinear, float2(p12.x, p0.y), 0).rgb * (w12.x * w0.y);
    sum += colour_in.SampleLevel(bilinear, float2(p0.x, p12.y), 0).rgb * (w0.x * w12.y);
    sum += colour_in.SampleLevel(bilinear, float2(p12.x, p12.y), 0).rgb * (w12.x * w12.y);
    sum += colour_in.SampleLevel(bilinear, float2(p3.x, p12.y), 0).rgb * (w3.x * w12.y);
    sum += colour_in.SampleLevel(bilinear, float2(p12.x, p3.y), 0).rgb * (w12.x * w3.y);
    sum /= w12.x * w0.y + w0.x * w12.y + w12.x * w12.y + w3.x * w12.y + w12.x * w3.y;
    return clamp(sum, min(min(c00, c10), min(c01, c11)), max(max(c00, c10), max(c01, c11)));
}

float3 sharp_before(float2 at)
{
    const int2 b = int2(floor(at));
    const float3 c00 = colour_in.Load(int3(b, 0)).rgb, c10 = colour_in.Load(int3(b + int2(1, 0), 0)).rgb;
    const float3 c01 = colour_in.Load(int3(b + int2(0, 1), 0)).rgb, c11 = colour_in.Load(int3(b + int2(1, 1), 0)).rgb;
    return sharp_between(at, c00, c10, c01, c11);
}

[numthreads(GROUP, GROUP, 1)]
void main(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID, uint index : SV_GroupIndex)
{
    const int2 last = int2(size) - 1;
    const int2 origin = int2(group.xy) * GROUP - APRON;
    if (index == 0) found = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (index < GROUP * GROUP / 4)
    {
        const int2 own = int2(index % (GROUP / 2), index / (GROUP / 2)) * 2;
        if (any(depths_at(int2(group.xy) * GROUP + own) > 0.0)) InterlockedOr(found, 1u);
    }
    GroupMemoryBarrierWithGroupSync();
    if (found != 0u && index < WIDE * WIDE / 4)
    {
        const int2 quad = int2(index % (WIDE / 2), index / (WIDE / 2)) * 2;
        const float4 d = depths_at(origin + quad);
        for (uint o = 0; o < 4; o++)
        {
            const int2 at = quad + int2(o & 1, o >> 1);
            const int2 q = origin + at;
            float3 c = 0.0;
            float4 b = 0.0;
            if (d[o] > 0.0)
            {
                c = enter(unpack(title.Load(int3(q, 0))));
                const int2 was = int2(floor(float2(q) + vectors.Load(int3(q, 0)).xy + 0.5));
                if (follows != 0 && all(was >= 0) && all(was <= last))
                {
                    const uint m = meta_in.Load(int3(was, 0));
                    if (same_before(m, d[o])) b = float4(colour_in.Load(int3(was, 0)).rgb, max(float(m >> 16), 1.0));
                }
            }
            const uint i = at.y * WIDE + at.x;
            tile[i] = c;
            tile_depth[i] = d[o];
            tile_before[i] = b;
        }
    }
    GroupMemoryBarrierWithGroupSync();

    const uint2 p = group.xy * GROUP + local.xy;
    if (any(p >= size)) return;
    const int centre = int((local.y + APRON) * WIDE + local.x + APRON);
    const float depth = found != 0u ? tile_depth[centre] : 0.0;
    if (!(depth > 0.0))
    {
        none_at(p);
        return;
    }
    // A lone dot (one sample, held by the title's resolve until the next) is held to the range of the pixels around it.
    float3 now = tile[centre];
    const float own = dot(LUMA, now);
    float low = 1e9, high = 0.0, around = 0.0;
    for (int j = -1; j <= 1; j++)
    {
        for (int k = -1; k <= 1; k++)
        {
            const int n = centre + j * WIDE + k;
            if ((j == 0 && k == 0) || abs(tile_depth[n] - depth) > SURFACE * depth) continue;
            const float l = dot(LUMA, tile[n]);
            low = min(low, l);
            high = max(high, l);
            around += 1.0;
        }
    }
    if (around >= 5.0 && own > 0.0) now *= clamp(clamp(own, low, high) / own, 0.0, 8.0);
    const float rough = (known & ROUGHNESS) != 0 ? smoothstep(ROUGH.x, ROUGH.y, surfaces.Load(int3(p, 0)).w) : 0.0;

    // Around the pixel, on its surface, 5 x 5 taps every third pixel (wide enough for several of the noise's
    // blotches): the title's image and its spread, and how far the history's mean lies off it.
    float3 mean = 0.0, square = 0.0, off = 0.0;
    float taps = 0.0, pairs = 0.0;
    for (int y = -6; y <= 6; y += 3)
    {
        for (int x = -6; x <= 6; x += 3)
        {
            const int n = centre + y * WIDE + x;
            if (abs(tile_depth[n] - depth) > SURFACE * depth) continue;
            const float3 t = tile[n];
            const float4 b = tile_before[n];
            mean += t;
            square += t * t;
            taps += 1.0;
            if (b.w > 0.0)
            {
                off += t - b.rgb;
                pairs += 1.0;
            }
        }
    }
    mean /= taps;
    const float3 spread = sqrt(max(square / taps - mean * mean, 0.0));

    // The history where the surface was.
    const float2 motion = vectors.Load(int3(p, 0)).xy;
    float4 before = 0.0;
    float weight = 0.0;
    if (follows != 0)
    {
        const float2 at = float2(p) + motion;
        const int2 base = int2(floor(at));
        const float2 part = at - float2(base);
        uint alike = 0;
        for (int t = 0; t < 4; t++)
        {
            const int2 way = int2(t & 1, t >> 1);
            const int2 q = base + way;
            if (any(q < 0) || any(q > last)) continue;
            const uint m = meta_in.Load(int3(q, 0));
            if (!same_before(m, depth)) continue;
            const float2 share = lerp(1.0 - part, part, float2(way));
            const float w = share.x * share.y;
            before += float4(colour_in.Load(int3(q, 0)).rgb, float(m >> 16)) * w;
            weight += w;
            alike += 1;
        }
        // Between its pixels without the blur a plain blend would add every frame.
        if (alike == 4) before.rgb = sharp_before(at) * weight;
    }
    if (weight > 0.05)
    {
        before /= weight;
    }
    else
    {
        // At an outline, which the frame's jitter gives to one surface and the other in turn: the neighbours' of
        // the pixel's own.
        before = 0.0;
        weight = 0.0;
        for (int v = -1; v <= 1; v++)
        {
            for (int u = -1; u <= 1; u++)
            {
                const int n = centre + v * WIDE + u;
                if (tile_before[n].w > 0.0 && abs(tile_depth[n] - depth) <= SURFACE * depth)
                {
                    before += tile_before[n];
                    weight += 1.0;
                }
            }
        }
        if (weight > 0.0) before /= weight;
    }

    float3 result = now;
    float frames = 1.0;
    if (weight > 0.0)
    {
        const float3 least = 0.01 * mean;
        // The change that is more than chance: the history is moved along by it, and forgotten by its size.
        float3 change = 0.0;
        if (pairs >= 6.0)
        {
            off /= pairs;
            const float3 chance = lerp(CHANCE.x, CHANCE.y, rough) * spread + least;
            change = off - clamp(off, -chance, chance);
        }
        const float3 reach = HELD * spread + least;
        const float3 kept = clamp(before.rgb + change, mean - reach, mean + reach);
        const float forgotten = saturate(4.0 * abs(dot(change, LUMA)) / (dot(mean, LUMA) + 1e-6));
        const float most = lerp(LONG_MIRROR, LONG_ROUGH, rough) / (1.0 + lerp(MOVING.x, MOVING.y, rough) * length(motion));
        frames = max(1.0, min(before.w + 1.0, most) * (1.0 - forgotten));
        result = lerp(kept, now, 1.0 / frames);
    }
    result = max(result, 0.0);
    // (Rounded as the history holds it.)
    if (weight > 0.0) image[p] = pack(leave(f16tof32(f32tof16(result))));
    colour_out[p] = float4(result, weight > 0.0 ? 1.0 : 0.0);
    meta_out[p] = f32tof16(depth) | (uint(frames + 0.5) << 16);
}
#endif
