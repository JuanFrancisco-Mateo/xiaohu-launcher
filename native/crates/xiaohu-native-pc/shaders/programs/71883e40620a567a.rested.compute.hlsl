// 71883e40620a567a, compute, for a frame in which the rays of the reflections rest: nothing new was traced, so every point shows what it mirrored in the
// frame before, looked up where that is seen from here: by the distance of what is mirrored, by the point's own way over the screen, or by the far picture,
// whichever fits best. If none does, the mean of what is around, farther and farther off; else the nearest one, whatever it is.
//
// It runs in the place of the title's program (`render/mirror_rest.rs`) over the whole picture, with the root signature the pack made for that and at the
// registers the translation has; `render/stand_in.rs` compares them before.
//
// Taken over from the Coroq contributors (InternalEXE/coroq 1.6.0, `shaders/by-hand/71883e40620a567a.compute.hlsl`, the part for RESTED), copyright (C) 2026
// the Coroq contributors, GPL-3.0-or-later; changed on 30 December 2026: the bindings, and only what a rest needs.
//
// Made with: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug
// and once more with -D TABLED=1 as 71883e40620a567a.rested.tabled.dxil, for packs whose programs look views up in the title's tables (`FORMS` there).

#if TABLED
#define CLASS t5
#define PAST_NOTE t10
#define FLAG t11
#else
#define FLAG t5
#define CLASS t10
#define PAST_NOTE t11
#endif

cbuffer UserData : register(b0, space0) { uint4 ud[3]; };
cbuffer PassCb : register(b128, space1) { float4 passCb[49]; };
cbuffer PastCb : register(b129, space1) { float4 pastCb[30]; };

ByteAddressBuffer lightBuf : register(t128, space1);
ByteAddressBuffer eyeBuf : register(t129, space1);
ByteAddressBuffer wasLightBuf : register(t130, space1);

Texture2D<float4> depthTex : register(t1, space2);
Texture2D<float4> pastDepthTex : register(t3, space2);
Texture2D<float4> pastNormalTex : register(t4, space2);
Texture2D<uint4> flagTex : register(FLAG, space2);
Texture2D<float4> moveTex : register(t6, space2);
Texture2D<float4> hitTex : register(t9, space2);
Texture2D<uint4> classTex : register(CLASS, space2);
Texture2D<uint4> pastNoteTex : register(PAST_NOTE, space2);
Texture2D<float4> pastColourTex : register(t12, space2);
Texture2D<float4> normalTex : register(t13, space2);

RWTexture2D<uint4> noteOut : register(u2, space2);
#if TABLED
// Of the two pictures of what is mirrored only one is there in a frame: it is taken from the heap, by the place of its entry in table 1's list (in bits).
ByteAddressBuffer tables : register(t252, space1);
#define PLAIN 512u
#define PACKED 576u
// (The last place of the heap always shows nothing: `NULL_SLOT` in view_heap_layout.hlsli. So no word, whatever it says, leads out of the heap.)
#define NO_VIEW 999999u
uint Listed(uint entry) { return min(tables.Load(((ud[1].y + entry) >> 5u) << 2u) & 0x0fffffffu, NO_VIEW); }
#else
RWTexture2D<uint4> packedOut : register(u3, space2);
RWTexture2D<float4> plainOut : register(u4, space2);
#endif

static const float FAR = 3.40282347e+38;

uint Nudge(uint i) { return ((ud[2].w >> (i << 1)) & 3) << 2; }

#define PASS(o) (passCb[(o) >> 4][((o) >> 2) & 3])
#define PAST(o) (pastCb[(o) >> 4][((o) >> 2) & 3])
#define EYE(o) (Nudge(1) + (o))

float3 Open(float3 texel)
{
    uint bits = (uint(255.0 * texel.y) << 8 | uint(255.0 * texel.x)) | uint(255.0 * texel.z) << 16;
    float x = mad(0.000488400517, float(bits & 4095), -1.0);
    float y = mad(0.000488400517, float((bits >> 12) & 4095), -1.0);
    float z = (1.0 - abs(x)) - abs(y);
    float t = saturate(-z);
    return float3((x >= 0.0 ? -t : t) + x, (y >= 0.0 ? -t : t) + y, z);
}

float Per(float3 v) { return rsqrt(mad(v.z, v.z, mad(v.x, v.x, v.y * v.y))); }

int2 Seen(float3 p)
{
    float w = PAST(0x1dc) + mad(PAST(0x1cc), p.z, mad(PAST(0x1bc), p.y, PAST(0x1ac) * p.x));
    float x = PAST(0x1d0) + mad(PAST(0x1c0), p.z, mad(PAST(0x1b0), p.y, PAST(0x1a0) * p.x));
    float y = PAST(0x1d4) + mad(PAST(0x1c4), p.z, mad(PAST(0x1b4), p.y, PAST(0x1a4) * p.x));
    float inverse = 1.0 / w;
    return int2(int(round(mad(PASS(0x30), mad(x * inverse, 0.5, 0.5), -0.5))),
                int(round(mad(mad(y * inverse, -0.5, 0.5), PASS(0x34), -0.5))));
}

struct Past
{
    float4 n;
    float depth;
    float miss;
};

Past Look(int2 at, float3 from)
{
    Past p;
    float4 texel = pastNormalTex.Load(int3(at, 0));
    p.depth = pastDepthTex.Load(int3(at, 0)).x;
    float3 n = Open(texel.xyz);
    n = n * Per(n);
    p.n = float4(n, texel.w);
    float x = mad((float(at.x) + 0.5) * 2.0, PASS(0x38), -1.0);
    float y = mad(-((float(at.y) + 0.5) * 2.0), PASS(0x3c), 1.0);
    float3 d;
    d.x = mad(PASS(0x1b0), x, mad(PASS(0x1b4), y, PASS(0x1b8)));
    d.y = mad(PASS(0x1c0), x, mad(PASS(0x1c4), y, PASS(0x1c8)));
    d.z = mad(PASS(0x1d0), x, mad(PASS(0x1d4), y, PASS(0x1d8)));
    float unit = Per(d);
    float3 to = mad(abs(p.depth), -d, from);
    float twice = mad(unit * d.z, n.z, mad(unit * d.x, n.x, (unit * d.y) * n.y)) * 2.0;
    float3 bounce = mad(unit, d, -(twice * n));
    float square = mad(to.z, to.z, mad(to.x, to.x, to.y * to.y));
    float along = mad(bounce.z, to.z, mad(bounce.x, to.x, bounce.y * to.y));
    p.miss = abs(mad(-sqrt(square), along, square));
    return p;
}

float Length(float3 v) { return sqrt(mad(v.z, v.z, mad(v.y, v.y, v.x * v.x))); }

float Short(float3 dp) { return 1.0 / max(asfloat(0x3951b717), Length(dp)); }

#define APART 0.15
#define RINGS 5
#define BESIDE 8

static const int2 Beside[BESIDE] = { int2(2, 0), int2(-2, 0), int2(0, 2), int2(0, -2), int2(2, 2), int2(-2, -2), int2(2, -2), int2(-2, 2) };

groupshared float4 places[64];
groupshared float3 facings[64];

struct Spot
{
    float depth;
    float ahead;
    uint kind;
};

bool Shown(int2 at, Spot spot, out float3 colour, out uint note)
{
    colour = 0.0;
    note = 0;
    if (any(uint2(at) >= uint2(PASS(0x30), PASS(0x34))))
        return false;
    float was = pastDepthTex.Load(int3(at, 0)).x;
    float gap = abs(was) - spot.depth;
    uint said = pastNoteTex.Load(int3(at, 0)).x;
    if (or(((said >> 13) & 7) != spot.kind, APART * max(0.00001, spot.depth) <= min(abs(gap), abs(gap + spot.ahead))))
        return false;
    colour = pastColourTex.Load(int3(at, 0)).xyz;
    note = was < 0.0 ? 7 << 10 : said & 0x1fff;
    return any(0.0 < colour);
}

uint Packed(float3 c)
{
    float3 v = min(max(c, 0.0), 65408.0);
    float top = max(max(max(asfloat(0x37800000), v.x), v.y), v.z);
    uint scale = (asuint(top) + 0x07804000) & 0x7f800000;
    uint3 bits = asuint(asfloat(scale) + v);
    return ((bits.z << 18) | ((scale << 4) + 0x10000000)) | (bits.y << 9) | (bits.x & 0x1ff);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID, uint index : SV_GroupIndex)
{
    uint2 pixel = id.xy;
    float2 whole = float2(PASS(0x30), PASS(0x34));
    float2 uv = float2(PASS(0x38), PASS(0x3c)) * (float2(pixel) + 0.5);
    uint flags = all(pixel < uint2(whole)) ? flagTex.Load(int3(pixel, 0)).y : 0;
    bool ok = and(flags != 0, (flags & 4) == 0);

    float4 eye0 = asfloat(eyeBuf.Load4(EYE(0x8)));
    float4 eye1 = asfloat(eyeBuf.Load4(EYE(0x18)));
    float3 eye2 = asfloat(eyeBuf.Load3(EYE(0x28)));
    float2 eye3 = asfloat(eyeBuf.Load2(EYE(0x4c)));
    float2 screen = float2(mad(uv.x, 2.0, -1.0), mad(1.0 - uv.y, 2.0, -1.0));
    float3 dir;
    dir.x = mad(eye0.z, screen.x, mad(screen.y, eye0.w, eye1.x));
    dir.y = mad(eye1.y, screen.x, mad(screen.y, eye1.z, eye1.w));
    dir.z = mad(eye2.x, screen.x, mad(screen.y, eye2.y, eye2.z));
    float depth = eye0.x * (1.0 / ((eye0.y + 1.0) - depthTex.Load(int3(pixel, 0)).x));
    float3 place = dir * depth;
    float3 n = Open(normalTex.Load(int3(pixel, 0)).xyz);
    n *= Per(n);
    places[index] = float4(place, ok ? 1.0 : 0.0);
    facings[index] = n;
    GroupMemoryBarrierWithGroupSync();
    if (!ok)
        return;

    float bend = 0.0;
    float beside = 0.0;
    [unroll] for (uint k = 1; k < 4; k++) {
        uint next = index ^ ((k & 1) | (k >> 1) << 3);
        bend += Length(facings[next] - n) * Short(places[next].xyz - place);
        beside += places[next].w;
    }
    bend = 3.0 == beside ? bend / 3.0 : 0.0;

    float2 from = mad(eye3, moveTex.Load(int3(pixel, 0)).xy, uv);
    float2 small = float2(PASS(0x0), PASS(0x4));
    float4 hit = hitTex.Load(int3(int2(clamp(small * from, 0.0, small - 1.0)), 0));
    float dist = abs(hit.x);
    float3 h = hit.yzw;
    float3 view = dir * Per(dir);
    float3 mirror = view - 2.0 * dot(view, n) * n;
    float3 spot = (place - h) + mad(mirror, dist, float3(PASS(0x1e0), PASS(0x1e4), PASS(0x1e8)));
    float closer = 1.0 / mad(2.0 * bend, dist * dot(mirror, n), 1.0);
    float3 image = place + closer * dist * view - (h - 2.0 * dot(h, n) * n);
    int2 cells[3] = { Seen(image), int2(round(mad(from, whole, -0.5))), Seen(dir * (dist + depth)) };

    Spot of;
    of.depth = depth;
    of.ahead = PASS(0x304) - mad(PAST(0xa8), h.z, mad(PAST(0xa0), h.x, PAST(0xa4) * h.y));
    of.kind = classTex.Load(int3(pixel, 0)).y & 7;

    float3 miss;
    [unroll] for (uint c = 0; c < 3; c++)
        miss[c] = all(uint2(cells[c]) < uint2(whole)) ? Look(cells[c], spot).miss : FAR;
    float3 colour = 0.0;
    uint note = 0;
    bool shown = false;
    [loop] for (uint turn = 0; and(turn < 3, !shown); turn++) {
        uint best = miss.x <= miss.y ? (miss.x <= miss.z ? 0 : 2) : (miss.y <= miss.z ? 1 : 2);
        shown = Shown(cells[best], of, colour, note);
        miss = select(uint3(0, 1, 2) == best, asfloat(0x7f800000), miss);
    }
    if (!shown) {
        int2 near = clamp(cells[1], 0, int2(whole) - 1);
        float4 sum = 0.0;
        note = 0;
        [loop] for (uint ring = 0; and(ring < RINGS, sum.w == 0.0); ring++) {
            [loop] for (uint b = 0; b < BESIDE; b++) {
                float3 one;
                uint said;
                if (Shown(near + (Beside[b] << ring), of, one, said)) {
                    sum += float4(one, 1.0);
                    note = max(note, said & 127);
                }
            }
        }
        colour = 0.0 < sum.w ? sum.xyz / sum.w : pastColourTex.Load(int3(near, 0)).xyz;
        note = 1 << 10 | max(note, 51);
    }

    colour *= asfloat(lightBuf.Load(Nudge(0) + 4)) * asfloat(wasLightBuf.Load(Nudge(2)));
    if (asuint(PASS(0x2a0)) != 0) {
#if TABLED
        RWTexture2D<uint4> packedOut = ResourceDescriptorHeap[Listed(PACKED)];
#endif
        packedOut[pixel] = Packed(colour);
    } else {
#if TABLED
        RWTexture2D<float4> plainOut = ResourceDescriptorHeap[Listed(PLAIN)];
#endif
        plainOut[pixel] = float4(colour, 0.0);
    }
    noteOut[pixel] = of.kind << 13 | note;
}
