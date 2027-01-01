// Whether the eye is in a room, told by what the picture shows, and what is reflected there (src/render/estimate.rs, `ROOM_BY_SIGHT`). By Xiaohu's contributors,
// GPL-3.0-or-later; what it goes by is that of estimate.hlsl and estimate_shine.hlsl, which are taken in whole: their own programs are made as before.
//
//   dxc -HV 2018 -T cs_6_6 -E <entry> -Fo estimate_<entry>.dxil estimate_inside.hlsl      for tell_inside and hold_inside
//
// `hold_shine` knows a room by the engine's probes having no light on most of what is seen. But some rooms the engine takes for outdoors as a whole: there the
// probes have the sky's light on every wall, and only what is 30 to 80 times as bright as the picture was held. In a lit room by day the sky is some 5 to 30
// times as bright as the light around: plaster, a door, the floor and eyes shone white, each as strongly as its own gloss has it.

// The last place of the points: in x how sure it is that the eye is in a room (0 to 1), in y and z what the last picture showed of the far and of a ceiling.
#define INSIDE_AT (MORE + 1 + 3 * PX * PY + CELLS + 1 + 2 * PX * PY)
// (The one that asks once what the picture is like, so `tell_picture` of estimate_shine.hlsl has to have run as well.)
#define hold_shine_once hold_inside
#include "estimate_shine.hlsl"

// How much of the difference goes in a frame: with a ceiling in the picture or much that is far, and where neither is seen but all is near.
static const float AT_ONCE = 0.05;
static const float SLOWLY = 0.004;

groupshared float3 shown[CX];

// One group for the picture: 64x36 places of it.
//
// A ceiling is flat, faces down and lies above the eye (not the roof of a car around it). The sky, or what is more than 40 m away, over a quarter to a half of the picture
// is outdoors, unless there is a ceiling too: a large window. With neither, it stays as it was: a street does not become a room as one looks at the
// ground, nor a room a street as one looks at a window. Only where all there is lies within 25 m for seconds it is taken for a room in the end.
[RootSignature(RS)]
[numthreads(CX, 1, 1)]
void tell_inside(uint one : SV_GroupIndex) {
    float2 size = float2(width, height);
    float3 sum = 0.0;
    for (uint y = 0; y < CY; y++) {
        int2 p = int2((float2(one, y) + 0.5) * size / float2(CX, CY));
        float3 c = seen(p, size);
        sum.x += c.z > 40.0 ? 1.0 : 0.0;
        sum.y += c.z > 25.0 ? 1.0 : 0.0;
        if (c.z > 25.0 || c.y < 0.3 || dot(c, c) < 2.25) continue;
        float3 l = seen(p - int2(3, 0), size), r = seen(p + int2(3, 0), size);
        float3 u = seen(p - int2(0, 3), size), d = seen(p + int2(0, 3), size);
        // 1/z is even across a flat surface however it leans. Leaves are not flat.
        float even = 2.0 / c.z;
        if (abs(1.0 / l.z + 1.0 / r.z - even) > 0.01 * even || abs(1.0 / u.z + 1.0 / d.z - even) > 0.01 * even) continue;
        float3 n = normalize(cross(d - u, r - l) + float3(0.0, 0.0, -1e-9));
        if (dot(n, c) > 0.0) n = -n;
        if (n.y < -0.8) sum.z += 1.0;
    }
    shown[one] = sum;
    GroupMemoryBarrierWithGroupSync();
    if (one != 0) return;
    float3 all = 0.0;
    for (uint i = 0; i < CX; i++) all += shown[i];
    all /= float(CELLS);
    float ceiling = smoothstep(0.02, 0.08, all.z) * (1.0 - smoothstep(0.4, 0.6, all.x));
    float open = smoothstep(0.25, 0.5, all.x) * (1.0 - ceiling);
    float near_by = 1.0 - smoothstep(0.0, 0.02, all.y);
    float was = points[INSIDE_AT].x;
    was = isnan(was) || isinf(was) ? 0.0 : saturate(was);
    float now = lerp(was, 1.0, max(AT_ONCE * ceiling, SLOWLY * near_by));
    points[INSIDE_AT] = float4(lerp(now, 0.0, AT_ONCE * open), all.x, all.z, 1.0);
}
