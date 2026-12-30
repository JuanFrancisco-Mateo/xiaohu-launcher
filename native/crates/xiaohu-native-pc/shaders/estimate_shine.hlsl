// What paint that is not smooth, skin and cloth reflect without rays, in a room (src/render/estimate.rs, `Role::Gathers`). By Xiaohu's contributors,
// GPL-3.0-or-later; the cells and points are those of estimate.hlsl, which is taken in whole: its own programs are made as before.
//
//   dxc -HV 2018 -T cs_6_6 -E <entry> -Fo estimate_<entry>.dxil estimate_shine.hlsl      for tell_rooms and hold_shine
//
// The engine sends no ray of reflections for such things. Its final gather gives them the light of the nearest probe from where the ray would go
// (`CS_FinalGather_*`, the pictures at 12 and 13 of its table 1). Without rays a probe has the sky's light wherever the screen shows nothing, if the engine takes
// its place for one outdoors. In a room it does not: there the probes' light is nought, but at some places all the same, doors in their frames above all. Those
// reflected a sky 180 times as bright as the room and glowed blue and white, in grains where the paint is now smoother and now less so. `raise` does not help:
// it writes over the light itself, not over what is reflected of it.
#include "estimate.hlsl"

// Behind the last place of estimate_open.hlsl, one a point: the brightest light the probes have for what the point's tile shows, and whether that is a surface.
#define PROBES_AT (MORE + 1 + 3 * PX * PY + CELLS + 1)

float bright(float3 c) { return dot(max(c, 0.0), LUMA); }
float3 unpack(uint v) { return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0); }

// One thread a point. `light` is the light of the probes as the gather has written it just now, before anything of the frames before is blended into it.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void tell_rooms(uint3 at : SV_DispatchThreadID) {
    if (at.x >= PX || at.y >= PY) return;
    float2 size = float2(width, height);
    float most = 0.0, surface = 0.0;
    for (uint i = 0; i < 4; i++) {
        int2 p = int2((float2(at.xy) + 0.25 + 0.5 * float2(i & 1, i >> 1)) * size / float2(PX, PY));
        if (seen(p, size).z >= 999.0) continue;
        surface = 1.0;
        most = max(most, bright(unpack(light[p])));
    }
    points[PROBES_AT + at.y * PX + at.x] = float4(most, surface, 0.0, 0.0);
}

groupshared float3 part_of[64];
// How bright the picture is, and the share of its surfaces that have nothing from the probes: all of a room but such places, next to none outdoors.
groupshared float2 picture;

// `reflected`: what is reflected of the probes' light. Under the open sky it stays as it is.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void hold_shine(uint3 at : SV_DispatchThreadID, uint one : SV_GroupIndex) {
    // 64 places of the picture. (By the fourth root: what glows itself, a window or a lamp counts for little.)
    uint2 spot = uint2(one % 8, one / 8);
    float4 there = points[PROBES_AT + (spot.y * 11 + 6) * PX + spot.x * 20 + 10];
    float lit = bright(cells[(spot.y * 9 / 2 + 2) * CX + spot.x * 8 + 4].rgb);
    part_of[one] = float3(sqrt(sqrt(lit)), there.y, there.y > 0.0 && there.x <= 1e-6 ? 1.0 : 0.0);
    GroupMemoryBarrierWithGroupSync();
    if (one == 0) {
        float3 sum = 0.0;
        for (uint i = 0; i < 64; i++) sum += part_of[i];
        float whole = sum.x / 64.0;
        whole *= whole;
        picture = float2(whole * whole, sum.y > 0.0 ? sum.z / sum.y : 0.0);
    }
    GroupMemoryBarrierWithGroupSync();
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0) return;
    float3 was = reflected[at.xy];
    was = any(isnan(was)) || any(isinf(was)) ? 0.0 : max(was, 0.0);
    float has = dot(was, LUMA);
    // Nothing was put there, as on most of the picture, or it is darker than the sky by day: that does not glow.
    if (has <= 0.02) return;
    float2 size = float2(width, height);
    float z = seen(int2(at.xy), size).z;
    // Of the four points around: the brightest light the probes have, and the light around at the surface that is nearest to this one's depth.
    int2 g0 = int2(floor((float2(at.xy) + 0.5) / size * float2(PX, PY) - 0.5));
    float probes = 0.0, least = 1e9;
    uint from = 0;
    for (uint k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        uint of = uint(q.y * PX + q.x);
        probes = max(probes, points[PROBES_AT + of].x);
        float4 zs = points[OTHER_Z + of];
        for (uint j = 0; j < 4; j++) {
            float off = abs(zs[j] - z);
            if (zs[j] <= 0.0 || off >= least) continue;
            least = off;
            from = of * 3 + (j > 0 ? OTHERS + (j - 1) * PX * PY * 3 : 0);
        }
    }
    float3 around = float3(points[from].w, points[from + 1].w, points[from + 2].w);
    around = any(isnan(around)) || any(isinf(around)) ? 0.0 : max(around, 0.0);
    around = lerp(around, max(cells[CELLS].rgb, 0.0), 0.2) + evenly();
    // The sky is wide: the surface's own light has a good part of what it reflects (0.38 on a door). A lamp or a patch of sun that the screen shows is narrow
    // (0.1), and stays.
    float wide = smoothstep(0.1, 0.25, probes / has);
    // In a room from twice the light around on. Where the engine says nothing of a room, only where no sky could leave all there is so dark: outdoors by day
    // what is reflected is up to 20 times as bright as the picture, and 50 in the darkest corners.
    float room = smoothstep(0.3, 0.6, picture.y);
    // (There by what is around the surface itself: the street in a window keeps its sky.)
    float many = has / max(lerp(min(bright(around), picture.x), bright(around), room), 1e-4);
    float held = wide * smoothstep(lerp(30.0, 2.0, room), lerp(80.0, 6.0, room), many);
    if (held > 0.0) reflected[at.xy] = lerp(was, around, held);
}
