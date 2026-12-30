// 34fb51b8a0312e82, compute, for a frame in which the rays of the light around rest: nothing new was gathered, so the light, the coat's light and the gloss
// of the frame before are shown where they are now. The count of frames a point has been lit for stays as it was: a rest is no frame of its own.
//
// It runs in the place of the title's program (`render/gather_rest.rs`), with the root signature the pack made for that: the registers are the ones
// `native/shaders/replace/34fb51b8a0312e82.compute.tabled` names, as that program has them with XIAOHU_NATIVE_PACK_TABLES. Of three outputs only one or two
// are there in a frame, so those are taken from the heap, by table 1's list.
//
// A point is looked for where it was, among four neighbours that have its depth, its normal and its kind. If none has, the light comes from up to eight places
// around, farther and farther off, that do; else from the nearest one, whatever it is.
//
// Taken over from the Coroq contributors (InternalEXE/coroq 1.6.0, `shaders/by-hand/34fb51b8a0312e82.compute.hlsl`, the part for RESTED), copyright (C) 2026
// the Coroq contributors, GPL-3.0-or-later; changed on 30 December 2026: the bindings, and only what a rest needs.
//
// Made with: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug

cbuffer UserData : register(b0, space0) { uint4 ud[2]; };
cbuffer Main : register(b128, space1) { uint4 cbMain[33]; };
cbuffer Tonemap : register(b129, space1) { uint4 cbTonemap[43]; };
cbuffer Tile : register(b130, space1) { uint4 cbTile[158]; };
cbuffer PrevVP : register(b131, space1) { uint4 cbPrevVP[30]; };

ByteAddressBuffer viewBuf : register(t128, space1);
ByteAddressBuffer pastExposureBuf : register(t129, space1);
ByteAddressBuffer exposureBuf : register(t130, space1);
ByteAddressBuffer tables : register(t252, space1);

Texture2D<float4> pastCoatTex : register(t0, space2);
Texture2D<float4> pastLightTex : register(t1, space2);
Texture2D<float4> pastGlossTex : register(t2, space2);
Texture2D<float4> pastNormalTex : register(t5, space2);
Texture2D<uint4> holeTex : register(t6, space2);
Texture2D<uint4> kindTex : register(t7, space2);
Texture2D<float4> motionTex : register(t8, space2);
Texture2D<float4> depthTex : register(t9, space2);
Texture2D<float4> pastDepthTex : register(t10, space2);
Texture2D<float4> normalTex : register(t11, space2);
Texture2D<float4> pastNoteTex : register(t13, space2);
Texture2D<uint4> markTex : register(t15, space2);
Texture2D<uint4> pastDistanceTex : register(t16, space2);

RWTexture2D<float4> glossPackedOut : register(u0, space2);
RWTexture2D<float4> glossOut : register(u1, space2);
RWTexture2D<float4> depthOut : register(u2, space2);
RWTexture2D<float4> normalOut : register(u3, space2);
RWTexture2D<float4> noteOut : register(u4, space2);
RWTexture2D<float4> coatPackedOut : register(u5, space2);
RWTexture2D<float4> coatKeptOut : register(u6, space2);
RWTexture2D<float4> coatOut : register(u7, space2);

SamplerState nearSamp : register(s0, space0);
SamplerState softSamp : register(s1, space0);

// Writes one of the outputs that are not always there, by the place of its entry in table 1 (in bits).
void Puts(uint entry, uint2 pixel, float4 value)
{
    RWTexture2D<float4> to = ResourceDescriptorHeap[tables.Load(((ud[1].y + entry) >> 5u) << 2u) & 0x0fffffffu];
    to[pixel] = value;
}
#define LIGHT 704u
#define LIGHT_PACKED 736u
#define DISTANCE 832u

#define NOTHING float4(0.0, 0.0, 0.0, 0.0)

uint Nudge(uint i) { return ((ud[1].z >> (i << 1)) & 3) << 2; }

#define VIEW(o) (Nudge(0) + (o))
#define PAST_EXPOSURE(o) (Nudge(1) + (o))
#define EXPOSURE(o) (Nudge(2) + (o))

float4 Gather(uint row) { return asfloat(cbMain[row]); }
float4 Past(uint row) { return asfloat(cbPrevVP[row]); }

struct Eye
{
    float4 a;
    float4 b;
    float3 c;
};

struct Four
{
    float4 r;
    float4 g;
    float4 b;
};

float3 Ray(Eye e, float x, float y)
{
    return float3(mad(e.a.z, x, mad(e.a.w, y, e.b.x)), mad(e.b.y, x, mad(e.b.z, y, e.b.w)), mad(e.c.x, x, mad(y, e.c.y, e.c.z)));
}

float3 Unfold(uint bits)
{
    float x = mad(0.000488400517, float(bits & 4095), -1.0);
    float y = mad(0.000488400517, float((bits >> 12) & 4095), -1.0);
    float z = (1.0 - abs(x)) - abs(y);
    float t = saturate(-z);
    y = (y >= 0.0 ? -t : t) + y;
    x = (x >= 0.0 ? -t : t) + x;
    float k = rsqrt(mad(z, z, mad(x, x, y * y)));
    return float3(x * k, y * k, k * z);
}

float3 Direction(float4 texel)
{
    return Unfold((uint(255.0 * texel.y) << 8 | uint(255.0 * texel.x)) | uint(255.0 * texel.z) << 16);
}

Four Around(Texture2D<float4> from, float2 corner)
{
    Four f;
    f.r = from.GatherRed(softSamp, corner);
    f.g = from.GatherGreen(softSamp, corner);
    f.b = from.GatherBlue(softSamp, corner);
    return f;
}

float Mix(float4 c, float4 w) { return mad(c.x, w.x, mad(c.y, w.y, mad(c.w, w.w, c.z * w.z))); }

float3 Blend(Four f, float4 w) { return float3(Mix(f.r, w), Mix(f.g, w), Mix(f.b, w)); }

float4 Packed(float3 c)
{
    c = min(max(c, 0.0), 65408.0);
    float e = asfloat(2139095040 & (125845504 + asuint(max(max(max(1.52587891e-05, c.x), c.y), c.z))));
    return asfloat((asuint(e + c.z) << 18 | ((asuint(e) << 4) + 268435456)) | asuint(e + c.y) << 9 | (511 & asuint(e + c.x))).xxxx;
}

#define ALIKE 0.75
#define APART 0.15
#define RINGS 5
#define BESIDE 8

static const int2 Beside[BESIDE] = { int2(2, 0), int2(-2, 0), int2(0, 2), int2(0, -2), int2(2, 2), int2(-2, -2), int2(2, -2), int2(-2, 2) };

struct Spot
{
    float3 n;
    float z;
    uint kind;
};

float3 Turned(float2 texel)
{
    float x = mad(texel.x, 2.0, -1.0);
    float y = mad(texel.y, 2.0, -1.0);
    float z = (1.0 - abs(x)) - abs(y);
    float t = saturate(-z);
    return normalize(float3((x >= 0.0 ? -t : t) + x, (y >= 0.0 ? -t : t) + y, z));
}

bool Alike(int2 at, Spot spot, float2 size)
{
    if (or(any(at < 0), any(at >= int2(size))))
        return false;
    float gap = abs(pastDepthTex.Load(int3(at, 0)).x) - spot.z;
    if (or(gap == -spot.z, APART * spot.z < min(abs(gap), abs(Gather(16).w + gap))))
        return false;
    if (asuint(pastNoteTex.Load(int3(at, 0)).x) >> 6 != spot.kind)
        return false;
    return ALIKE < dot(Turned(pastNormalTex.Load(int3(at, 0)).xy), spot.n);
}

float3 Gleam(int2 at, inout float seen)
{
    float3 gleam = pastGlossTex.Load(int3(at, 0)).xyz;
    seen += any(0.0 < gleam) ? 1.0 : 0.0;
    return gleam;
}

[numthreads(8, 4, 1)]
void main(uint3 group : SV_GroupID, uint3 local : SV_GroupThreadID)
{
    uint2 pixel = uint2((group.x << 3) + local.x, (group.y << 2) + local.y);
    float4 screen = Gather(1);
    float2 at = float2(pixel);
    if (or(screen.y + -1.0 < at.y, screen.x + -1.0 < at.x))
        return;
    float depth = depthTex.Load(int3(pixel, 0)).x;
    uint hole = holeTex.Load(int3(pixel >> 4, 0)).x;
    if (or(depth == 0.0, and(and(cbTile[157].w != 0, cbTile[157].z != 0), hole != 0))) {
        if (cbMain[2].w == 0) {
            Puts(LIGHT, pixel, NOTHING);
            glossOut[pixel] = NOTHING;
        } else {
            Puts(LIGHT_PACKED, pixel, NOTHING);
            glossPackedOut[pixel] = NOTHING;
        }
        depthOut[pixel] = asfloat(viewBuf.Load(VIEW(56))).xxxx;
        normalOut[pixel] = NOTHING;
        return;
    }

    float2 uv = saturate(screen.zw * (0.5 + at));
    uint2 grid;
    motionTex.GetDimensions(grid.x, grid.y);
    float2 motion = motionTex.SampleLevel(nearSamp, uv + 0.001953125 / float2(max(grid, 1)), 0.0).xy;
    Eye eye;
    eye.a = asfloat(viewBuf.Load4(VIEW(8)));
    eye.b = asfloat(viewBuf.Load4(VIEW(24)));
    eye.c = asfloat(viewBuf.Load3(VIEW(40)));
    uint kinds = kindTex.Load(int3(pixel, 0)).y;
    uint marks = markTex.Load(int3(pixel, 0)).y;
    bool held = (kinds & 3) == 1;
    bool lent = held || (kinds & 7) == 2;
    Spot spot;
    spot.n = Direction(normalTex.Load(int3(pixel, 0)));
    spot.z = eye.a.x * (1.0 / ((eye.a.y + 1.0) - depth));
    spot.kind = held ? 1 : lent ? 2 : ((kinds >> 6) & 1) != 0 || (kinds & 7) == 3 ? 3 : 0;

    float2 from = mad(asfloat(viewBuf.Load2(VIEW(76))), motion, uv);
    float2 cell = mad(screen.xy, from, -0.5);
    float2 corner = screen.zw * (1.0 + floor(cell));
    float4 share = 0.0;
    float whole = 0.0;
    float fade = 1.0;
    float count = 0.0;
    uint note = 0;
    if (and(all(0.0 < from), all(from < 1.0))) {
        float4 was = abs(pastDepthTex.GatherRed(nearSamp, corner));
        float4 wasX = pastNormalTex.GatherRed(nearSamp, corner);
        float4 wasY = pastNormalTex.GatherGreen(nearSamp, corner);
        uint4 notes = asuint(pastNoteTex.GatherRed(nearSamp, corner));
        float3 pos = spot.z * Ray(eye, mad(uv.x, 2.0, -1.0), mad(uv.y, -2.0, 1.0));
        float3 clip = Past(29).xyw + mad(Past(28).xyw, pos.z, mad(Past(27).xyw, pos.y, Past(26).xyw * pos.x));
        float2 slip = mad(float2(-0.5, 0.5), clip.xy * (1.0 / clip.z), -0.5 + from);
        float moved = length(slip);
        float swift = saturate(999.999939 * moved);
        float4 edge = Gather(16);
        float slack = Gather(8).w * saturate(250.0 * moved);

        float2 f = min(frac(cell), 0.99999994);
        float2 g = 1.0 - f;
        int2 first = int2(cell);
        int2 last = int2(screen.xy + -1.0);
        bool2 here = first < last;
        bool2 next = first + 1 < last;
        bool4 found = and(was != 0.0, bool4(and(here.x, next.y), and(next.x, next.y), and(next.x, here.y), and(here.x, here.y)));
        float4 gap = was - spot.z;
        float4 off = min(abs(gap), abs(edge.w + gap)) * (1.0 / max(9.99999975e-06, spot.z));
        bool4 good = and(found, (notes >> 6) == spot.kind);
        float alike = 1.0;
        if (0.0 < Gather(8).w) {
            float4 facing;
            [unroll] for (uint k = 0; k < 4; k++)
                facing[k] = dot(Turned(float2(wasX[k], wasY[k])), spot.n);
            good = and(good, !(ALIKE > facing));
            if (lent) {
                float4 near = select(found, saturate(100.0 * ((0.00999999978 - slack) + facing)), 0.0);
                alike = max(max(near.x, near.y), max(near.z, near.w));
            }
        }
        float4 keep = select(good, 1.0 - saturate(off * (0.5 < swift ? edge.z : Gather(7).w)), 0.0);
        float4 part = float4(g.x * f.y, f.y * f.x, g.y * f.x, g.y * g.x) * keep;
        whole = (part.x + part.y) + (part.z + part.w);
        if (0.0 < whole) {
            share = part * (1.0 / whole);
            fade = dot(share, mad(saturate(64.0 * off), -0.5 * swift, 1.0)) * alike;
            count = float(int(0.5 + dot(share, float4(notes & 15))));
            count = min(count, max(1.0, Gather(30).z * (16.0 * fade)));
            float most = max(max(share.x, share.y), max(share.z, share.w));
            note = share.x == most ? notes.x : share.y == most ? notes.y : share.z == most ? notes.z : notes.w;
        }
    }

    float3 light = 0.0;
    float3 coat = 0.0;
    float3 gloss = 0.0;
    if (0.0 < whole) {
        light = Blend(Around(pastLightTex, corner), share);
        if ((marks & 4) != 0)
            coat = Blend(Around(pastCoatTex, corner), share);
        if ((marks & 8) != 0) {
            Four glosses = Around(pastGlossTex, corner);
            float4 w = select(0.0 < (glosses.g + glosses.r) + glosses.b, share, 0.0);
            float gleams = (w.w + w.z) + (w.x + w.y);
            gloss = 0.0 < gleams ? (1.0 / gleams) * Blend(glosses, w) : 0.0;
        }
    } else {
        int2 near = int2(0.5 + clamp(cell, 0.0, screen.xy + -1.0));
        float beside = 0.0;
        float gleams = 0.0;
        [loop] for (uint ring = 0; and(ring < RINGS, beside == 0.0); ring++) {
            [loop] for (uint k = 0; k < BESIDE; k++) {
                int2 there = near + (Beside[k] << ring);
                if (Alike(there, spot, screen.xy)) {
                    beside += 1.0;
                    light += pastLightTex.Load(int3(there, 0)).xyz;
                    coat += pastCoatTex.Load(int3(there, 0)).xyz;
                    gloss += Gleam(there, gleams);
                    note = asuint(pastNoteTex.Load(int3(there, 0)).x);
                }
            }
        }
        if (beside == 0.0) {
            beside = 1.0;
            light = pastLightTex.Load(int3(near, 0)).xyz;
            coat = pastCoatTex.Load(int3(near, 0)).xyz;
            gloss = Gleam(near, gleams);
            note = asuint(pastNoteTex.Load(int3(near, 0)).x);
        }
        light *= 1.0 / beside;
        coat *= 1.0 / beside;
        gloss *= 1.0 / max(1.0, gleams);
    }

    float again = asfloat(exposureBuf.Load(EXPOSURE(4))) * asfloat(pastExposureBuf.Load(PAST_EXPOSURE(0)));
    if (cbMain[2].w == 0)
        Puts(LIGHT, pixel, float4(again * light, 0.0));
    else
        Puts(LIGHT_PACKED, pixel, Packed(again * light));
    if ((marks & 4) != 0) {
        if (cbTonemap[42].x == 0)
            coatOut[pixel] = float4(again * coat, 0.0);
        else
            coatPackedOut[pixel] = Packed(again * coat);
        coatKeptOut[pixel] = float4(again * coat, 0.0);
    }
    if ((marks & 8) == 0)
        gloss = 0.0;
    if (cbTonemap[42].x == 0)
        glossOut[pixel] = float4(again * gloss, 0.0);
    else
        glossPackedOut[pixel] = (marks & 8) != 0 ? Packed(again * gloss) : NOTHING;

    depthOut[pixel] = ((marks & 4) != 0 ? -spot.z : spot.z).xxxx;
    float fold = 1.0 / ((abs(spot.n.y) + abs(spot.n.x)) + abs(spot.n.z));
    float over = saturate(spot.n.z * -fold);
    float2 folded = mad(spot.n.xy, fold, select(spot.n.xy >= 0.0, over, -over));
    normalOut[pixel] = float4(mad(folded, 0.5, 0.5), 0.0, 0.0);
    noteOut[pixel] = asfloat((spot.kind << 6 | (note & 48)) | uint(count)).xxxx;
    if (((pixel.x | pixel.y) & 1) == 0) {
        int2 far = int2(round(0.5 * clamp(cell, 0.0, screen.xy + -1.0)));
        Puts(DISTANCE, (pixel + 1) >> 1, asfloat(pastDistanceTex.Load(int3(far, 0)).x).xxxx);
    }
}
