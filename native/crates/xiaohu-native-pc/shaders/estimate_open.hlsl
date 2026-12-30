// What is reflected where the screen has nothing for it, by whether the sky reaches the place (src/render/estimate.rs, `Over::Sky`). From Xiaohu's
// ambient.rs (GPL-3.0-or-later; `sky_map`, `miss_meter` and `reflect_light_indoor` there), fitted to the cells and points of estimate.hlsl, which is taken in
// whole: its own programs are made as before.
//
//   dxc -HV 2018 -T cs_6_6 -E <entry> -Fo estimate_<entry>.dxil estimate_open.hlsl      for open_sky, sky_meter, reflect_open and
//   raise_open
//
// Without rays the engine gives every ray of reflections that found nothing the sky's light, in a cellar too: up to 300 where the room has 0.05. But the
// light it resolves from its probes has the sky in it only where the sky is seen from: about three times what the surfaces around send out under the open
// sky, no more than that in a room. So this tells one from the other, before `raise` writes over it.
#include "estimate.hlsl"

// Behind the last place of the list at MORE (three surfaces a point), one a cell: how many times the light around the engine's own light is, that light, 0,
// and whether the cell shows a surface.
#define SKY_AT (MORE + 1 + 3 * PX * PY)
// How many times as bright as the picture what the rays without a hit bring is, over the last frames; in w whether the cells above are there.
#define SKY_SAID (SKY_AT + CELLS)

float bright(float3 c) { return dot(max(c, 0.0), LUMA); }
float3 sound(float3 c) { return any(isnan(c)) || any(isinf(c)) ? 0.0 : max(c, 0.0); }
float3 unpack(uint v) { return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0); }
// The last frame's mean light, with what the lamps were held down by.
float picture_now() { return cells[WHOLE].w + bright(evenly()); }

[RootSignature(RS)]
[numthreads(8, 4, 1)]
void open_sky(uint3 at : SV_DispatchThreadID) {
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0) return;
    float2 size = float2(width, height);
    float even = bright(evenly());
    float engines = 0.0, around = 0.0, count_of = 0.0;
    for (uint i = 0; i < 9; i++) {
        uint2 p = min(uint2((float2(at.xy) + (float2(i % 3, i / 3) + 0.5) / 3.0) * size / float2(CX, CY)), uint2(width - 1, height - 1));
        if (seen(int2(p), size).z >= 999.0) continue;
        uint2 q = min(uint2((float2(p) + 0.5) / size * float2(PX, PY)), uint2(PX - 1, PY - 1));
        uint at0 = (q.y * PX + q.x) * 3;
        engines += bright(sound(unpack(light[p])));
        around += bright(float3(points[at0].w, points[at0 + 1].w, points[at0 + 2].w)) + even;
        count_of += 1.0;
    }
    // A cell of sky alone is as open as can be.
    float4 said = float4(4.0, max(picture_now() * 2.0, 10.0), 0.0, 0.0);
    if (count_of > 0.0) {
        engines /= count_of;
        around /= count_of;
        said = float4(clamp(engines / max(around, 1e-4), 0.0, 4.0), engines, 0.0, 1.0);
    }
    points[SKY_AT + at.y * CX + at.x] = said;
    if (all(at.xy == 0)) points[SKY_SAID].w = 1.0;
}

[RootSignature(RS)]
[numthreads(1, 1, 1)]
void sky_meter() {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (w == 0 || h == 0) return;
    float2 size = float2(width, height);
    float sum = 0.0, count_of = 0.0;
    for (uint i = 0; i < 144; i++) {
        uint2 p = uint2((i % 16 * w + w / 2) / 16, (i / 16 * h + h / 2) / 9);
        if (seen(int2((float2(p) + 0.5) * size / float2(w, h)), size).z >= 999.0) continue;
        sum += bright(sound(reflected[p]));
        count_of += 1.0;
    }
    float now = sum / max(count_of, 1.0) / max(picture_now(), 1e-4);
    float was = points[SKY_SAID].x;
    // (Another place at once, what flickers by a quarter.)
    points[SKY_SAID].x = was <= 0.0 || abs(now - was) > 0.5 * max(now, was) ? now : lerp(was, now, 0.25);
}

// `level`: the share of the light around. `other`, as bits: 1 for what one sees through, whose own depth is not here (it is the depth of what is behind it);
// 2 where a sky darker than the light around is not to stay as dark as it is (`REFLECT_ROOM`: a floor by night).
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void reflect_open(uint3 at : SV_DispatchThreadID) {
    uint w, h;
    reflected.GetDimensions(w, h);
    if (at.x >= w || at.y >= h) return;
    // Before anybody has told the open sky from a room: nothing, as without this.
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0 || points[SKY_SAID].w == 0.0) {
        reflected[at.xy] = 0.0;
        return;
    }
    float3 was = sound(reflected[at.xy]);
    float has = dot(was, LUMA);
    uint how = uint(other);
    // A place no ray was sent for stays empty: with light in it a pair of glasses glows. (Not where a black sky is to be made up for.)
    if (has <= 1e-5 && (how & 2) == 0) {
        reflected[at.xy] = 0.0;
        return;
    }
    float2 size = float2(width, height);
    int2 p = int2((float2(at.xy) + 0.5) * size / float2(w, h));
    float3 c = seen(p, size);
    bool far = c.z >= 999.0;
    // (The sky reflects nothing; a window in front of it does.)
    if (far && (how & 1) == 0) return;

    // How open it is, between the four cells around: those with a surface first, for the sky in a window says nothing of the room beside it.
    float2 g = (float2(at.xy) + 0.5) / float2(w, h) * float2(CX, CY) - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float3 every = 0.0, surfaces = 0.0;
    for (int i = 0; i < 4; i++) {
        int2 q = clamp(g0 + int2(i & 1, i >> 1), int2(0, 0), int2(CX, CY) - 1);
        float4 said = points[SKY_AT + uint(q.y * CX + q.x)];
        float3 one = (i & 1 ? f.x : 1.0 - f.x) * (i >> 1 ? f.y : 1.0 - f.y) * float3(said.xy, 1.0);
        every += one;
        surfaces += one * said.w;
    }
    float3 cell = surfaces.z > 1e-4 ? surfaces / surfaces.z : every;
    // The sky's reflection is up to seven times the sky's light on a surface that sees it, and fifty times and more in a room.
    float not_here = smoothstep(14.0, 32.0, has / max(cell.y, 1e-4));
    float open = smoothstep(1.3, 2.2, cell.x) * (1.0 - not_here);

    float3 room = max(cells[WHOLE].rgb, 0.0);
    float now = picture_now();
    float scene = max(dot(room, LUMA), now);
    if (open >= 0.999) {
        reflected[at.xy] = was * min(1.0, max(scene * 16.0, 25.0) / has);
        return;
    }

    // Else the light around from where the ray goes, as `reflect_light` has it; for a window in front of the sky that of the room.
    float3 all = room, found = room;
    if (!far) {
        float3 n = facing(p, size, c), v = normalize(c);
        float3 ray = v - 2.0 * dot(v, n) * n;
        g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5;
        g0 = int2(floor(g));
        f = g - float2(g0);
        float4 sr = 0.0, sg = 0.0, sb = 0.0;
        float sum = 0.0;
        for (int k = 0; k < 4; k++) {
            int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
            uint of = uint(q.y * PX + q.x);
            // (How far the point was when its light was gathered, which may have been a frame ago.)
            float wgt = ((k & 1 ? f.x : 1.0 - f.x) * (k >> 1 ? f.y : 1.0 - f.y) + 1e-3) * at_depth(points[OTHER_Z + of].x, c.z);
            sr += wgt * points[of * 3];
            sg += wgt * points[of * 3 + 1];
            sb += wgt * points[of * 3 + 2];
            sum += wgt;
        }
        sum = max(sum, 1e-20);
        all = float3(sr.w, sg.w, sb.w) / sum;
        found = clamp(all + 2.0 * float3(dot(sr.xyz, ray), dot(sg.xyz, ray), dot(sb.xyz, ray)) / sum, 0.1 * all, 3.0 * all) + evenly();
        all += evenly();
    }
    // The room's light is remembered for seconds: not from the bright street into a dark hall.
    float mean = dot(room, LUMA);
    if (now > 1e-5 && mean > 1.5 && now < 0.4 && mean > now * 1.5) room *= now * 1.5 / mean;
    // Where the picture shows nothing bright any more, more of what the room was.
    float dark = 1.0 - bright(found) / max(dot(room, LUMA), 1e-4);
    found = sound(lerp(found, room, lerp(0.2, 0.65, smoothstep(0.15, 0.85, dark))) * level);

    // Too bright for a room: by all of the picture, by this place, or by the engine's own light on it.
    float around = max(bright(all), max(now, 1e-4));
    float leaks = max(max(smoothstep(10.0, 22.0, points[SKY_SAID].x), smoothstep(2.5, 8.0, has / around)), not_here);
    if ((how & 2) != 0 && bright(found) > has) leaks = max(leaks, 0.5);
    was *= min(1.0, max(max(around * 12.0, scene * 16.0), 25.0) / has);
    reflected[at.xy] = lerp(was, found, (1.0 - open) * leaks);
}
// `raise` as Classic has it: no shade in creases, a fifth of the mean of the picture, and up to two thirds of it where the picture shows nothing bright any
// more (else a room turned dark as its lamp left the view). `other` above 0: the engine's own light stays where it is brighter, for that is the sky's, which no
// surface in the picture sends out; no more than four times the light around. This is asked everywhere and not by `open_sky`: the picture written here is what
// the engine blends its next light into, so where ours once went over the sky's, next to nothing of it would be seen in the frames after.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void raise_open(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    if (cells[CELLS].a == 0.0 || points[POINTS_READY].x == 0.0) return;
    float2 size = float2(width, height);
    int2 p = int2(at.xy);
    float3 c = seen(p, size);
    float3 n = facing(p, size, c);
    float noise = frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float4 sr = 0.0, sg = 0.0, sb = 0.0;
    float sum = 0.0;
    for (int k = 0; k < 4; k++) {
        int2 q = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float4 zs = points[OTHER_Z + uint(q.y * PX + q.x)];
        float share = (k & 1 ? f.x : 1.0 - f.x) * (k >> 1 ? f.y : 1.0 - f.y) + 1e-3;
        // The point's own surface, then the others of its tile, where it has them.
        for (uint j = 0; j < 4; j++) {
            if (j > 0 && zs[j] <= 0.0) continue;
            float wgt = share * at_depth(zs[j], c.z);
            uint from = uint(q.y * PX + q.x) * 3 + (j > 0 ? OTHERS + (j - 1) * PX * PY * 3 : 0);
            sr += wgt * points[from];
            sg += wgt * points[from + 1];
            sb += wgt * points[from + 2];
            sum += wgt;
        }
    }
    sum = max(sum, 1e-20);
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    float3 found = clamp(all + 1.2 * float3(dot(sr.xyz, n), dot(sg.xyz, n), dot(sb.xyz, n)) / sum, 0.2 * all, 2.5 * all);
    // `decode`: how much of the light nobody sees is made up for (0: none). The cells are what the picture shows, so what faces the eye has next to none of
    // them in front of it: a face with the lit ground behind it may get a fifth of the light around, though what is behind the eye lights it as well.
    if (decode > 0.0) found = lerp(found, max(found, all), min(decode, 1.0) * saturate(-dot(n, normalize(c))));
    float3 room = max(cells[CELLS].rgb, 0.0);
    float dark = 1.0 - bright(found) / max(dot(room, LUMA), 1e-4);
    found = sound((lerp(found, room, lerp(0.2, 0.65, smoothstep(0.15, 0.85, dark))) + evenly()) * level);
    if (other > 0.0) {
        float3 was = sound(unpack(light[p]));
        // (Blocks of what the engine's memory held: colours no sky has.)
        if (max(was.r, was.b) > 0.02 && (was.g < 0.5 * min(was.r, was.b) || (was.b > 2.5 * was.g && was.b > was.r))) was = 0.0;
        float top = max(max(dot(found, LUMA), bright(cells[WHOLE].rgb) * level) * 4.0, 1e-6);
        was *= min(1.0, top / max(dot(was, LUMA), 1e-6));
        float3 now = max(was, found);
        found = now * min(1.0, top / max(dot(now, LUMA), 1e-6));
    }
    light[p] = pack(found);
}
