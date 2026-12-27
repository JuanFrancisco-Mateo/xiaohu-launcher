// raw.hlsl - what DLSS Ray Reconstruction gets of the title's ray-traced reflections (crate::refl_calm::raw, which has
// the why): the frame's rays as they are where a mirror moves, over the calmed picture, how far they went and the surface
// they were sent off. Compiled by D3DCompile (cs_5_1). It runs behind `strong` of refl_calm.hlsl with OWN_RAYS, whose
// `mine` it reads.

#define RS "RootConstants(num32BitConstants=8, b0), DescriptorTable(SRV(t0)), DescriptorTable(SRV(t1)), DescriptorTable(SRV(t2)), DescriptorTable(SRV(t3)), DescriptorTable(SRV(t4)), DescriptorTable(UAV(u0)), DescriptorTable(UAV(u1)), DescriptorTable(UAV(u2)), StaticSampler(s0, filter=FILTER_MIN_MAG_MIP_POINT, addressU=TEXTURE_ADDRESS_CLAMP, addressV=TEXTURE_ADDRESS_CLAMP)"

cbuffer Constants : register(b0)
{
    uint2 size;       // the image, pixels
    uint channel;     // the depth's channel in t0 (0 the scene's, 1 the glass's)
    uint known;       // ROUGHNESS, LENGTHS: which of the inputs below are there
    uint feed;        // CALM, MOVING, RAYS: which pixels get a ray
    uint frame;       // another number every frame
    uint2 unused;
};
static const uint ROUGHNESS = 1, LENGTHS = 2;
static const uint CALM = 0, MOVING = 1, RAYS = 2;

Texture2D<float4> depths : register(t0);    // reversed: near 1 / distance, 0 for nothing
Texture2D<float4> vectors : register(t1);   // pixels, from this frame's point to the last frame's
Texture2D<float4> surfaces : register(t2);  // the normal, packed (`normal_of`); roughness in w
Texture2D<float4> hits : register(t3);      // how far the reflected rays went, metres (x), at half size in the upper left quarter
Texture2D<uint> mine : register(t4);        // what this frame's rays met, each in the pixel it was sent for; 0 for none
RWTexture2D<uint> image : register(u0);     // the title's image with the calmed picture in it, R9G9B9E5 in 32 bits
RWTexture2D<float> length_out : register(u1);
RWTexture2D<uint> lobe_out : register(u2);  // the rays' normal and roughness, the title's four bytes; all ones for none
SamplerState nearest : register(s0);

// Two pixels are of one surface where their depths differ by less than this part, their normals by less than this
// cosine and their kinds (`rough_of`) by less than this. (As in refl_calm.hlsl.)
static const float SURFACE = 0.05, ALIKE = 0.9, KIND = 0.4;
// From this many pixels of motion a frame on a mirror gets the rays alone. (Below it refl_calm makes it of its own rays
// of many frames: `STANDS` there.)
static const float STANDS = 0.5;
// On a grainy surface (wet asphalt, worn varnish) every pixel faces another way, and on one that is not quite smooth
// every ray goes another: now and then one meets a lamp, in the next frame another's does, and Ray Reconstruction keeps
// each as a point of light that jumps. There a ray counts at most so many times what is around it (`held`), and half of
// the pixel stays the calmed picture's: that has the light of all the rays of many frames, so a lamp's glow is about as
// bright while the camera moves.
static const float STRAY = 12.0, HALF = 0.5;
// Where that begins and where it is whole: how far the surface turns from one ray's place to another's (1 less the
// cosine, on average), and how rough it is. On a flat smooth mirror single points are the picture in it: it is left
// alone. (Between them the bound is wider, doubled so many times.)
static const float2 GRAINY = float2(0.004, 0.01), UNEVEN = float2(0.08, 0.2);
static const float WIDER = 10.0;
// The rays of a rough surface go everywhere, every frame one of another length, and what it shows is carried by it: from
// here to there the length told goes down to a centimetre. (One that is not steady lets the picture boil.)
static const float2 CARRIES = float2(0.25, 0.5);
// What Ray Reconstruction wants where nothing is (NVIDIA's guide, 3.4.9).
static const float NOTHING = 65504.0;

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

// The surface's normal: two numbers of 12 bits (octahedral) in three bytes.
float3 normal_of(float3 bytes)
{
    const uint3 b = uint3(bytes * 255.0 + 0.5);
    const float2 o = float2(b.x | ((b.y & 15u) << 8), (b.y >> 4) | (b.z << 4)) / 4095.0 * 2.0 - 1.0;
    float3 n = float3(o, 1.0 - abs(o.x) - abs(o.y));
    const float t = saturate(-n.z);
    n.xy += float2(n.x >= 0.0 ? -t : t, n.y >= 0.0 ? -t : t);
    return normalize(n);
}

// 0 for a mirror, 1 for a rough surface.
float rough_of(float roughness) { return smoothstep(0.1, 0.25, roughness); }

// Numbers without a pattern over pixels or frames, which Ray Reconstruction would keep as detail. (The published hash
// pcg3d, see CREDITS.md.)
uint3 scrambled(uint3 v)
{
    v = v * 1664525u + 1013904223u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    v ^= v >> 16u;
    v.x += v.y * v.z;
    v.y += v.z * v.x;
    v.z += v.x * v.y;
    return v;
}

// How much of a pixel is the ray's: of a mirror that moves all, of one that stands and of a rough surface nothing.
// There the calmed picture is the better one: it holds the rays of many frames, and the title's rays come in a pattern
// that begins anew every eight, which no longer averaging would take out.
float share_of(uint2 p, float rough)
{
    const float moves = (1.0 - rough) * saturate(length(vectors.Load(int3(p, 0)).xy) / STANDS);
    return feed == MOVING ? moves : feed == RAYS ? 1.0 : 0.0;
}

// (By the strongest channel: a blue lamp has a fourteenth of a white one's luminance.)
float strongest(float3 c) { return max(c.r, max(c.g, c.b)); }
float3 held(float3 c, float limit) { return c * min(1.0, limit / max(strongest(c), 1e-10)); }

// The opaque surfaces: a ray for every point of the half grid at most. A pixel takes one of those around it that were
// sent from its own surface, by chance, the near ones first: on a mirror hardly any but the nearest. That is a sample
// for every pixel, no two frames alike and few neighbours the same. How far what it shows lies behind the surface is the
// mean of those rays, by the same weights, the near hits counting most: no noise, which a guide must not have.
//
// Stray ones are held to what is around them: `STRAY` times the calmed picture or the mean of the other rays, whichever
// way their places face.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void half_grid(uint3 at : SV_DispatchThreadID)
{
    const uint2 p = at.xy;
    if (any(p >= size)) return;
    const float depth = depths.Load(int3(p, 0))[channel];
    if (!(depth > 0.0))
    {
        length_out[p] = NOTHING;
        lobe_out[p] = 0xffffffffu;
        return;
    }
    const float4 surface = (known & ROUGHNESS) != 0 ? saturate(surfaces.Load(int3(p, 0))) : float4(0.5, 0.5, 0.5, 0.0);
    const uint4 bytes = uint4(surface * 255.0 + 0.5);
    lobe_out[p] = (known & ROUGHNESS) != 0 ? bytes.x | (bytes.y << 8) | (bytes.z << 16) | (bytes.w << 24) : 0xffffffffu;
    const float rough = rough_of(surface.w);
    const float3 normal = normal_of(surface.xyz);
    const float share = share_of(p, rough);
    // (Halved so many times a pixel squared.)
    const float fades = lerp(4.0, 0.35, rough);
    const uint3 random = scrambled(uint3(p, frame));
    uint picked = 0u, chance = random.x;
    float total = 0.0, far = 0.0, near = 0.0;
    // Of all the rays around, whichever way their places face: how many, the sum of their strongest channels and the
    // most of these, how far the surface turns.
    float rays = 0.0, bright = 0.0, brightest = 0.0, turns = 0.0;
    [loop] for (uint n = 0; n < 9; n++)
    {
        const int2 cell = int2(p >> 1) + int2(n % 3, n / 3) - 1;
        if (any(cell < 0) || any(cell * 2 >= int2(size))) continue;
        const uint4 four = mine.GatherRed(nearest, float2(cell * 2 + 1) / float2(size)).wzxy;
        if (all(four == 0u)) continue;
        const uint one = four.x != 0u ? 0u : four.y != 0u ? 1u : four.z != 0u ? 2u : 3u;
        const int2 q = cell * 2 + int2(one & 1u, one >> 1);
        if (any(q >= int2(size)) || abs(depths.Load(int3(q, 0))[channel] - depth) > SURFACE * depth) continue;
        float faces = 1.0;
        if ((known & ROUGHNESS) != 0)
        {
            const float4 its = saturate(surfaces.Load(int3(q, 0)));
            if (abs(rough_of(its.w) - rough) > KIND) continue;
            faces = dot(normal_of(its.xyz), normal);
        }
        const float its_most = strongest(unpack(four[one]));
        rays += 1.0;
        bright += its_most;
        brightest = max(brightest, its_most);
        turns += 1.0 - faces;
        if (faces < ALIKE) continue;
        const float2 off = float2(q - int2(p));
        const float w = exp2(-fades * dot(off, off));
        const float went = (known & LENGTHS) != 0 ? abs(hits.Load(int3(cell, 0)).x) : 0.0;
        if (went > 0.01)
        {
            near += w / min(went, 1e4);
            far += w;
        }
        total += w;
        chance = chance * 747796405u + 2891336453u;
        const uint word = ((chance >> ((chance >> 28) + 4u)) ^ chance) * 277803737u;
        if (float(word >> 8) * (total / 16777216.0) < w) picked = four[one];
    }
    // (0: what it shows lies on the surface and moves with it, as without any guide.)
    const float carried = 1.0 - smoothstep(CARRIES.x, CARRIES.y, surface.w);
    length_out[p] = near > 0.0 ? max(far / near * carried * carried, 0.01) : 0.0;
    if (picked == 0u || share <= 0.0) return;
    const float3 calm = unpack(image[p]);
    // (Of fewer than four, at an edge or on a thin thing, there is nothing to judge by.)
    const float asked = rays < 3.5 ? 0.0 : max(smoothstep(GRAINY.x, GRAINY.y, turns / rays), smoothstep(UNEVEN.x, UNEVEN.y, surface.w));
    const float around = max(strongest(calm), (bright - brightest) / max(rays - 1.0, 1.0));
    const float limit = asked > 0.0 ? STRAY * exp2(WIDER * (1.0 - asked)) * around : 65408.0;
    image[p] = pack(lerp(calm, held(unpack(picked), limit), share * (1.0 - HALF * asked)));
}

// The glass, flat and smooth, with a ray for every pixel (the few that were not sent: the mean of those beside them,
// `take`).
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void whole_grid(uint3 at : SV_DispatchThreadID)
{
    const uint2 p = at.xy;
    if (any(p >= size)) return;
    const uint ray = mine.Load(int3(p, 0));
    const float share = share_of(p, 0.0);
    if (ray == 0u || share <= 0.0 || !(depths.Load(int3(p, 0))[channel] > 0.0)) return;
    // (The calmed picture has a sixteenth of the ray in it at least, but for a pixel with a longer past: only one alone
    // in that is held.)
    const float3 calm = unpack(image[p]);
    image[p] = pack(lerp(calm, held(unpack(ray), 32.0 * strongest(calm)), share));
}
