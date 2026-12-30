#ifndef XIAOHU_NATIVE_LIGHT_NEARBY_INCLUDED
#define XIAOHU_NATIVE_LIGHT_NEARBY_INCLUDED

// For the program that gathers the indirect light over the frames (34fb51b8a0312e82), whose views and samplers these name as it does.
//
// The title looks for a point's light in the four texels of the frame before that it came from. Where none of them fits it shows this frame's few
// rays as they are; and it keeps a light for a frame or two only where that of the nearest probe is unsteady (the four bits its gathering leaves
// for each point). Leaves have both all the time, for they move, are thin, and have probes on them that do the same. By day the sky lights
// them evenly and nobody sees it; at night, by a few lamps, they flicker.
//
// Xiaohu Native's own, for the diffuse light alone. Leaves keep what the title finds in its four texels for `LEAVES_KEEP` frames; where it finds nothing,
// they take light of the frame before from a texel or two further on (`light_nearby`). All else, and leaves without any, take the mean of this
// frame's round the point (`light_round`).
//
// Light from nearby is for leaves alone. The ground a wheel has just left finds some within those two texels only along the wheel's edge as it was,
// and has none further in: with it a thin ring stood where the wheel had been. (That the ring is gone so was seen in the game by pixzl, who found the
// cause as well and whose patch has the mean for all else.)

/// The kind of surface leaves are.
static const uint LEAVES = 3u;
static const int LEAVES_KEEP = 8;
/// So many frames light from nearby counts at most; the second for a point with reflections, whose own frames go by the same number.
static const int NEARBY_KEEPS = 8;
static const int NEARBY_KEEPS_MIRRORED = 4;

/// Light as the title mixes it: what is brighter than one counts for less.
float3 light_pressed(float3 c) { return select(c > 1.0f, sqrt(c), c); }
float3 light_released(float3 c) { return select(c > 1.0f, c * c, c); }

/// The mean of the last frame's light (pressed) in the texels round the four whose upper left one is `corner`, by depth, kind and direction as the
/// title tests them; w: of how many frames it is, 0 if there is none.
float4 light_nearby(float2 from, float2 corner, float2 texel, float2 last, uint kind, float3 N, float z, float depthScale, float depthBias, float exposure)
{
    // The four themselves first: a leaf turns, so for leaves a direction that is far from the same will do.
    static const float2 PLACES[5] = { float2(0.0f, 0.0f), float2(-2.0f, -2.0f), float2(2.0f, 2.0f), float2(2.0f, -2.0f), float2(-2.0f, 2.0f) };
    const float least = select(kind == LEAVES, 0.0f, 0.75f);
    const float invZ = 1.0f / max(9.99999975e-06f, z);
    float4 sum = 0.0f;
    float weights = 0.0f;
    for (uint i = 0u; i < 5u; ++i)
    {
        const float2 at = corner + PLACES[i];
        const float2 uv = (at + 1.0f) * texel;
        // (Gather order: the lower left, the lower right, the upper right, the upper left.)
        const float4 x = at.x + float4(0.0f, 1.0f, 1.0f, 0.0f);
        const float4 y = at.y + float4(1.0f, 1.0f, 0.0f, 0.0f);
        const float4 depths = abs(prevDepthTex.GatherRed(s0, uv));
        const uint4 meta = asuint(prevMetaTex.GatherRed(s0, uv));
        const bool4 there = and(and(and(x >= 0.0f, x < last.x), and(y >= 0.0f, y < last.y)), and(depths != 0.0f, (meta >> 6u) == kind));
        const float4 off = depths - z;
        float4 w = select(there, 1.0f - saturate(min(abs(off), abs(off + depthBias)) * invZ * depthScale), 0.0f);
        if (!any(w > 0.0f))
        {
            continue;
        }
        const float4 ex = mad(prevNormTex.GatherRed(s0, uv), 2.0f, -1.0f);
        const float4 ey = mad(prevNormTex.GatherGreen(s0, uv), 2.0f, -1.0f);
        const float4 nz = 1.0f - abs(ex) - abs(ey);
        const float4 t = saturate(-nz);
        const float4 ox = ex + select(ex >= 0.0f, -t, t);
        const float4 oy = ey + select(ey >= 0.0f, -t, t);
        const float4 alike = (ox * N.x + oy * N.y + nz * N.z) * rsqrt(ox * ox + oy * oy + nz * nz);
        const float4 dx = x - from.x;
        const float4 dy = y - from.y;
        w = select(alike >= least, w / (1.0f + dx * dx + dy * dy), 0.0f);
        const float all = w.x + w.y + w.z + w.w;
        if (all > 0.0f)
        {
            // (What is no number counts as dark here, and does not spread.)
            const float4 r = max(prevDiffTex.GatherRed(s1, uv) * exposure, 0.0f);
            const float4 g = max(prevDiffTex.GatherGreen(s1, uv) * exposure, 0.0f);
            const float4 b = max(prevDiffTex.GatherBlue(s1, uv) * exposure, 0.0f);
            sum.x += dot(w, select(r > 1.0f, sqrt(r), r));
            sum.y += dot(w, select(g > 1.0f, sqrt(g), g));
            sum.z += dot(w, select(b > 1.0f, sqrt(b), b));
            sum.w += dot(w, (float4)(meta & 15u));
            weights += all;
        }
        if (i == 0u && weights > 0.25f)
        {
            break;
        }
    }
    return weights > 0.0f ? sum / weights : 0.0f;
}

/// The mean of this frame's light (pressed) round a point, of what is of its kind and at its depth; `own`: the point's. `aside`: how far the places looked
/// at lie beside those of a point that has light of its own (one that has none lies among such).
float3 light_round(int2 pix, int2 aside, int2 last, uint kind, float z, float2 toDepth, float3 own, float exposure)
{
    const float invZ = 1.0f / max(9.99999975e-06f, z);
    float4 sum = float4(own, 1.0f);
    for (uint i = 0u; i < 9u; ++i)
    {
        const int2 at = pix + aside + 2 * (int2(i % 3u, i / 3u) - 1);
        if (i == 4u || any(at < 0) || any(at > last))
        {
            continue;
        }
        const float depth = depthTex.Load(int3(at, 0)).x;
        const uint flags = gbufMatTex.Load(int3(at, 0)).y;
        const uint low = flags & 7u;
        const uint its = (low & 3u) == 1u ? 1u : low == 2u ? 2u : (low == 3u || (flags & 64u) != 0u) ? 3u : 0u;
        const float off = abs(toDepth.x / ((toDepth.y + 1.0f) - depth) - z) * invZ;
        const float w = (depth != 0.0f && its == kind) ? 1.0f - saturate(20.0f * off) : 0.0f;
        if (w > 0.0f)
        {
            sum += w * float4(light_pressed(max(curDiffTex.Load(int3(at, 0)).xyz * exposure, 0.0f)), 1.0f);
        }
    }
    return sum.xyz / sum.w;
}

// Every other point without light of this frame (`XIAOHU_NATIVE_GI_HALF_GATHER`, `render/half_gather.rs`): those whose x and y make an odd sum. The four
// beside such a one all have some.
static const int2 BESIDE[4] = { int2(-1, 0), int2(1, 0), int2(0, -1), int2(0, 1) };

/// How much each of the four counts, by its depth alone: on a slope two that lie across from each other count alike, and behind an edge next to nothing.
/// 0 for the sky and for what is outside the picture.
float4 beside_weights(int2 pix, int2 last, float z, float2 toDepth)
{
    const float4 depth = float4(
        depthTex.Load(int3(pix + BESIDE[0], 0)).x,
        depthTex.Load(int3(pix + BESIDE[1], 0)).x,
        depthTex.Load(int3(pix + BESIDE[2], 0)).x,
        depthTex.Load(int3(pix + BESIDE[3], 0)).x);
    const bool4 there = and(depth != 0.0f, bool4(pix.x > 0, pix.x < last.x, pix.y > 0, pix.y < last.y));
    const float4 off = abs(toDepth.x / ((toDepth.y + 1.0f) - depth) - z) / max(9.99999975e-06f, z);
    return select(there, 1.0f / (0.002f + off), 0.0f);
}

/// Which of the four lie in a tile the title leaves out: the gathering writes them black, and says nothing of them.
bool4 beside_tile_out(int2 pix)
{
    return uint4(
        tileMaskTex.Load(int3((pix + BESIDE[0]) >> 4, 0)).x,
        tileMaskTex.Load(int3((pix + BESIDE[1]) >> 4, 0)).x,
        tileMaskTex.Load(int3((pix + BESIDE[2]) >> 4, 0)).x,
        tileMaskTex.Load(int3((pix + BESIDE[3]) >> 4, 0)).x) != 0u;
}

/// What the gathering says of the nearest of the four: how sure its light is, and how open the place. With none of them there it keeps what the frames
/// before had.
uint beside_word(int2 pix, float4 w)
{
    const float most = max(max(w.x, w.y), max(w.z, w.w));
    if (most <= 0.0f)
    {
        return 255u;
    }
    const uint which = w.x == most ? 0u : w.y == most ? 1u : w.z == most ? 2u : 3u;
    return gbufRoughTex.Load(int3(pix + BESIDE[which], 0)).x;
}

/// Their light. (What is no number counts as dark, and does not spread.)
float3 beside_light(int2 pix, float4 w, float exposure)
{
    float3 sum = 0.0f;
    for (uint i = 0u; i < 4u; ++i)
    {
        sum += w[i] * light_pressed(max(curDiffTex.Load(int3(pix + BESIDE[i], 0)).xyz * exposure, 0.0f));
    }
    return light_released(sum / max(w.x + w.y + w.z + w.w, 1.0e-6f));
}

/// What those of them that mirror (`flag`) have in `from`; `none`, where none does.
float3 beside_mirrored(Texture2D<float4> from, uint flag, int2 pix, float4 w, float exposure, float3 none)
{
    float4 sum = 0.0f;
    for (uint i = 0u; i < 4u; ++i)
    {
        const int3 at = int3(pix + BESIDE[i], 0);
        if (w[i] > 0.0f && (giFlagsTex.Load(at).y & flag) != 0u)
        {
            sum += w[i] * float4(light_pressed(max(from.Load(at).xyz * exposure, 0.0f)), 1.0f);
        }
    }
    return sum.w > 0.0f ? light_released(sum.xyz / sum.w) : none;
}

#endif
