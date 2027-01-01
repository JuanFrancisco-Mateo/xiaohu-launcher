// What lies over each place, and what the place reflects of the sky then (src/render/cover.rs, `LOCAL_COVER`). By Xiaohu's contributors, GPL-3.0-or-later;
// it takes estimate_shine.hlsl in whole for the light around and the probes' light, whose own programs are made as before.
//
//   dxc -HV 2018 -T cs_6_6 -E <entry> -Fo estimate_cover_<entry>.dxil estimate_cover.hlsl      for sweep, see_through, see_solid, look_up, hold_cover
//
// Without rays the engine gives rough things the sky's light to reflect, whatever is above them. `tell_inside` mends that by one number for the whole picture.
// This asks for each place: blocks of half a metre, 64 metres to a side around the eye, note where the picture has shown something solid. They stay where they
// are in the world, so a roof is still known when one looks at the ground. From each of the 160x90 points twelve ways go up through them: how many come out
// says how much of the sky is open there, and on which side. What was never seen counts as open, which is the picture as it is without this.
#include "estimate_shine.hlsl"

#define RS_COVER "RootConstants(num32BitConstants=6, b0), DescriptorTable(SRV(t0, flags=DESCRIPTORS_VOLATILE|DATA_VOLATILE))," \
                 "DescriptorTable(UAV(u0, flags=DESCRIPTORS_VOLATILE)), UAV(u1), UAV(u2), RootConstants(num32BitConstants=32, b1), UAV(u3)"

// The engine's camera in this frame, and as it was when this ran last: the three axes (right, up, back) and the place, in the world, whose third number is up.
cbuffer Eye : register(b1) {
    // w: how much wider the camera sees than `seen` takes it to (half its height at a distance of one, by `tan_y`).
    float4 right_;
    // w: the share of this frame in what is kept (1: nothing of before counts).
    float4 up_;
    // w: a number that goes round with the frames, 0 to 1.
    float4 back_;
    // w: 0 or 1, which half of the kept points is written in this frame.
    float4 place_;
    // (Of the last, the fourth number of the first alone is used, as above.)
    float4 was_right;
    float4 was_up;
    float4 was_back;
    float4 was_place;
};

// First the columns, SIDE x SIDE of 16 bytes: which one of the world it is, its 64 blocks as bits, and the height (in blocks) of the eye as it was swept.
// Then twice the points, of 16 bytes: how open it is to four sides and above (16 bits each), nothing, and how far away the point was.
RWByteAddressBuffer kept : register(u3);
#define SIDE 128
#define KEPT_POINTS (SIDE * SIDE * 16)
static const float BLOCK = 0.5;
// As far as a place may be for its block to be noted, and from where to where what is found fades out (metres from the eye, along the ground).
static const float REACH = 31.0;
static const float FADES = 22.0;
static const float ENDS = 29.0;
// What a full cover leaves of the sky's light, so that nothing turns black.
static const float FLOOR = 0.08;

int3 block_of(float3 world) { return int3(floor(world / BLOCK)); }
uint slot_of(int2 column) { return (uint(column.y & (SIDE - 1)) * SIDE + uint(column.x & (SIDE - 1))) * 16; }
uint name_of(int2 column) { return (uint(column.x & 0xffff) << 16) | uint(column.y & 0xffff); }
// From the eye's axes to the world's, and what `seen` says with the camera's own angle.
float3 turned(float3 v) { return v.x * right_.xyz + v.y * up_.xyz - v.z * back_.xyz; }
float3 from_eye(float3 c) { return float3(c.xy * right_.w, c.z); }
// Which way the surface at a texel faces, by that angle, from the eye's axes: `facing` with the camera as it is.
float3 front(int2 p, float2 size, float3 c) {
    float3 l = from_eye(seen(p + int2(-1, 0), size)), r = from_eye(seen(p + int2(1, 0), size));
    float3 u = from_eye(seen(p + int2(0, -1), size)), d = from_eye(seen(p + int2(0, 1), size));
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0.0, 0.0, -1e-9));
    return dot(n, c) > 0.0 ? -n : n;
}
float noise_at(uint2 at, float more) { return frac(52.9829189 * frac(dot(float2(at), float2(0.06711056, 0.00583715))) + back_.w + more); }

// The blocks of a column between two heights, both with it, as bits.
uint2 blocks(int low, int high) {
    uint2 bits = 0;
    for (int z = low; z <= min(high, low + 63); z++) {
        uint b = uint(z & 63);
        if (b < 32) bits.x |= 1u << b;
        else bits.y |= 1u << (b - 32);
    }
    return bits;
}

// One thread a column: one that came within reach as the eye moved is empty, and so are the blocks that did, above or below.
[RootSignature(RS_COVER)]
[numthreads(8, 8, 1)]
void sweep(uint3 at : SV_DispatchThreadID) {
    int3 eye = block_of(place_.xyz);
    int2 column = eye.xy + ((int2(at.xy) - eye.xy + SIDE / 2) & (SIDE - 1)) - SIDE / 2;
    uint slot = slot_of(column);
    uint4 has = kept.Load4(slot);
    uint name = name_of(column);
    int was = asint(has.w);
    if (has.x == name && was == eye.z) return;
    // (64 of them, from 32 below the eye to 31 above.)
    if (has.x != name || abs(eye.z - was) >= 64) has.yz = 0;
    else if (eye.z > was) has.yz &= ~blocks(was + 32, eye.z + 31);
    else has.yz &= ~blocks(eye.z - 32, was - 33);
    kept.Store4(slot, uint4(name, has.yz, asuint(eye.z)));
}

// Where a point looks in this frame: one texel of its tile, and another in the next.
int2 texel_of(uint2 at, float2 size) {
    float2 in_tile = float2(noise_at(at, 0.0), noise_at(at.yx + 17, 0.382));
    return int2((float2(at) + in_tile) * size / float2(PX, PY));
}

// One thread a point: what its line of sight goes through is empty. Somebody walked there, or a car drove on.
//
// A line says nothing of the block it is in: it may pass right below a ceiling that lies in the same one. But what is between it and the height of the eye in
// that column is empty: a ceiling there it would have met on its way. So it empties up to three blocks there, and never its own.
[RootSignature(RS_COVER)]
[numthreads(8, 8, 1)]
void see_through(uint3 at : SV_DispatchThreadID) {
    if (at.x >= PX || at.y >= PY) return;
    float2 size = float2(width, height);
    float3 way = turned(from_eye(seen(texel_of(at.xy, size), size)));
    // (As far as the blocks reach, and not the last metre in front of what it meets.)
    float most = min(1.0 - 1.0 / max(length(way), 1.001), REACH / max(length(way.xy), 1e-3));
    int eye = block_of(place_.xyz).z;
    for (uint i = 0; i < 2; i++) {
        float3 p = place_.xyz + way * most * (float(i) + noise_at(at.xy, 0.618 + 0.17 * float(i))) * 0.5;
        int3 b = block_of(p);
        if (b.z == eye || abs(b.z - eye) > 31) continue;
        uint2 bits = b.z > eye ? blocks(max(b.z - 3, eye), b.z - 1) : blocks(b.z + 1, min(b.z + 3, eye));
        uint slot = slot_of(b.xy);
        uint before;
        if (bits.x != 0) kept.InterlockedAnd(slot + 4, ~bits.x, before);
        if (bits.y != 0) kept.InterlockedAnd(slot + 8, ~bits.y, before);
    }
}

// One thread a point, behind that: where it meets something solid, that block is not empty. Solid: it goes on to all four sides. Leaves, wires and bars do
// not, and a tree is no roof.
[RootSignature(RS_COVER)]
[numthreads(8, 8, 1)]
void see_solid(uint3 at : SV_DispatchThreadID) {
    if (at.x >= PX || at.y >= PY) return;
    float2 size = float2(width, height);
    int2 p = texel_of(at.xy, size);
    float3 c = seen(p, size);
    // (Nearer than a metre is whoever plays, or what they hold.)
    if (c.z < 1.0 || c.z > 60.0) return;
    float l = seen(p - int2(2, 0), size).z, r = seen(p + int2(2, 0), size).z;
    float u = seen(p - int2(0, 2), size).z, d = seen(p + int2(0, 2), size).z;
    // (1/z is even across a flat surface however it leans.)
    float even = 2.0 / c.z;
    if (abs(1.0 / l + 1.0 / r - even) > 0.04 * even || abs(1.0 / u + 1.0 / d - even) > 0.04 * even) return;
    float3 way = turned(from_eye(c));
    if (length(way.xy) > REACH) return;
    int3 b = block_of(place_.xyz + way);
    if (abs(b.z - block_of(place_.xyz).z) > 31) return;
    uint bit = uint(b.z & 63);
    uint before;
    kept.InterlockedOr(slot_of(b.xy) + (bit < 32 ? 4 : 8), 1u << (bit & 31), before);
}

bool solid(float3 world) {
    int3 b = block_of(world);
    uint3 has = kept.Load3(slot_of(b.xy));
    uint bit = uint(b.z & 63);
    return has.x == name_of(b.xy) && (((bit < 32 ? has.y : has.z) >> (bit & 31)) & 1) != 0;
}

// 1 where nothing is met that way for some 12 metres, else 0.
float open_to(float3 from, float3 way) {
    float t = 0.25;
    for (uint i = 0; i < 19; i++) {
        if (solid(from + way * t)) return 0.0;
        t += i < 12 ? 0.5 : 0.9;
    }
    return 1.0;
}

struct Open {
    // To the world's +x, -x, +y and -y, and up.
    float4 sides;
    float above;
};
Open read_open(uint slot, out float away) {
    uint4 v = kept.Load4(slot);
    away = asfloat(v.w);
    Open o;
    o.sides = float4(v.x & 0xffff, v.x >> 16, v.y & 0xffff, v.y >> 16) / 65535.0;
    o.above = float(v.z & 0xffff) / 65535.0;
    return o;
}
uint half_at(float odd) { return KEPT_POINTS + (odd > 0.5 ? PX * PY * 16 : 0); }

// One thread a point: how open the sky is there. Two ways to each side, low and half up, and four steep ones.
[RootSignature(RS_COVER)]
[numthreads(8, 8, 1)]
void look_up(uint3 at : SV_DispatchThreadID) {
    if (at.x >= PX || at.y >= PY) return;
    float2 size = float2(width, height);
    int2 p = int2((float2(at.xy) + 0.5) * size / float2(PX, PY));
    float3 c = from_eye(seen(p, size));
    float3 way = turned(c);
    float4 sides = 1.0;
    float above = 1.0;
    if (c.z < 999.0 && length(way.xy) < ENDS) {
        float3 world = place_.xyz + way;
        // (Off the surface, so that its own blocks are not met at once.)
        float3 from = world + 0.75 * turned(front(p, size, c));
        above = 0.0;
        for (uint i = 0; i < 4; i++) {
            float2 a = i < 2 ? float2(i == 0 ? 1.0 : -1.0, 0.0) : float2(0.0, i == 2 ? 1.0 : -1.0);
            float2 b = float2(-a.y, a.x);
            // 20 and 45 degrees up, the second turned by 30; the steep ones 72 degrees up, turned by 60.
            float low = open_to(from, float3(a * 0.94, 0.342));
            float half_up = open_to(from, float3((a * 0.866 + b * 0.5) * 0.707, 0.707));
            sides[i] = 0.5 * (low + half_up);
            above += 0.25 * open_to(from, float3((a * 0.5 + b * 0.866) * 0.309, 0.951));
        }
        // What was known of the same place when this ran last.
        float3 d = world - was_place.xyz;
        float3 then = float3(dot(d, was_right.xyz), dot(d, was_up.xyz), -dot(d, was_back.xyz));
        if (up_.w < 1.0 && then.z > 0.1) {
            float2 ndc = float2(then.x / (size.x / size.y), -then.y) / (then.z * tan_y * was_right.w);
            float2 g = (ndc * 0.5 + 0.5) * float2(PX, PY) - 0.5;
            int2 g0 = int2(floor(g));
            float2 f = g - float2(g0);
            float4 old_sides = 0.0;
            float old_above = 0.0, sum = 0.0;
            for (int k = 0; k < 4; k++) {
                int2 q = g0 + int2(k & 1, k >> 1);
                if (q.x < 0 || q.y < 0 || q.x >= PX || q.y >= PY) continue;
                float away;
                Open was = read_open(half_at(1.0 - place_.w) + uint(q.y * PX + q.x) * 16, away);
                if (abs(away - then.z) > 0.1 * then.z) continue;
                float wgt = (k & 1 ? f.x : 1.0 - f.x) * (k >> 1 ? f.y : 1.0 - f.y);
                old_sides += wgt * was.sides;
                old_above += wgt * was.above;
                sum += wgt;
            }
            if (sum > 0.05) {
                sides = lerp(old_sides / sum, sides, up_.w);
                above = lerp(old_above / sum, above, up_.w);
            }
        }
    }
    uint4 s = uint4(saturate(sides) * 65535.0 + 0.5);
    uint top = uint(saturate(above) * 65535.0 + 0.5);
    kept.Store4(half_at(place_.w) + (at.y * PX + at.x) * 16, uint4(s.x | (s.y << 16), s.z | (s.w << 16), top, asuint(c.z)));
}

// Each texel of what is reflected of the probes' light, behind `hold_shine`. Where the sky is open that way nothing changes. Else it is, by how much is
// covered, the light around from there. (Lamps and patches of sun, which the probes' light has little of, stay: as in `hold`.)
[RootSignature(RS_COVER)]
[numthreads(8, 8, 1)]
void hold_cover(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0) return;
    float3 was = reflected[at.xy];
    was = any(isnan(was)) || any(isinf(was)) ? 0.0 : max(was, 0.0);
    float has = dot(was, LUMA);
    if (has <= 0.02) return;
    float2 size = float2(width, height);
    float3 c = from_eye(seen(int2(at.xy), size));
    float along = length(turned(c).xy);
    if (c.z >= 999.0 || along >= ENDS) return;

    // Between the four points around: how open it is, the probes' light, and the light around (most of it that of the surface in each tile that is as far
    // away as this one).
    float2 g = (float2(at.xy) + 0.5) / size * float2(PX, PY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sides = 0.0, sr = 0.0, sg = 0.0, sb = 0.0;
    float above = 0.0, sum = 0.0, lit = 0.0, probes = 0.0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        uint of = uint(q.y * PX + q.x);
        float share = (k & 1 ? f.x : 1.0 - f.x) * (k >> 1 ? f.y : 1.0 - f.y) + 1e-3;
        float away;
        Open o = read_open(half_at(place_.w) + of * 16, away);
        float wgt = share * at_depth(away, c.z);
        sides += wgt * o.sides;
        above += wgt * o.above;
        sum += wgt;
        probes = max(probes, points[PROBES_AT + of].x);
        float4 zs = points[OTHER_Z + of];
        for (uint j = 0; j < 4; j++) {
            if (zs[j] <= 0.0) continue;
            float by = share * at_depth(zs[j], c.z);
            uint from = of * 3 + (j > 0 ? OTHERS + (j - 1) * PX * PY * 3 : 0);
            sr += by * points[from];
            sg += by * points[from + 1];
            sb += by * points[from + 2];
            lit += by;
        }
    }
    sides /= max(sum, 1e-20);
    above /= max(sum, 1e-20);
    float covered = 1.0 - 0.2 * (dot(sides, 1.0) + above);
    if (covered <= 0.01) return;

    // Which way it reflects: these are rough things, so between what is straight in front of the surface and the mirror's way.
    float3 n = front(int2(at.xy), size, c), v = normalize(c);
    float3 ray = normalize(lerp(n, v - 2.0 * dot(v, n) * n, 0.6));
    float3 to = turned(ray);
    float4 by_side = max(float4(to.x, -to.x, to.y, -to.y), 0.0) + 0.1;
    float by_above = max(to.z, 0.0) + 0.1;
    float open = (dot(sides, by_side) + above * by_above) / (dot(by_side, 1.0) + by_above);
    // What looks down sees no sky, as far as there is a cover at all. (What hangs in the open stays as it is.)
    open *= lerp(1.0, smoothstep(-0.6, 0.2, to.z), covered);
    open = lerp(max(open, FLOOR), 1.0, smoothstep(FADES, ENDS, along));

    lit = max(lit, 1e-20);
    float3 all = float3(sr.w, sg.w, sb.w) / lit;
    float3 around = clamp(all + 1.5 * float3(dot(sr.xyz, ray), dot(sg.xyz, ray), dot(sb.xyz, ray)) / lit, 0.5 * all, 2.5 * all);
    around = any(isnan(around)) || any(isinf(around)) ? 0.0 : max(around, 0.0);
    around = lerp(around, max(cells[CELLS].rgb, 0.0), 0.1) + evenly();
    float many = has / max(bright(around), 1e-4);
    float held = (1.0 - open) * smoothstep(0.05, 0.15, probes / has) * smoothstep(1.0, 2.0, many);
    if (held > 0.0) reflected[at.xy] = lerp(was, around, held);
}
