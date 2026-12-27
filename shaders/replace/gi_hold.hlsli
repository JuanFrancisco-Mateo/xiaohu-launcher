#ifndef XIAOHU_GI_HOLD_INCLUDED
#define XIAOHU_GI_HOLD_INCLUDED

// A longer memory for the indirect light, for 34fb51b8a0312e82 (`XIAOHU_GI_HOLD`, off by default; the menu's "Calmer
// indoor light"). Read only by that program's builds in `gi-hold-metal/` and `gi-hold-all/`; its ordinary build does
// not see this file. The rule and its numbers are taken over and changed; from whom is in CREDITS.md.
//
// The fault. The title's resolve blends the light of its probes over up to 15 frames, but cuts that number by the
// surface's roughness, by how the occlusion changed and by how well the last frame fits. A smooth metal keeps one
// frame, that is none: it shows the probes' grain as it comes. A corner or a shelf keeps one to three as soon as the
// camera moves, and whole patches of light go up and down.
//
// XIAOHU_GI_HOLD 1, "metal": the glossy light alone, on surfaces smoother than HOLD_ROUGH. The matte light, the light
//   through leaves and every rough surface keep the title's rule. The stored number of frames goes on counting as the
//   title's does (0..15); on a smooth surface it is this rule's own count, and there the title's rule for the matte light
//   finds that number in the next frame in place of its own, still under its own cap.
// XIAOHU_GI_HOLD 2, "all": all three lights of every surface that does not move by itself, whether the camera rests or
//   not. The four bits of the stored number then hold 1 to 6 frames, 7 a whole history, 8 to 10 a whole one with one to
//   three frames in a row brighter, 11 to 15 with one to five darker.
//
// What must not happen, and what stops it:
// - trails: a history is only taken from the same kind of surface at a like depth (the title's own test, and
//   hold_search's), only where the surface does not move by itself (HOLD_OWN), and beside something that does no more
//   than HOLD_BESIDE frames are kept, or what the title itself keeps there (hold_beside);
// - old light: the light around the pixel is compared with its own history, close by (hold_levels) and over the probes
//   around (hold_around), and a real change gives the history up within a few frames;
// - a mirror image that sticks: a smooth surface keeps its light only until the view has turned by HOLD_LAG around it;
// - light that sinks away by rounding: the stored light is rounded up or down by its remainder (hold_dice).

#ifndef HOLD_FRAMES
#define HOLD_FRAMES 32.0f        // a whole history while the camera rests ...
#endif
#ifndef HOLD_MOVING_FRAMES
#define HOLD_MOVING_FRAMES 32.0f // ... and while it moves (more is hardly calmer and follows the light later)
#endif
#define HOLD_VIEW 1.5f           // pixels a frame up to which the camera rests
#define HOLD_OWN 1.5f            // pixels a frame up to which a surface does not move by itself
#define HOLD_MOVES 2.0f          // pixels a frame from which something beside it does
#define HOLD_BESIDE 4            // frames kept beside such a thing
#define HOLD_REACH 2.4f          // metres "beside" reaches
#define HOLD_ROUGH 0.8f          // the title's history weight of a rough surface: from here on not "smooth"
#define HOLD_LAG 0.24f           // radians the view may turn around a smooth surface within its history
#define HOLD_TIER 0.05f          // weight of a like pixel that faces elsewhere (hold_search)
#define HOLD_FILL 3              // frames up to which the new light is the mean of the like neighbours'
#define HOLD_RATIO 2.0f          // times brighter or darker that count as a change: the matte light ...
#define HOLD_RATIO_LIGHTS 3.0f   // ... the glossy light and the one through leaves
#ifndef HOLD_RATIO_FAR
#define HOLD_RATIO_FAR 1.35f     // the matte light over the probes around (hold_around): there the grain is a third
#endif
#define HOLD_METAL_SOFT 1.25f    // "metal": times brighter or darker from which the memory gets shorter ...
#define HOLD_METAL_GONE 2.0f     // ... and from which it is given up
#define HOLD_LONE 4.0f           // a pixel without a like neighbour: times darker than its history
#define HOLD_GONE 6.0f           // times darker that leave no history at all
#define HOLD_UP 4                // frames in a row brighter ...
#define HOLD_DOWN 6              // ... or darker that give the history up
#define HOLD_OPEN 2              // frames left then
static const int HOLD_WHOLE = 7;
static const int HOLD_COUNT = 15;

// The like neighbours looked at: the corners, then the sides, two pixels away. "all" takes the corners alone: it has
// the probes around as well.
#if XIAOHU_GI_HOLD == 1
#define HOLD_NEAR 8u
#else
#define HOLD_NEAR 4u
#endif
static const int2 HOLD_OFFS[8] = {
    int2(-2, -2), int2(2, -2), int2(-2, 2), int2(2, 2), int2(0, -2), int2(-2, 0), int2(2, 0), int2(0, 2)
};

// The probes around: their light is alike over some 16 to 32 pixels, so the neighbours two pixels away all show the
// grain of one probe, and nothing finer than a doubling can be told from it. These see other probes.
static const int2 HOLD_FAR[8] = {
    int2(-24, -16), int2(24, -16), int2(-24, 16), int2(24, 16), int2(0, -28), int2(-36, 0), int2(36, 0), int2(0, 28)
};

// The space the title blends the matte light in, and back.
float3 hold_comp(float3 c)
{
    return select(c > 1.0f, sqrt(max(c, 0.0f)), c);
}

float3 hold_expand(float3 c)
{
    return select(c > 1.0f, c * c, c);
}

float hold_level(float3 c)
{
    return rec709_luma(hold_comp(c));
}

// The title's kind of surface (`mat_class` below) of a neighbour's flags.
uint hold_class(uint flags)
{
    uint id = flags & 7u;
    return ((flags & 3u) == 1u) ? 1u : ((id == 2u) ? 2u : ((id == 3u || (flags & 64u) != 0u) ? 3u : 0u));
}

// Whether something that moves by itself lies `reach` pixels from `px` in direction `way`, on about this depth. The
// motion is read first, depth and kind only where something moves. Leaves do not count: they sway all the time.
bool hold_mover(Texture2D<float4> tex_mv, Texture2D<float> tex_z, Texture2D<uint4> tex_flags, int2 px, int2 last,
                float2 way, float reach, float2 texel, float2 to_px, float2 view_step, float2 z_par, float z)
{
    int2 p = clamp(px + int2(round(way * reach)), int2(0, 0), last);
    float2 own = tex_mv.SampleLevel(s0, (float2(p) + 0.5f) * texel, 0.0f).xy * to_px - view_step;
    bool there = false;
    [branch]
    if (dot(own, own) > HOLD_MOVES * HOLD_MOVES)
    {
        float far = z_par.x / ((z_par.y + 1.0f) - tex_z.Load(int3(p, 0)));
        there = (tex_flags.Load(int3(p, 0)).y & 8u) == 0u && (abs(far - z) < 1.5f * HOLD_REACH);
    }
    return there;
}

static const float HOLD_RING[3] = { 0.2f, 0.5f, 1.0f };

#if XIAOHU_GI_HOLD == 1
// Whether something that moves by itself lies beside this pixel. `metre`: a metre at this depth, in pixels. Three
// rings of eight; far away one is enough.
bool hold_beside(Texture2D<float4> tex_mv, Texture2D<float> tex_z, Texture2D<uint4> tex_flags, int2 px, int2 last,
                 float2 texel, float2 to_px, float2 view_step, float2 z_par, float z, float metre)
{
    static const float2 AT[8] = {
        float2(1.0f, 0.0f), float2(0.7071f, 0.7071f), float2(0.0f, 1.0f), float2(-0.7071f, 0.7071f),
        float2(-1.0f, 0.0f), float2(-0.7071f, -0.7071f), float2(0.0f, -1.0f), float2(0.7071f, -0.7071f)
    };
    uint rings = (HOLD_REACH * metre < 6.0f) ? 8u : 24u;
    bool beside = false;
    [loop]
    for (uint i = 0u; i < rings && !beside; i++)
    {
        float reach = clamp(HOLD_RING[i / 8u] * HOLD_REACH * metre, 2.0f + 2.0f * float(i / 8u), 160.0f);
        beside = hold_mover(tex_mv, tex_z, tex_flags, px, last, AT[i & 7u], reach, texel, to_px, view_step, z_par, z);
    }
    return beside;
}
#else
// The same for the whole group: each of its 32 pixels looks in one direction of its own (`lane`), all three rings, and
// what one finds counts for all. Eight times fewer reads than a search a pixel, and four times as many places.
bool hold_beside(Texture2D<float4> tex_mv, Texture2D<float> tex_z, Texture2D<uint4> tex_flags, int2 px, int2 last, uint lane,
                 float2 texel, float2 to_px, float2 view_step, float2 z_par, float z, float metre)
{
    float2 way;
    sincos(float((lane & 7u) * 4u + (lane >> 3u)) * 0.19634954f, way.y, way.x);
    bool beside = false;
    [unroll]
    for (uint i = 0u; i < 3u; i++)
    {
        float reach = clamp(HOLD_RING[i] * HOLD_REACH * metre, 2.0f + 2.0f * float(i), 160.0f);
        beside = beside || hold_mover(tex_mv, tex_z, tex_flags, px, last, way, reach, texel, to_px, view_step, z_par, z);
    }
    return WaveActiveAnyTrue(beside);
}
#endif

// Which of the eight neighbours are this kind of surface at this depth now (`like`), and which of those were in the
// last frame too, `shift` pixels on (`was`): a leaf's neighbour may have shown the sky then.
void hold_near(Texture2D<float> tex_z, Texture2D<uint4> tex_flags, Texture2D<float> tex_prev_z, int2 px, int2 shift,
               int2 last, float z, float2 z_par, uint cls, out uint like, out uint was)
{
    like = 0u;
    was = 0u;
    float room = 0.05f * max(z, 1.0e-5f);
    [unroll]
    for (uint i = 0u; i < HOLD_NEAR; i++)
    {
        int3 p = int3(clamp(px + HOLD_OFFS[i], int2(0, 0), last), 0);
        int3 q = int3(clamp(p.xy + shift, int2(0, 0), last), 0);
        float d = tex_z.Load(p);
        float there = z_par.x / ((z_par.y + 1.0f) - d);
        bool ok = (d != 0.0f) && (abs(there - z) < room) && (hold_class(tex_flags.Load(p).y) == cls);
        bool then = ok && (abs(abs(tex_prev_z.Load(q)) - z) < room);
        like |= ok ? (1u << i) : 0u;
        was |= then ? (1u << i) : 0u;
    }
}

// The mean level of a light over this pixel (`own`: new, and its history) and the neighbours in `was`: new (x) and as
// the last frame left it (y). What differs from pixel to pixel by the surface is in both.
float2 hold_levels(Texture2D<float4> tex, Texture2D<float4> tex_hist, int2 px, int2 shift, int2 last, uint was,
                   float scale, float hist_scale, float2 own)
{
    float2 sum = own;
    float n = 1.0f;
    [unroll]
    for (uint i = 0u; i < HOLD_NEAR; i++)
    {
        [branch]
        if (((was >> i) & 1u) != 0u)
        {
            int3 p = int3(clamp(px + HOLD_OFFS[i], int2(0, 0), last), 0);
            int3 q = int3(clamp(p.xy + shift, int2(0, 0), last), 0);
            sum += float2(hold_level(tex.Load(p).xyz * scale), hold_level(tex_hist.Load(q).xyz * hist_scale));
            n += 1.0f;
        }
    }
    return sum / n;
}

#if XIAOHU_GI_HOLD == 2
// As hold_levels, but for the whole group and the probes around it: each of its pixels brings itself (`own`) and one
// place of HOLD_FAR (`lane`), where that did not move and lies at about its depth, so that the same shift fits. What
// kind of surface it is does not matter, each is held against its own history. `n`: how many places counted.
float2 hold_around(Texture2D<float4> tex, Texture2D<float4> tex_hist, Texture2D<float> tex_z, Texture2D<float> tex_prev_z,
                   int2 px, int2 shift, int2 last, uint lane, float z, float2 z_par, float scale, float hist_scale, float2 own,
                   out uint n)
{
    float2 sum = own;
    bool counts = false;
    int2 p = px + HOLD_FAR[lane & 7u];
    int2 q = p + shift;
    [branch]
    if (all(p >= 0) && all(p <= last) && all(q >= 0) && all(q <= last))
    {
        float d = tex_z.Load(int3(p, 0));
        float there = z_par.x / ((z_par.y + 1.0f) - d);
        float then = abs(tex_prev_z.Load(int3(q, 0)));
        counts = d != 0.0f && abs(there - z) < 0.25f * z && abs(then - there) < 0.05f * there;
        if (counts)
        {
            // (the group's own pixels show one probe and count as one place)
            sum += 8.0f * float2(hold_level(tex.Load(int3(p, 0)).xyz * scale), hold_level(tex_hist.Load(int3(q, 0)).xyz * hist_scale));
        }
    }
    n = WaveActiveCountBits(counts);
    return WaveActiveSum(sum) / float(WaveActiveCountBits(true) + 8u * n);
}
#endif

// The brightest new level of a light at this pixel (`own`) and all eight neighbours, like it or not.
float hold_top(Texture2D<float4> tex, int2 px, int2 last, float scale, float own)
{
    float top = own;
    [unroll]
    for (uint i = 0u; i < HOLD_NEAR; i++)
    {
        top = max(top, hold_level(tex.Load(int3(clamp(px + HOLD_OFFS[i], int2(0, 0), last), 0)).xyz * scale));
    }
    return top;
}

// 1: the new light (x) is brighter than its history (y) by `ratio`; -1: darker; 0: neither.
int hold_way(float2 level, float ratio)
{
    return (level.x > mad(ratio, level.y, 1.0e-4f)) ? 1 : ((level.y > mad(ratio, level.x, 1.0e-4f)) ? -1 : 0);
}

// A threshold in [0, 1) that differs from pixel to pixel and frame to frame: from the place, the new light's digits
// and the depth, which changes with the jitter also where no light falls at all.
float hold_dice(uint2 p, float3 seed, float z)
{
    uint3 s = asuint(seed);
    uint h = (p.x * 2654435761u) ^ (p.y * 2246822519u) ^ (s.x * 3266489917u) ^ (s.y * 668265263u) ^ (s.z * 374761393u);
    h ^= asuint(z) * 2869860233u;
    h ^= h >> 15u;
    h *= 739982445u;
    h ^= h >> 12u;
    h *= 695872825u;
    h ^= h >> 15u;
    return float(h >> 8u) * 5.96046448e-08f;
}

// A colour on the grid of the 11/11/10-bit picture, up or down by its remainder. That picture is the glossy light's
// history, and its own conversion cuts off downward: a long blend would lose a little with every frame.
float3 hold_round_copy(float3 c, float u)
{
    float3 v = max(c, 0.0f);
    float3 ulp = asfloat(asuint(v) & 0x7f800000u) * float3(0.015625f, 0.015625f, 0.03125f);
    ulp = max(ulp, float3(9.53674316e-07f, 9.53674316e-07f, 1.90734863e-06f));
    return floor(v / ulp + u) * ulp;
}

#if XIAOHU_GI_HOLD == 1

// "metal". `frames`: the history's frames with this one; returns those left after the guard, and in `most` how many a
// whole history is blended over. The count itself is the guard's memory: a frame out of line takes five off, one in
// line puts one on, so a stray bright ray costs a third of the history and a real change all of it in three frames.
int hold_metal(Texture2D<float4> tex, Texture2D<float4> tex_hist, Texture2D<float> tex_z, Texture2D<uint4> tex_flags,
               Texture2D<float> tex_prev_z, int2 px, int2 shift, int2 last, float z, float2 z_par, uint cls,
               float scale, float hist_scale, float3 own_new, float3 own_hist, int frames, bool beside, out float most)
{
    uint like;
    uint was;
    hold_near(tex_z, tex_flags, tex_prev_z, px, shift, last, z, z_par, cls, like, was);
    float2 own = float2(hold_level(own_new), hold_level(own_hist));
    most = HOLD_MOVING_FRAMES;
    int left = min(frames, HOLD_COUNT);
    [branch]
    if (was == 0u)
    {
        // One ray against a history says little: only a light that is nowhere around any more counts.
        float2 level = float2(hold_top(tex, px, last, scale, own.x), own.y);
        left = (hold_way(level, HOLD_LONE) < 0) ? 1 : left;
    }
    else
    {
        float2 level = hold_levels(tex, tex_hist, px, shift, last, was, scale, hist_scale, own);
        float up = (max(level.x, level.y) + 1.0e-3f) / (min(level.x, level.y) + 1.0e-3f);
        // A smaller change is followed sooner the larger it is.
        most = lerp(HOLD_MOVING_FRAMES, 8.0f, saturate((up - HOLD_METAL_SOFT) / (HOLD_METAL_GONE - HOLD_METAL_SOFT)));
        left = (up > HOLD_METAL_GONE) ? max(left - 5, 1) : left;
        left = (hold_way(level, HOLD_GONE) < 0) ? min(left, 2) : left;
    }
    return beside ? min(left, HOLD_BESIDE) : left;
}

#else

// The stored value of a whole history with `run` frames in a row brighter (above 0) or darker (below 0), and back.
int hold_store(int run)
{
    int kept = clamp(run, 1 - HOLD_DOWN, HOLD_UP - 1);
    return HOLD_WHOLE + ((kept < 0) ? (HOLD_UP - 1 - kept) : kept);
}

int hold_run(int stored)
{
    int past = max(stored - HOLD_WHOLE, 0);
    return (past >= HOLD_UP) ? (HOLD_UP - 1 - past) : past;
}

// With none of the reprojection's four pixels like this surface: the best like pixel of each quarter of the six by six
// around them (x: left, right; y: upper, lower), with its score as its weight. Only while the camera rests: what a
// moving one has just uncovered must not take the light of what stood in front of it.
bool hold_search(Texture2D<float> tex_prev_z, Texture2D<float4> tex_prev_n, Texture2D<uint> tex_prev_meta, int2 base,
                 float2 at, int2 last, float z, float3 n, uint cls, float reject_scale, float depth_bias,
                 out int4 found_x, out int4 found_y, out float4 found_w, out uint4 found_meta)
{
    found_x = clamp(base.x, 0, last.x);
    found_y = clamp(base.y, 0, last.y);
    found_w = 0.0f;
    found_meta = 0u;
    float inv_z = 1.0f / max(1.0e-5f, z);
    [loop]
    for (int oy = -2; oy <= 3; oy++)
    {
        [loop]
        for (int ox = -2; ox <= 3; ox++)
        {
            int2 p = base + int2(ox, oy);
            [branch]
            if (all(p >= 0) && all(p < last))
            {
                float d = abs(tex_prev_z.Load(int3(p, 0)));
                uint m = tex_prev_meta.Load(int3(p, 0));
                float dz = d - z;
                float rel = min(abs(dz), abs(dz + depth_bias)) * inv_z;
                float2 off = float2(p) - at;
                uint count = m & 15u;
                float frames = (count >= (uint)HOLD_WHOLE) ? float(HOLD_COUNT) : float(count);
                float score = (1.0f - saturate(rel * reject_scale)) * (1.0f + frames) / (1.0f + dot(off, off));
                bool4 quarter = (int4(0, 1, 2, 3) == (((ox >= 1) ? 1 : 0) + ((oy >= 1) ? 2 : 0)));
                float best = dot(select(quarter, found_w, 0.0f), 1.0f);
                [branch]
                if (d != 0.0f && (m >> 6u) == cls && score > best)
                {
                    float3 there = decode_oct_signed(mad(tex_prev_n.Load(int3(p, 0)).xy, 2.0f, -1.0f));
                    score *= (dot(there, n) >= 0.75f) ? 1.0f : HOLD_TIER;
                    if (score > best)
                    {
                        found_w = select(quarter, score, found_w);
                        found_x = select(quarter, p.x, found_x);
                        found_y = select(quarter, p.y, found_y);
                        found_meta = select(quarter, m, found_meta);
                    }
                }
            }
        }
    }
    return any(found_w > 0.0f);
}

// The four values of a history: of the reprojection's four pixels, or of the four the search found.
void hold_taps(Texture2D<float4> tex, float2 gather_uv, bool spread, int4 x, int4 y, out float4 r, out float4 g, out float4 b)
{
    [branch]
    if (spread)
    {
        float3 t0 = tex.Load(int3(x.x, y.x, 0)).xyz;
        float3 t1 = tex.Load(int3(x.y, y.y, 0)).xyz;
        float3 t2 = tex.Load(int3(x.z, y.z, 0)).xyz;
        float3 t3 = tex.Load(int3(x.w, y.w, 0)).xyz;
        r = float4(t0.x, t1.x, t2.x, t3.x);
        g = float4(t0.y, t1.y, t2.y, t3.y);
        b = float4(t0.z, t1.z, t2.z, t3.z);
    }
    else
    {
        r = tex.GatherRed(s1, gather_uv);
        g = tex.GatherGreen(s1, gather_uv);
        b = tex.GatherBlue(s1, gather_uv);
    }
}

// The mean of the new matte light over this pixel and the neighbours in `like`, in the blend's space.
float3 hold_mean(Texture2D<float4> tex, int2 px, int2 last, uint like, float scale, float3 own)
{
    float3 sum = hold_comp(own);
    float n = 1.0f;
    [unroll]
    for (uint i = 0u; i < HOLD_NEAR; i++)
    {
        [branch]
        if (((like >> i) & 1u) != 0u)
        {
            sum += hold_comp(tex.Load(int3(clamp(px + HOLD_OFFS[i], int2(0, 0), last), 0)).xyz * scale);
            n += 1.0f;
        }
    }
    return hold_expand(sum / n);
}

// The same of the glossy light or the light through leaves, in the space those are blended in (`own` is in it
// already), over the neighbours that have such a light at all.
float3 hold_fill(Texture2D<float4> tex, int2 px, int2 last, uint like, float scale, float tm_scale, float3 own)
{
    float3 sum = own;
    float n = 1.0f;
    [unroll]
    for (uint i = 0u; i < HOLD_NEAR; i++)
    {
        float3 c = tex.Load(int3(clamp(px + HOLD_OFFS[i], int2(0, 0), last), 0)).xyz * scale;
        bool ok = ((like >> i) & 1u) != 0u && (c.x + c.y + c.z) > 0.0f;
        sum += ok ? c / mad(tm_scale, rec709_luma(c), 1.0f) : 0.0f;
        n += ok ? 1.0f : 0.0f;
    }
    return sum / n;
}

// pack_rgb9e5, up or down by the remainder against `u` instead of to the nearest step.
uint hold_pack(float3 c, float u)
{
    float3 cl = clamp(c, 0.0f, asfloat(0x477f8000u));
    float m = max(max(asfloat(0x37800000u), cl.x), max(cl.y, cl.z));
    float bias = asfloat((asuint(m) + 0x07804000u) & 0x7f800000u);
    float step = bias * 1.1920929e-07f;
    return pack_rgb9e5(min(max(mad(u - 0.5f, step, cl), 0.0f), 511.25f * step));
}

#endif
#endif
