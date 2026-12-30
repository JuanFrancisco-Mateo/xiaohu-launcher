// The fog of a frame that rests (`render/fog_rest.rs`): the picture of the fog and the two volumes behind it, kept in one frame and carried over to where
// everything is in the next.
//
// The title marches rays through its fog for a part of the points in each frame, and puts them together with the frames before into two pictures (how much
// is seen through the fog, and its light), once as far as the scene and once as far as the nearest glass; and it fills two volumes of cells with the same for
// whatever is seen through. Of a frame that is made, KEEPS, KEEPS_VEIL and KEEPS_GLOW put all of that aside, with the camera it was made for. In a frame at
// rest CARRIES, CARRIES_VEIL and CARRIES_GLOW write it anew into the title's own pictures and volumes, looked up where each point and each cell was.
//
// Taken over from the Coroq contributors (InternalEXE/coroq 1.6.0, `host/middle/fog_common.hlsl` and `fog.hlsl`), copyright (C) 2026 the Coroq contributors,
// GPL-3.0-or-later; changed on 30 December 2026: the bindings, and only what a rest needs.
//
// Made six times, `<PART>` in small letters in the file's name: fog_rest_<part>.dxil
// dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug -D<PART>, with PART one of KEEPS, CARRIES, KEEPS_VEIL, CARRIES_VEIL, KEEPS_GLOW, CARRIES_GLOW
static float4 seen[3];
static float4 gaze[3];

cbuffer Each : register(b0)
{
    // Of the picture, and (for CARRIES) of the volume.
    uint2 size;
    uint2 wide;
    uint deep;
    // How many bytes behind the address each of the four buffers begins.
    uint eye_at;
    uint grid_at;
    uint scales_at;
    uint view_at;
};
ByteAddressBuffer eye : register(t0, space1);
ByteAddressBuffer grid : register(t1, space1);
ByteAddressBuffer scales : register(t2, space1);
ByteAddressBuffer view : register(t3, space1);
RWByteAddressBuffer kept : register(u0, space1);
RWByteAddressBuffer kept_of_the_volume : register(u1, space1);

static const uint CELLS = 0x1d0;
static const uint SLICE_OF_A_DISTANCE = 0x258;
static const uint DISTANCE_OF_A_SLICE = 0x404;
static const uint FARTHEST = 0x4b4;

struct Lens
{
    float4 b;
    float4 c;
    float d;
};

Lens looks()
{
    Lens of;
    of.b = asfloat(eye.Load4(eye_at + 16));
    of.c = asfloat(eye.Load4(eye_at + 32));
    of.d = asfloat(eye.Load(eye_at + 48));
    return of;
}

float3 ray_through(Lens of, float2 at)
{
    at = float2(2.0 * at.x - 1.0, 1.0 - 2.0 * at.y);
    float4 b = of.b;
    float4 c = of.c;
    return float3(b.x * at.x + b.y * at.y + b.z, b.w * at.x + c.x * at.y + c.y, c.z * at.x + c.w * at.y + of.d);
}

float3 in_the_title_s(Lens of, float2 at, float far, float moved)
{
    float4 spot = float4(far * ray_through(of, at), moved);
    float deep = dot(seen[2], spot);
    float2 on = float2(dot(seen[0], spot), dot(seen[1], spot)) / max(deep, 1e-3);
    return float3(deep > 1e-3 ? clamp(on, -1.0, 2.0) : at, deep);
}

float2 cells_of(uint at, float2 most)
{
    float2 cells = asfloat(grid.Load2(grid_at + at));
    return all(cells >= 1.0) && all(cells <= most) ? cells : most;
}

static const uint LOOKS = 0;
static const uint MORE = 36;

void keeps_the_looks(uint at)
{
    Lens of = looks();
    kept.Store4(at + LOOKS, asuint(of.b));
    kept.Store4(at + LOOKS + 16, asuint(of.c));
    kept.Store(at + LOOKS + 32, asuint(of.d));
}

void looks_back(uint at, float3 moved)
{
    float4 b = asfloat(kept.Load4(at + LOOKS));
    float4 c = asfloat(kept.Load4(at + LOOKS + 16));
    float d = asfloat(kept.Load(at + LOOKS + 32));
    float3 across = float3(b.x, b.w, c.z);
    float3 up = float3(b.y, c.x, c.w);
    float3 ahead = float3(b.z, c.y, d);
    float3 row = cross(up, ahead);
    float one = dot(across, row);
    float per = 1.0 / (abs(one) > 1e-12 ? one : 1e-12);
    float3 x = per * row;
    float3 y = per * cross(ahead, across);
    float3 z = per * cross(across, up);
    float3 rows[3] = { 0.5 * (x + z), 0.5 * (z - y), z };
    [unroll] for (uint n = 0; n < 3; ++n) {
        seen[n] = float4(rows[n], dot(rows[n], moved));
        gaze[n] = float4(2.0 * across[n], -2.0 * up[n], ahead[n] - across[n] + up[n], moved[n]);
    }
}

#if defined(KEEPS) || defined(CARRIES)

static const uint POINTS = 0x1b8;

static const uint FAR = 0;
static const uint GLASS = 1;
static const uint FIRST = 2;

uint place(uint of, uint2 at)
{
    return 4 * (of * size.x * size.y + at.y * size.x + at.x);
}

float as_long(Lens of, float2 at, float far)
{
    float3 spot = far * ray_through(of, at);
    float3 moved = float3(gaze[0].w, gaze[1].w, gaze[2].w);
    return length(spot) / max(length(spot + moved), 1e-3);
}

float long_ago(Lens of, float2 at, float far)
{
    float3 spot = far * ray_through(of, at);
    float3 moved = float3(gaze[0].w, gaze[1].w, gaze[2].w);
    return max(length(spot + moved), 1e-3);
}

float as_far_on(float2 on, float reach)
{
    float3 way = float3(on, 1.0);
    return reach / length(float3(dot(gaze[0].xyz, way), dot(gaze[1].xyz, way), dot(gaze[2].xyz, way)));
}

uint bits_of(float4 veil)
{
    uint4 each = uint4(veil * float4(1023.0, 1023.0, 1023.0, 3.0) + 0.5);
    return each.x | each.y << 10 | each.z << 20 | each.w << 30;
}

Texture2D<float> far_from : register(t0);
Texture2D<float> glass_from : register(t1);
RWTexture2D<unorm float4> veil_since : register(u0);
RWTexture2D<uint> light_since : register(u1);
RWTexture2D<unorm float4> veil : register(u2);
RWTexture2D<uint> light : register(u3);
RWTexture2D<unorm float4> veil_to_glass : register(u4);
RWTexture2D<uint> light_to_glass : register(u5);

static float2 points_then;
static float brighter = 1.0;

static const float APART = 0.15;
static const float WELL_APART = 0.6;
static const float SKY = 1e5;
static const uint RINGS = 5;
static const int FARTHEST_OFF = 512;
static const uint LIMIT = 56;
static const float FAINTEST = 0.5 / 1023.0;
static float apart = APART;

float alike(float far, float wanted)
{
    bool same = (far >= SKY && wanted >= SKY) || (far <= 0.0 && wanted <= 0.0);
    return same ? 1.0 : wanted > 0.0 ? saturate(2.0 - 2.0 * abs(far - wanted) / (apart * wanted)) : 0.0;
}

bool is_alike(int2 at, uint guide, float wanted, float2 most)
{
    bool there = all(at >= 0) && all(float2(at) < most);
    return there && alike(asfloat(kept.Load(place(guide, at))), wanted) > 0.0;
}

int first_alike(int2 from, int2 way, uint guide, float wanted, float2 most)
{
    int before = 0;
    int off = 1;
    [loop] while (off <= FARTHEST_OFF && !is_alike(from + off * way, guide, wanted, most)) {
        before = off;
        off *= 2;
    }
    [loop] for (uint turn = 0; turn < 5 && off <= FARTHEST_OFF && before + 1 < off; ++turn) {
        int half_way = (before + off) >> 1;
        if (is_alike(from + half_way * way, guide, wanted, most))
            off = half_way;
        else
            before = half_way;
    }
    return off <= FARTHEST_OFF ? off : 0;
}

struct Next
{
    int2 at;
    float far;
};

float apart_by(float far, float wanted)
{
    return max(far, wanted) / min(far, wanted);
}

void looks_beside(inout Next next, int2 from, int2 way, float wanted, float2 most)
{
    [loop] for (int off = 1; off <= FARTHEST_OFF; off *= 2) {
        int2 at = from + off * way;
        float far = all(at >= 0) && all(float2(at) < most) ? asfloat(kept.Load(place(FAR, at))) : 0.0;
        if (far > 0.0 && apart_by(far, wanted) < apart_by(next.far, wanted)) {
            next.at = at;
            next.far = far;
        }
    }
}

#if defined(CARRIES)

struct Volume
{
    float2 cells;
    float farthest;
    float2 into;
    uint each;
};

Volume as_it_was_kept()
{
    Volume of;
    uint at = 8 * wide.x * wide.y * deep + MORE;
    of.cells = clamp(asfloat(kept_of_the_volume.Load2(at)), 1.0, float2(wide));
    of.farthest = asfloat(kept_of_the_volume.Load(at + 8));
    of.into = asfloat(kept_of_the_volume.Load2(at + 12));
    of.each = 4;
    return of;
}

float4 veil_on_the_way(Volume of, float2 on, float far)
{
    uint3 last = uint3(wide, deep) - 1;
    float slice = of.into.y * log2(saturate(far / of.farthest) * of.into.x + 1.0) * deep;
    float3 cell = clamp(float3(on * of.cells, slice) - 0.5, 0.0, float3(of.cells, deep) - 1.0);
    uint3 first = uint3(cell);
    float3 part = cell - first;
    float4 sum = 0.0;
    [unroll] for (uint n = 0; n < 8; ++n) {
        uint3 beside = uint3(n & 1, n >> 1 & 1, n >> 2);
        uint3 at = min(first + beside, last);
        float3 share = select(beside != 0, part, 1.0 - part);
        uint bits = kept_of_the_volume.Load(of.each * ((at.z * wide.y + at.y) * wide.x + at.x));
        if (bits >> 30 != 0)
            sum += share.x * share.y * share.z * float4(bits & 1023, bits >> 10 & 1023, bits >> 20 & 1023, 1023.0);
    }
    return sum.w > 0.01 ? float4(sum.xyz / sum.w, 1.0) : 0.0;
}

float3 left_as_far(float3 whole, float2 on, float far, float reach)
{
    float3 by_the_whole = pow(whole, far / reach);
    if (deep == 0)
        return by_the_whole;
    Volume of = as_it_was_kept();
    float end = min(far, of.farthest);
    float4 seen_there = veil_on_the_way(of, on, end);
    if (seen_there.w <= 0.0)
        return by_the_whole;
    float3 there = max(seen_there.xyz, FAINTEST);
    float3 goes_on = pow(there, far / end);
    return far > end && reach > far ? min(goes_on, there * pow(whole / there, (far - end) / (reach - end))) : goes_on;
}

void goes_only_as_far(inout float3 veil, inout float3 light, float2 on, float span, float reach)
{
    float far = as_far_on(on, span);
    float3 whole = max(veil / 1023.0, FAINTEST);
    float3 left = left_as_far(whole, on, far, reach);
    light *= select(whole < 0.999, (1.0 - left) / max(1.0 - whole, 0.001), (far / reach).xxx);
    veil = 1023.0 * left;
}

#endif

static const uint BRIGHTENED_BY = 4;
static const uint AWAY_FROM_IT = 0xc0;

uint after_the_points()
{
    return 32 * size.x * size.y;
}

void keeps_the_rest()
{
    uint at = after_the_points();
    keeps_the_looks(at);
    kept.Store2(at + MORE, asuint(cells_of(POINTS, size)));
    kept.Store(at + MORE + 8, scales.Load(scales_at + BRIGHTENED_BY));
    kept.Store3(at + MORE + 12, view.Load3(view_at + AWAY_FROM_IT));
}

void goes_back(float2 points)
{
    uint at = after_the_points();
    looks_back(at, asfloat(kept.Load3(at + MORE + 12)) - asfloat(view.Load3(view_at + AWAY_FROM_IT)));
    points_then = clamp(asfloat(kept.Load2(at + MORE)), 1.0, float2(size));
    float then = asfloat(kept.Load(at + MORE + 8));
    float now = asfloat(scales.Load(scales_at + BRIGHTENED_BY));
    brighter = then > 0.0 && now > 0.0 ? clamp(now / then, 0.25, 4.0) : 1.0;
}

#endif

#if defined(KEEPS) || defined(CARRIES)

#if defined(KEEPS)

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 at = id.xy;
    if (any(at >= size))
        return;
    if (all(at == 0))
        keeps_the_rest();
    kept.Store(place(FAR, at), asuint(far_from[at]));
    kept.Store(place(GLASS, at), asuint(glass_from[at]));
    kept.Store(place(FIRST, at), bits_of(veil_since[at]));
    kept.Store(place(FIRST + 1, at), light_since[at]);
    kept.Store(place(FIRST + 2, at), bits_of(veil[at]));
    kept.Store(place(FIRST + 3, at), light[at]);
    kept.Store(place(FIRST + 4, at), bits_of(veil_to_glass[at]));
    kept.Store(place(FIRST + 5, at), light_to_glass[at]);
}

#else

static const int2 AROUND[8] = { int2(1, 0), int2(-1, 0), int2(0, 1), int2(0, -1), int2(1, 1), int2(-1, -1), int2(1, -1), int2(-1, 1) };

static float2 points;

struct Sum
{
    float3 veil[2];
    float3 light[2];
    float weight;
    float most;
    float nearer;
    uint heaviest;
    bool covered;
};

float3 unpacked(uint light)
{
    return float3(light & 511, light >> 9 & 511, light >> 18 & 511) * asfloat(((light >> 27) + 103) << 23);
}

uint packed(float3 light)
{
    light = clamp(light, 0.0, 65408.0);
    float top = max(max(max(asfloat(0x37800000), light.x), light.y), light.z);
    uint scale = (asuint(top) + 0x07804000) & 0x7f800000;
    uint3 bits = asuint(asfloat(scale) + light);
    return bits.z << 18 | ((scale << 4) + 0x10000000) | bits.y << 9 | (bits.x & 511);
}

struct Wanted
{
    float far;
    uint guide;
    uint pair;
    uint pairs;
};

void takes(inout Sum sum, int2 at, float weight, Wanted of)
{
    uint pair = of.pair;
    for (uint n = 0; n < of.pairs; ++n) {
        uint veil = kept.Load(place(FIRST + 2 * (pair + n), at));
        sum.veil[n] += weight * float3(veil & 1023, veil >> 10 & 1023, veil >> 20 & 1023);
        sum.light[n] += weight * unpacked(kept.Load(place(FIRST + 2 * (pair + n) + 1, at)));
    }
    sum.weight += weight;
    if (weight > sum.most) {
        sum.most = weight;
        sum.heaviest = at.x | at.y << 16;
    }
}

void adds(inout Sum sum, int2 at, float weight, Wanted of)
{
    if (weight <= 0.0 || any(at < 0) || any(float2(at) >= points_then))
        return;
    float far = asfloat(kept.Load(place(of.guide, at)));
    weight *= alike(far, of.far);
    if (weight > 0.0)
        takes(sum, at, weight, of);
}

void reaches(inout Sum sum, int2 nearest, Wanted of)
{
    [loop] for (uint look = 0; look < 2 && sum.weight <= 0.0; ++look) {
        apart = look == 0 ? APART : WELL_APART;
        [loop] for (uint n = 0; n < 8; ++n) {
            int off = first_alike(nearest, AROUND[n], of.guide, of.far, points_then);
            if (off > 0)
                adds(sum, nearest + off * AROUND[n], 1.0 / float(off * off * dot(AROUND[n], AROUND[n])), of);
        }
    }
    apart = APART;
}

void takes_the_next(inout Sum sum, float2 cell, float span, Wanted of)
{
    float limit = asfloat(eye.Load(eye_at + LIMIT));
    int2 nearest = int2(cell + 0.5);
    Next next = { nearest, asfloat(kept.Load(place(of.guide, nearest))) };
    bool shorter = of.guide == FAR && of.far > 0.0 && of.far < min(next.far, limit);
    [loop] for (uint n = 0; n < 8 && shorter; ++n)
        looks_beside(next, nearest, AROUND[n], of.far, points_then);
    takes(sum, next.at, 1.0, of);
    if (shorter) {
        goes_only_as_far(sum.veil[0], sum.light[0], (cell + 0.5) / points_then, span, min(next.far, limit));
        sum.veil[1] = sum.veil[0];
        sum.light[1] = sum.light[0];
    }
}

Sum gathered(uint2 pixel, float far, Wanted of)
{
    Sum sum = (Sum)0;
    float2 at = (float2(pixel) + 0.5) / points;
    float3 from = in_the_title_s(looks(), at, far, 1.0);
    of.far = of.far > 0.0 ? max(from.z, 1e-3) : 0.0;
    float2 cell = clamp(from.xy * points_then - 0.5, 0.0, points_then - 1.0);
    int2 first = int2(cell);
    float2 part = cell - first;
    adds(sum, first, (1.0 - part.x) * (1.0 - part.y), of);
    adds(sum, first + int2(1, 0), part.x * (1.0 - part.y), of);
    adds(sum, first + int2(0, 1), (1.0 - part.x) * part.y, of);
    adds(sum, first + int2(1, 1), part.x * part.y, of);
    sum.covered = sum.weight >= 0.01;
    int2 nearest = int2(cell + 0.5);
    [loop] for (uint ring = 0; ring < RINGS && sum.weight < 0.01; ++ring) {
        [loop] for (uint n = 0; n < 8; ++n)
            adds(sum, nearest + (AROUND[n] << ring), 1.0, of);
    }
    reaches(sum, nearest, of);
    if (sum.weight <= 0.0)
        takes_the_next(sum, cell, long_ago(looks(), at, far), of);
    sum.nearer = as_long(looks(), at, far);
    return sum;
}

float4 veil_of(Sum sum, uint n, uint pair)
{
    uint heaviest = kept.Load(place(FIRST + 2 * (pair + n), uint2(sum.heaviest & 0xffff, sum.heaviest >> 16)));
    float3 veil = pow(saturate(sum.veil[n] / (1023.0 * sum.weight)), sum.nearer);
    return float4(floor(1023.0 * veil + 0.5) / 1023.0, sum.covered ? (heaviest >> 30) / 3.0 : 0.0);
}

uint light_of(Sum sum, uint n)
{
    return packed(brighter * sum.light[n] * sum.nearer / sum.weight);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 pixel = id.xy;
    points = cells_of(POINTS, size);
    if (any(float2(pixel) >= points))
        return;
    goes_back(points);
    float far = far_from[pixel];
    Wanted of = { far, FAR, 0, 2 };
    Sum sum = gathered(pixel, far, of);
    veil_since[pixel] = veil_of(sum, 0, 0);
    light_since[pixel] = light_of(sum, 0);
    veil[pixel] = veil_of(sum, 1, 0);
    light[pixel] = light_of(sum, 1);
    float glass = glass_from[pixel];
    Wanted to_glass = { glass, GLASS, 2, 1 };
    sum = gathered(pixel, glass > 0.0 ? glass : far, to_glass);
    veil_to_glass[pixel] = veil_of(sum, 0, 2);
    light_to_glass[pixel] = light_of(sum, 0);
}

#endif

#else

static uint3 whole;

uint place(uint3 at)
{
    return 4 * ((at.z * whole.y + at.y) * whole.x + at.x);
}

bool filled(uint3 at)
{
    return kept.Load(place(at)) >> 30 != 0;
}

struct Slices
{
    float2 cells;
    float farthest;
    float2 into;
};

Slices sliced()
{
    Slices of;
    of.cells = cells_of(CELLS, whole.xy);
    of.farthest = asfloat(grid.Load(grid_at + FARTHEST));
    of.into = asfloat(grid.Load2(grid_at + SLICE_OF_A_DISTANCE));
    return of;
}

uint after_the_cells()
{
    return 8 * whole.x * whole.y * whole.z;
}

void keeps_the_rest()
{
    uint at = after_the_cells();
    Slices of = sliced();
    keeps_the_looks(at);
    kept.Store2(at + MORE, asuint(of.cells));
    kept.Store3(at + MORE + 8, asuint(float3(of.farthest, of.into)));
}

Slices goes_back(Slices now)
{
    uint at = after_the_cells();
    float3 distances = asfloat(kept.Load3(at + MORE + 8));
    looks_back(at, 0.0);
    now.cells = clamp(asfloat(kept.Load2(at + MORE)), 1.0, float2(whole.xy));
    now.farthest = distances.x;
    now.into = distances.yz;
    return now;
}

#if defined(KEEPS_VEIL) || defined(CARRIES_VEIL)

typedef float4 Texel;
RWTexture3D<unorm float4> volume : register(u0);

uint bits_at(uint3 at)
{
    return place(at);
}

uint bits_of(Texel of)
{
    uint4 each = uint4(of * float4(1023.0, 1023.0, 1023.0, 3.0) + 0.5);
    return each.x | each.y << 10 | each.z << 20 | each.w << 30;
}

Texel value_of(uint bits)
{
    return float4(bits & 1023, bits >> 10 & 1023, bits >> 20 & 1023, bits >> 30) / float4(1023.0, 1023.0, 1023.0, 3.0);
}

Texel rounded(Texel of, bool found)
{
    of.a = found;
    return value_of(bits_of(of));
}

#else

typedef float3 Texel;
RWTexture3D<float3> volume : register(u0);

uint bits_at(uint3 at)
{
    return place(uint3(at.xy, at.z + whole.z));
}

uint bits_of(Texel of)
{
    uint3 each = f32tof16(of);
    return (each.x >> 4 & 0x7ff) | (each.y >> 4 & 0x7ff) << 11 | (each.z >> 5 & 0x3ff) << 22;
}

Texel value_of(uint bits)
{
    return f16tof32(uint3((bits & 0x7ff) << 4, (bits >> 11 & 0x7ff) << 4, bits >> 22 << 5));
}

Texel rounded(Texel of, bool found)
{
    uint3 each = f32tof16(clamp(of, 0.0, 64000.0)) + uint3(8, 8, 16);
    return f16tof32(uint3(each.xy & 0x7ff0, each.z & 0x7fe0));
}

#endif

#if defined(KEEPS_VEIL) || defined(KEEPS_GLOW)

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    volume.GetDimensions(whole.x, whole.y, whole.z);
    if (all(id == 0))
        keeps_the_rest();
    if (all(id < whole))
        kept.Store(bits_at(id), bits_of(volume[id]));
}

#else

uint3 last_filled(uint3 at)
{
    uint low = 0;
    uint high = at.z;
    [loop] for (uint turn = 0; turn < 8 && low + 1 < high; ++turn) {
        uint half_way = (low + high) >> 1;
        if (filled(uint3(at.xy, half_way)))
            low = half_way;
        else
            high = half_way;
    }
    return uint3(at.xy, low);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    volume.GetDimensions(whole.x, whole.y, whole.z);
    if (any(id >= whole))
        return;
    Slices now = sliced();
    Slices then = goes_back(now);
    float2 out_of = asfloat(grid.Load2(grid_at + DISTANCE_OF_A_SLICE));
    float far = now.farthest * out_of.y * (exp2((id.z + 0.5) / whole.z * out_of.x) - 1.0);
    float3 from = in_the_title_s(looks(), (float2(id.xy) + 0.5) / now.cells, far, 0.0);
    float slice = then.into.y * log2(saturate(from.z / then.farthest) * then.into.x + 1.0) * whole.z;
    float3 cell = clamp(float3(from.xy * then.cells, slice) - 0.5, 0.0, float3(then.cells, whole.z) - 1.0);
    uint3 first = uint3(cell);
    float3 part = cell - first;
    Texel sum = 0.0;
    float weight = 0.0;
    [unroll] for (uint n = 0; n < 8; ++n) {
        uint3 on = uint3(n & 1, n >> 1 & 1, n >> 2);
        uint3 at = min(first + on, whole - 1);
        float3 each = select(on != 0, part, 1.0 - part);
        float of_it = filled(at) ? each.x * each.y * each.z : 0.0;
        sum += of_it * value_of(kept.Load(bits_at(at)));
        weight += of_it;
    }
    if (weight < 0.01) {
        sum = value_of(kept.Load(bits_at(last_filled(uint3(cell + 0.5)))));
        volume[id] = rounded(sum, false);
        return;
    }
    volume[id] = rounded(sum / weight, weight > 0.5);
}

#endif

#endif
