// xiaohu-dxc: -Gis
// 34fb51b8a0312e82.compute.hlsl — CS_ScreenProbes_TemporalResolve.
// Hand-written native SM 6.6 Wave32 replacement derived from the original program.
//
// Interface (exact match to translation):
//   user data b0 space0: 8 dwords (ud[1].x = table 0, ud[1].y = table 1)
//   t252 space1: view table slot lists (SLOT_TABLES)
//   t253 space1: per-slot raw buffer view shifts (SLOT_SHIFTS)
//   s0..s1 space0: immediate samplers (s0 point clamp, s1 linear clamp)
//   [numthreads(8, 4, 1)] (32 lanes = 1 native Wave32)
//
// Built twice more with XIAOHU_GI_HOLD 1 and 2 (`gi-hold-metal/`, `gi-hold-all/`), read only with `XIAOHU_GI_HOLD`: a
// longer memory for the indirect light, see gi_hold.hlsli. Without the define not a line of it is here.

#include "view_heap_layout.hlsli"
#include "radeon_floats.hlsli"
#include "list_words.hlsli"

XIAOHU_USER_DATA(ud, 2)

XIAOHU_TABLE_LISTS(table_lists)
ByteAddressBuffer view_shifts : register(t253, space1);

SamplerState s0 : register(s0, space0);
SamplerState s1 : register(s1, space0);

static const uint MAX_BYTE = 2147483584u;

uint list_word(uint table_base, uint byte_off)
{
#ifdef XIAOHU_RADEON_FLOATS
    // (every offset is a multiple of 32, and the place of a word is below 2^30: no limit needed)
    return table_lists.Load(((table_base >> 5u) << 2u) + (byte_off >> 3u));
#else
    return table_lists.Load(min(((table_base + byte_off) >> 5u) << 2u, MAX_BYTE));
#endif
}

uint table_slot(uint table_base, uint byte_off)
{
    return min(list_word(table_base, byte_off), NULL_SLOT);
}

void open_cbv(uint raw_word, out ByteAddressBuffer buf, out uint base)
{
    bool is_heap = (raw_word >> 31u) != 0u;
    base = is_heap ? (raw_word << 4u) : 0u;
    uint slot = min(is_heap ? HEAP_VIEW_SLOT : raw_word, NULL_SLOT);
    buf = ResourceDescriptorHeap[slot];
}

void open_raw(uint raw_word, out ByteAddressBuffer buf, out uint shift)
{
    bool is_heap = (raw_word >> 31u) != 0u;
    uint slot = min(is_heap ? HEAP_VIEW_SLOT : raw_word, NULL_SLOT);
    buf = ResourceDescriptorHeap[slot];
    uint shift_idx = is_heap ? 0u : raw_word;
    uint table_shift = view_shifts.Load(min(min(shift_idx, 2097151u) << 2u, MAX_BYTE));
    uint heap_off = (raw_word << 4u) | ((raw_word >> 26u) & 12u);
    shift = is_heap ? heap_off : table_shift;
}

uint raw_off(uint base, uint off)
{
    uint s = off + base;
    return min((s < base) ? off : s, MAX_BYTE);
}

#ifdef XIAOHU_RADEON_FLOATS
// The plain product (radeon_floats.hlsli): the factors are finite, or zero times them ends in zero all the same.
float lmul(float a, float b) { return a * b; }
float3 lmul3(float a, float3 b) { return a * b; }
// (the correction is of the last place, for a card whose own reciprocal is not the console's)
float rcp_rounded(float a) { return 1.0f / a; }
#else
float lmul(float a, float b)
{
    return ((asuint(a) & 0x7f800000u) == 0u || (asuint(b) & 0x7f800000u) == 0u) ? 0.0f : (a * b);
}

float3 lmul3(float a, float3 b)
{
    bool za = (asuint(a) & 0x7f800000u) == 0u;
    bool3 zb = (asuint(b) & 0x7f800000u) == 0u;
    return select(or(bool3(za, za, za), zb), float3(0.0f, 0.0f, 0.0f), a * b);
}

// Exact translator Lower::rcp_rounded: moves host 1/a to the correctly rounded reciprocal
// for normal exponents 1..=251 (leaves zero/denorm/Inf/NaN and exp > 251 untouched).
float rcp_rounded(float a)
{
    uint ab = asuint(a);
    uint r0 = asuint(1.0f / a);
    uint ma = (ab & 0x7fffffu) | 0x800000u;
    uint e1 = ((ab >> 23u) & 255u) - 1u;
    bool normal = e1 <= 250u;
    uint mr = (r0 & 0x7fffffu) | 0x800000u;
    int  d  = asint(ma * mr);
    float inv = (asfloat(r0 & 0x7fffffffu) * asfloat(ab & 0x7f800000u)) * asfloat(0x34000000u);
    int  off = (int)round((float)d * inv);
    uint rb  = r0 - asuint(off);
    uint mr1 = (rb & 0x7fffffu) | 0x800000u;
    int  d2  = asint((ma * mr1) << 1u);
    int  ima = asint(ma);
    uint down = select(d2 > ima, 1u, 0u);
    uint up   = select(d2 < -ima, 1u, 0u);
    uint rb2  = (rb - down) + up;
    return asfloat(select(normal, rb2, r0));
}
#endif

float dot4_gath(float4 v, float4 w)
{
    // Exact orig order: TR(.z) -> TL(.w) -> BR(.y) -> BL(.x)
    return mad(v.x, w.x, mad(v.y, w.y, mad(v.w, w.w, lmul(v.z, w.z))));
}

float2 frac_exact(float2 x)
{
    float2 f = frac(x);
#ifdef XIAOHU_RADEON_FLOATS
    return f; // (a Radeon's own instruction is the console's: never 1)
#else
    return select(f >= 1.0f, asfloat(0x3f7fffffu), f);
#endif
}

float rec709_luma(float3 c)
{
    return mad(asfloat(0x3d93a92au), c.z,
           mad(asfloat(0x3e59999au), c.x,
               asfloat(0x3f372474u) * c.y));
}

// Bit-exact console RGB9E5 encoder (0x1208..0x1280 / 0x1684..0x16fc / 0x1ac4..0x1b34).
uint pack_rgb9e5(float3 c)
{
    float3 cl = clamp(c, 0.0f, asfloat(0x477f8000u)); // 65408.0f
    float m = max(max(asfloat(0x37800000u), cl.x), max(cl.y, cl.z));
    uint exp_bits = (asuint(m) + 0x07804000u) & 0x7f800000u;
    float bias = asfloat(exp_bits);
    uint r = asuint(bias + cl.x) & 0x1ffu;
    uint g = asuint(bias + cl.y) & 0x1ffu;
    uint b = asuint(bias + cl.z) & 0x1ffu;
    uint e = (exp_bits << 4u) + 0x10000000u;
    return e | (b << 18u) | (g << 9u) | r;
}

// Decode octahedral normal from signed [-1, 1]^2 (matches 0x0378..0x042c and 0x079c..0x0804).
float3 decode_oct_signed(float2 oct)
{
    float nz = (1.0f - abs(oct.x)) - abs(oct.y);
    float t = saturate(-nz);
    float nx = oct.x + select(oct.x >= 0.0f, -t, t);
    float ny = oct.y + select(oct.y >= 0.0f, -t, t);
    float inv_len = rsqrt(mad(nz, nz, mad(nx, nx, ny * ny)));
    return lmul3(inv_len, float3(nx, ny, nz));
}

// Encode unit normal to octahedral [0, 1]^2 (matches 0x12d8..0x1430).
float2 encode_oct_unorm(float3 n)
{
    float inv_l1 = rcp((abs(n.y) + abs(n.x)) + abs(n.z));
    float neg_z = saturate(lmul(n.z, -inv_l1));
    float ox_s = lmul(n.x, inv_l1);
    float oy_s = lmul(n.y, inv_l1);
    float ox = mad(n.x, inv_l1, (ox_s >= 0.0f) ? neg_z : -neg_z);
    float oy = mad(n.y, inv_l1, (oy_s >= 0.0f) ? neg_z : -neg_z);
    return mad(float2(ox, oy), 0.5f, 0.5f);
}

void clear_inactive_pixel(
    uint table1,
    uint2 px,
    bool diff_rgb9e5,
    float sky_depth)
{
    if (diff_rgb9e5)
    {
        RWTexture2D<uint> out_diff_p = ResourceDescriptorHeap[table_slot(table1, 0x2e0u)];
        RWTexture2D<uint> out_spec2_p = ResourceDescriptorHeap[table_slot(table1, 0x280u)];
        out_diff_p[px] = 0u;
        out_spec2_p[px] = 0u;
    }
    else
    {
        RWTexture2D<float4> out_diff_u = ResourceDescriptorHeap[table_slot(table1, 0x2c0u)];
        RWTexture2D<float4> out_spec2_u = ResourceDescriptorHeap[table_slot(table1, 0x2a0u)];
        out_diff_u[px] = 0.0f;
        out_spec2_u[px] = 0.0f;
    }

    RWTexture2D<float4> out_depth = ResourceDescriptorHeap[table_slot(table1, 0x200u)];
    RWTexture2D<float4> out_norm = ResourceDescriptorHeap[table_slot(table1, 0x240u)];
    out_depth[px] = sky_depth;
    out_norm[px] = 0.0f;
}

void eval_temporal_tap(
    bool first_tap,
    int2 tc,
    int2 max_coord,
    float bili_w,
    float abs_prev_z,
    float2 prev_oct_unorm,
    uint prev_meta,
    float lin_z,
    float inv_lin_z,
    float depth_bias,
    float depth_reject_scale,
    float normal_weight_en,
    float motion_norm_bias,
    float motion_fast,
    float3 cur_n,
    uint mat_class,
    out float tap_w,
    out float tap_rough,
    inout float w_sum,
    inout float frames_sum,
    inout float damp_sum,
    inout float max_norm_conf)
{
    tap_w = 0.0f;
    tap_rough = 0.0f;
    if (tc.x < 0 || tc.y < 0 || tc.x >= max_coord.x || tc.y >= max_coord.y || abs_prev_z == 0.0f)
    {
        return;
    }

    float dz = abs_prev_z - lin_z;
    float rel_z = min(lmul(abs(dz), inv_lin_z), lmul(abs(dz + depth_bias), inv_lin_z));
    uint prev_class = prev_meta >> 6u;
    tap_rough = float((prev_meta >> 4u) & 3u) * asfloat(0x3eaaaaabu);
    float prev_frames = float(prev_meta & 15u);

    float reject = (prev_class == mat_class) ? saturate(lmul(rel_z, depth_reject_scale)) : 1.0f;

    if (normal_weight_en > 0.0f)
    {
        float3 prev_n = decode_oct_signed(mad(prev_oct_unorm, 2.0f, -1.0f));
        float ndot = mad(prev_n.z, cur_n.z, mad(prev_n.x, cur_n.x, lmul(prev_n.y, cur_n.y)));
        if ((mat_class - 1u) < 2u)
        {
            float nc = saturate((ndot + (0.01f - motion_norm_bias)) * 100.0f);
            max_norm_conf = max(max_norm_conf, nc);
        }
        else
        {
            max_norm_conf = 1.0f;
        }
        if (ndot < 0.75f)
        {
            reject = 1.0f;
        }
    }

    float one_minus_reject = 1.0f - reject;
    float tw = lmul(bili_w, one_minus_reject);
    float damp = mad(-0.5f * saturate(64.0f * rel_z), motion_fast, 1.0f);
    tap_w = tw;
    w_sum = first_tap ? tw : mad(bili_w, one_minus_reject, w_sum);
    frames_sum = mad(tw, prev_frames, frames_sum);
    damp_sum = mad(damp, tw, damp_sum);
}

#ifdef XIAOHU_GI_HOLD
#include "gi_hold.hlsli"
#endif

#ifdef XIAOHU_RADEON_FLOATS
// eval_temporal_tap for the four at once, without branches. In the order TL, TR, BL, BR: a pixel that does not count
// has the weight zero, and adding it changes no sum.
void eval_temporal_taps(
    int2 tc,
    int2 max_coord,
    float2 f,
    float4 abs_prev_z,
    float4 prev_nx,
    float4 prev_ny,
    uint4 prev_meta,
    float lin_z,
    float inv_lin_z,
    float depth_bias,
    float depth_reject_scale,
    float normal_weight_en,
    float motion_norm_bias,
    float motion_fast,
    float3 cur_n,
    uint mat_class,
    out float4 tap_w,
    out float4 tap_rough,
    out float w_sum,
    out float frames_sum,
    out float damp_sum,
    out float max_norm_conf)
{
    bool x0 = tc.x >= 0 && tc.x < max_coord.x;
    bool x1 = tc.x + 1 >= 0 && tc.x + 1 < max_coord.x;
    bool y0 = tc.y >= 0 && tc.y < max_coord.y;
    bool y1 = tc.y + 1 >= 0 && tc.y + 1 < max_coord.y;
    bool4 counts = and(bool4(x0 && y0, x1 && y0, x0 && y1, x1 && y1), abs_prev_z != 0.0f);

    float4 dz = abs_prev_z - lin_z;
    float4 rel_z = min(abs(dz), abs(dz + depth_bias)) * inv_lin_z;
    tap_rough = float4((prev_meta >> 4u) & 3u) * asfloat(0x3eaaaaabu);
    float4 reject = select((prev_meta >> 6u) == mat_class, saturate(rel_z * depth_reject_scale), 1.0f);

    // (without the test of the directions nothing is held against a pixel, as the title has it)
    max_norm_conf = 1.0f;
    if (normal_weight_en > 0.0f)
    {
        float4 ox = mad(prev_nx, 2.0f, -1.0f);
        float4 oy = mad(prev_ny, 2.0f, -1.0f);
        float4 nz = (1.0f - abs(ox)) - abs(oy);
        float4 t = saturate(-nz);
        ox += select(ox >= 0.0f, -t, t);
        oy += select(oy >= 0.0f, -t, t);
        float4 inv_len = rsqrt(mad(nz, nz, mad(ox, ox, oy * oy)));
        float4 ndot = mad(inv_len * nz, cur_n.z, mad(inv_len * ox, cur_n.x, (inv_len * oy) * cur_n.y));
        float4 nc = select(counts, 1.0f, 0.0f);
        if ((mat_class - 1u) < 2u)
        {
            nc *= saturate((ndot + (0.01f - motion_norm_bias)) * 100.0f);
        }
        max_norm_conf = max(max(nc.x, nc.y), max(nc.z, nc.w));
        reject = select(ndot < 0.75f, 1.0f, reject);
    }

    float2 omf = 1.0f - f;
    float4 bili_w = float4(omf.x * omf.y, f.x * omf.y, omf.x * f.y, f.x * f.y);
    float4 one_minus_reject = select(counts, 1.0f - reject, 0.0f);
    tap_w = bili_w * one_minus_reject;
    float4 damp = mad(-0.5f * saturate(64.0f * rel_z), motion_fast, 1.0f);
    float4 prev_frames = float4(prev_meta & 15u);
    w_sum = mad(bili_w.w, one_minus_reject.w, mad(bili_w.z, one_minus_reject.z, mad(bili_w.y, one_minus_reject.y, tap_w.x)));
    frames_sum = mad(tap_w.w, prev_frames.w, mad(tap_w.z, prev_frames.z, mad(tap_w.y, prev_frames.y, tap_w.x * prev_frames.x)));
    damp_sum = mad(damp.w, tap_w.w, mad(damp.z, tap_w.z, mad(damp.y, tap_w.y, damp.x * tap_w.x)));
}
#endif

[WaveSize(32)]
[numthreads(8, 4, 1)]
void main(uint3 dtid : SV_DispatchThreadID)
{
    uint table0 = ud[1].x;
    uint table1 = ud[1].y;
    uint2 px = dtid.xy;

    // Table 1 +0x380 CBV: dimensions and resolve parameters.
    ByteAddressBuffer cb1;
    uint cb1_base;
    open_cbv(list_word(table1, 0x380u), cb1, cb1_base);

    float4 dims = asfloat(cb1.Load4(min(cb1_base + 0x010u, MAX_BYTE)));
    float2 max_f = dims.xy - 1.0f;
    if (float(px.x) > max_f.x || float(px.y) > max_f.y)
    {
        return;
    }

    // Table 1 +0x000 raw buffer (camera linearize, ray reconstruct, sky depth sentinel, MV scale).
    ByteAddressBuffer buf_t1_0;
    uint shift_t1_0;
    open_raw(list_word(table1, 0x000u), buf_t1_0, shift_t1_0);

    // Table 0 +0xf00 CBV (tonemap scale at 0x90, RGB9E5 flag at 0x2a0).
    ByteAddressBuffer cb0_f00;
    uint cb0_f00_base;
    open_cbv(list_word(table0, 0xf00u), cb0_f00, cb0_f00_base);

    uint4 c020 = cb1.Load4(min(cb1_base + 0x020u, MAX_BYTE));
    bool temporal_en = (c020.x != 0u);
    bool diff_rgb9e5 = (c020.w != 0u);
    bool spec_rgb9e5 = (cb0_f00.Load(min(cb0_f00_base + 0x2a0u, MAX_BYTE)) != 0u);

    // Scene depth check (table 0 +0xac0) and optional 16x16 tile skip mask (table 0 +0xf60, +0x700).
    Texture2D<float> tex_depth = ResourceDescriptorHeap[table_slot(table0, 0xac0u)];
    float raw_depth = tex_depth.Load(int3(px, 0));
    bool do_clear = (raw_depth == 0.0f);
    if (!do_clear)
    {
        ByteAddressBuffer cb0_f60;
        uint cb0_f60_base;
        open_cbv(list_word(table0, 0xf60u), cb0_f60, cb0_f60_base);
        uint2 skip_flags = cb0_f60.Load2(min(cb0_f60_base + 0x9d8u, MAX_BYTE));
        if (skip_flags.x != 0u && skip_flags.y != 0u)
        {
            Texture2D<uint> tex_tile_skip = ResourceDescriptorHeap[table_slot(table0, 0x700u)];
            do_clear = (tex_tile_skip.Load(int3(px >> 4u, 0)) != 0u);
        }
    }
    if (do_clear)
    {
        float sky_depth = asfloat(buf_t1_0.Load(raw_off(shift_t1_0, 0x038u)));
        clear_inactive_pixel(table1, px, diff_rgb9e5, sky_depth);
        return;
    }

    float py_h = float(px.y) + 0.5f;
#ifdef XIAOHU_RADEON_FLOATS
    float uv_y = dims.w * py_h;
#else
    float uv_y = ((asuint(py_h) & 0x7f800000u) == 0u) ? 0.0f : (dims.w * py_h);
#endif
    float2 uv = saturate(float2(lmul(dims.z, float(px.x) + 0.5f), uv_y));

    // Current G-buffer & gather inputs.
    Texture2D<float4> tex_cur_norm = ResourceDescriptorHeap[table_slot(table1, 0x040u)];
    Texture2D<uint4> tex_cur_meta = ResourceDescriptorHeap[table_slot(table1, 0x0c0u)];
    Texture2D<uint4> tex_gb_flags = ResourceDescriptorHeap[table_slot(table0, 0x740u)];
    Texture2D<float4> tex_cur_diff = ResourceDescriptorHeap[table_slot(table1, 0x1e0u)];

    ByteAddressBuffer buf_pre_exp;
    uint shift_t0_2e0;
    open_raw(list_word(table0, 0x2e0u), buf_pre_exp, shift_t0_2e0);
    float2 pre_exp = asfloat(buf_pre_exp.Load2(min(shift_t0_2e0, MAX_BYTE)));

    float3 cur_n_raw = tex_cur_norm.Load(int3(px, 0)).xyz;
    uint cur_meta_in = tex_cur_meta.Load(int3(px, 0)).x;
    uint gb_flags = tex_gb_flags.Load(int3(px, 0)).y;
    float3 cur_diff = lmul3(pre_exp.x, tex_cur_diff.Load(int3(px, 0)).xyz);

    // Decode 12-bit packed octahedral normal.
    uint3 n_u8 = uint3(cur_n_raw * 255.0f);
    uint n_p24 = (n_u8.z << 16u) | (n_u8.y << 8u) | n_u8.x;
    float2 cur_oct_s = mad(asfloat(0x3a000801u), float2(float(n_p24 & 0xfffu), float((n_p24 >> 12u) & 0xfffu)), -1.0f);
    float3 cur_n = decode_oct_signed(cur_oct_s);

    float cur_spec_bucket = float((cur_meta_in >> 4u) & 7u);
    float cur_roughness = cur_spec_bucket * asfloat(0x3e124925u);
    float cur_flag_bit7 = (((cur_meta_in >> 7u) & 1u) == 1u) ? 0.0f : 1.0f;
    float cur_hist_weight = float(cur_meta_in & 15u) * asfloat(0x3d888889u);

    uint gb_low3 = gb_flags & 7u;
    uint gb_low2 = gb_flags & 3u;
    bool is_mat1 = (gb_low2 == 1u);
    uint mat_class;
    if (is_mat1)
    {
        mat_class = 1u;
    }
    else if (gb_low3 == 2u)
    {
        mat_class = 2u;
    }
    else if (gb_low3 == 3u || ((gb_flags >> 6u) & 1u) == 1u)
    {
        mat_class = 3u;
    }
    else
    {
        mat_class = 0u;
    }

    // Linearize depth and reconstruct camera-space position (buf_t1_0 0x08..0x34).
    float4 t1_08 = asfloat(buf_t1_0.Load4(raw_off(shift_t1_0, 0x008u))); // s8, s9, s10, s11
    float4 t1_18 = asfloat(buf_t1_0.Load4(raw_off(shift_t1_0, 0x018u))); // s12, s13, s14, s15
    float4 t1_28 = asfloat(buf_t1_0.Load4(raw_off(shift_t1_0, 0x028u))); // s16, s17, s18, s19

    float lin_z = lmul(t1_08.x, rcp((t1_08.y + 1.0f) - raw_depth));
    float ndc_x = mad(uv.x, 2.0f, -1.0f);
    float ndc_y = mad(uv.y, -2.0f, 1.0f);
    float3 cam_pos;
    cam_pos.x = lmul(lin_z, mad(t1_08.z, ndc_x, mad(t1_08.w, ndc_y, t1_18.x)));
    cam_pos.y = lmul(lin_z, mad(t1_18.y, ndc_x, mad(t1_18.z, ndc_y, t1_18.w)));
    cam_pos.z = lmul(lin_z, mad(t1_28.x, ndc_x, mad(t1_28.y, ndc_y, t1_28.z)));

    // Motion vector reprojection (table 0 +0x820, buf_t1_0 0x4c..0x50).
    Texture2D<float4> tex_mv = ResourceDescriptorHeap[table_slot(table0, 0x820u)];
    float2 mv = tex_mv.SampleLevel(s0, uv, 0.0f).xy;
    float2 mv_scale = asfloat(buf_t1_0.Load2(raw_off(shift_t1_0, 0x04cu)));
    float2 prev_uv = mad(mv_scale, mv, uv);
    float2 prev_pix_f = mad(dims.xy, prev_uv, -0.5f);
    float2 gather_uv = float2(lmul(dims.z, floor(prev_pix_f.x) + 1.0f), lmul(dims.w, floor(prev_pix_f.y) + 1.0f));

    // Previous exposure scale (table 0 +0x4c0).
    ByteAddressBuffer buf_prev_exp;
    uint shift_t0_4c0;
    open_raw(list_word(table0, 0x4c0u), buf_prev_exp, shift_t0_4c0);

    // Temporal accumulation state.
    float4 tap_w = 0.0f; // x=TL(.w), y=TR(.z), z=BL(.x), w=BR(.y)
    float4 prev_depth_raw = 0.0f; // signed GatherRed from prevDepth
    float blend_alpha = 0.0f;
    float spec_hist_factor = 1.0f;
    int hist_frames = 1;
    float neg_max_prev_depth = -0.0f;

#ifdef XIAOHU_GI_HOLD
    const int2 hold_px = int2(px);
    const int2 hold_last = int2(max_f);
    const float hold_rough = cur_hist_weight;
    uint hold_lights = 0u;       // the lights this pixel has: 4 the glossy one, 8 the one through leaves
    bool hold_still = false;     // the surface does not move by itself, and there is a history
    float hold_exp = 0.0f;       // the history's exposure
#if XIAOHU_GI_HOLD == 1
    bool hold_smooth = false;    // the glossy light is held here
    int hold_left = 1;
    float hold_most = 1.0f;
#else
    bool hold_rests = true;
    bool hold_spread = false;    // hold_search's pixels stand in for the reprojection's
    int4 hold_x = 0;
    int4 hold_y = 0;
    uint hold_like = 0u;
    int hold_stored = 1;
    float hold_blend = 0.0f;     // the blend of the half-size picture and of what is not held
#endif
#endif

    float2 prev_ndc = mad(prev_uv, float2(2.0f, -2.0f), float2(-1.0f, 1.0f));
    if (temporal_en && abs(prev_ndc.x) < 1.0f && abs(prev_ndc.y) < 1.0f)
    {
        Texture2D<float> tex_prev_depth = ResourceDescriptorHeap[table_slot(table1, 0x020u)];
        Texture2D<float4> tex_prev_norm = ResourceDescriptorHeap[table_slot(table1, 0x1c0u)];
        Texture2D<uint> tex_prev_meta = ResourceDescriptorHeap[table_slot(table1, 0x080u)];

        prev_depth_raw = tex_prev_depth.GatherRed(s0, gather_uv);
        float4 prev_nx = tex_prev_norm.GatherRed(s0, gather_uv);
        float4 prev_ny = tex_prev_norm.GatherGreen(s0, gather_uv);
        uint4 prev_meta = tex_prev_meta.GatherRed(s0, gather_uv);

        // Reproject camera-space position through previous VP (table 1 +0x360 at 0x1a0..0x1dc).
        ByteAddressBuffer cb_vp;
        uint cb_vp_base;
        open_cbv(list_word(table1, 0x360u), cb_vp, cb_vp_base);
        float4 m0 = asfloat(cb_vp.Load4(min(cb_vp_base + 0x1a0u, MAX_BYTE)));
        float4 m1 = asfloat(cb_vp.Load4(min(cb_vp_base + 0x1b0u, MAX_BYTE)));
        float4 m2 = asfloat(cb_vp.Load4(min(cb_vp_base + 0x1c0u, MAX_BYTE)));
        float4 m3 = asfloat(cb_vp.Load4(min(cb_vp_base + 0x1d0u, MAX_BYTE)));

        float clip_x = mad(m2.x, cam_pos.z, mad(m1.x, cam_pos.y, lmul(m0.x, cam_pos.x))) + m3.x;
        float clip_y = mad(m2.y, cam_pos.z, mad(m1.y, cam_pos.y, lmul(m0.y, cam_pos.x))) + m3.y;
        float clip_w = mad(m2.w, cam_pos.z, mad(m1.w, cam_pos.y, lmul(m0.w, cam_pos.x))) + m3.w;
        float inv_cw = RADEON_HELD(rcp(clip_w));

        float2 duv;
        duv.x = mad(-0.5f, lmul(clip_x, inv_cw), prev_uv.x - 0.5f);
        duv.y = prev_uv.y - mad(lmul(clip_y, inv_cw), -0.5f, 0.5f);
        float motion_len = sqrt(mad(duv.y, duv.y, duv.x * duv.x));
        float motion_fast = saturate(motion_len * asfloat(0x4479ffffu));

#ifdef XIAOHU_GI_HOLD
        // How far this point went over the picture since the last frame by the camera, and by itself, in pixels.
        float2 view_step = (prev_uv - duv - uv) * dims.xy;
        float2 own_step = duv * dims.xy;
        hold_still = dot(own_step, own_step) < HOLD_OWN * HOLD_OWN;
        bool view_rests = dot(view_step, view_step) < HOLD_VIEW * HOLD_VIEW;
        int2 hold_shift = view_rests ? int2(0, 0) : int2(round(prev_pix_f - float2(px)));
        Texture2D<uint4> tex_hold_lights = ResourceDescriptorHeap[table_slot(table1, 0x100u)];
        hold_lights = tex_hold_lights.Load(int3(px, 0)).y;
        // A metre at this depth in pixels: the view ray's change over one row, times the depth, is what a pixel covers.
        float hold_metre = 1.0f / max(2.0f * dims.w * length(float3(t1_08.w, t1_18.z, t1_28.y)) * lin_z, 1.0e-5f);
#endif

        float4 abs_z = abs(prev_depth_raw);
        float max_abs_prev_z = max(max(abs_z.w, abs_z.z), max(abs_z.x, abs_z.y));

        float depth_reject_scale = (motion_fast > 0.5f)
            ? asfloat(cb1.Load(min(cb1_base + 0x108u, MAX_BYTE)))
            : asfloat(cb1.Load(min(cb1_base + 0x07cu, MAX_BYTE)));
        uint4 c084 = cb1.Load4(min(cb1_base + 0x084u, MAX_BYTE)); // maxHistA, maxHistB, normalWeightEn, ...
        float normal_weight_en = asfloat(c084.z);
        float depth_bias = asfloat(cb1.Load(min(cb1_base + 0x10cu, MAX_BYTE)));
        float motion_norm_bias = normal_weight_en * saturate(motion_len * 250.0f);

        int2 base_i = int2(prev_pix_f);
        int2 max_i = int2(max_f);
        float2 f = frac_exact(prev_pix_f);
        float2 omf = 1.0f - f;
        float inv_lin_z = rcp(max(asfloat(0x3727c5acu), lin_z));

        float w_sum = 0.0f;
        float frames_sum = 0.0f;
        float damp_sum = 0.0f;
        float max_norm_conf = 0.0f;
        float4 tap_rough = 0.0f;

#ifdef XIAOHU_RADEON_FLOATS
        eval_temporal_taps(base_i, max_i, f, abs_z.wzxy, prev_nx.wzxy, prev_ny.wzxy, prev_meta.wzxy, lin_z, inv_lin_z, depth_bias,
            depth_reject_scale, normal_weight_en, motion_norm_bias, motion_fast, cur_n, mat_class,
            tap_w, tap_rough, w_sum, frames_sum, damp_sum, max_norm_conf);
#else
        // Gather order: .w = TL(0,0), .z = TR(1,0), .x = BL(0,1), .y = BR(1,1).
        eval_temporal_tap(true, base_i + int2(0, 0), max_i, omf.x * omf.y, abs_z.w, float2(prev_nx.w, prev_ny.w), prev_meta.w,
            lin_z, inv_lin_z, depth_bias, depth_reject_scale, normal_weight_en, motion_norm_bias, motion_fast, cur_n, mat_class,
            tap_w.x, tap_rough.x, w_sum, frames_sum, damp_sum, max_norm_conf);
        eval_temporal_tap(false, base_i + int2(1, 0), max_i, f.x * omf.y, abs_z.z, float2(prev_nx.z, prev_ny.z), prev_meta.z,
            lin_z, inv_lin_z, depth_bias, depth_reject_scale, normal_weight_en, motion_norm_bias, motion_fast, cur_n, mat_class,
            tap_w.y, tap_rough.y, w_sum, frames_sum, damp_sum, max_norm_conf);
        eval_temporal_tap(false, base_i + int2(0, 1), max_i, omf.x * f.y, abs_z.x, float2(prev_nx.x, prev_ny.x), prev_meta.x,
            lin_z, inv_lin_z, depth_bias, depth_reject_scale, normal_weight_en, motion_norm_bias, motion_fast, cur_n, mat_class,
            tap_w.z, tap_rough.z, w_sum, frames_sum, damp_sum, max_norm_conf);
        eval_temporal_tap(false, base_i + int2(1, 1), max_i, f.x * f.y, abs_z.y, float2(prev_nx.y, prev_ny.y), prev_meta.y,
            lin_z, inv_lin_z, depth_bias, depth_reject_scale, normal_weight_en, motion_norm_bias, motion_fast, cur_n, mat_class,
            tap_w.w, tap_rough.w, w_sum, frames_sum, damp_sum, max_norm_conf);
#endif

#if XIAOHU_GI_HOLD == 2
        hold_rests = view_rests;
        // (as tap_w: TL, TR, BL, BR)
        uint4 hold_counts = uint4(prev_meta.w, prev_meta.z, prev_meta.x, prev_meta.y) & 15u;
        [branch]
        if (hold_still && hold_rests && w_sum <= 0.0f && normal_weight_en > 0.0f)
        {
            float4 found_w;
            uint4 found_meta;
            if (hold_search(tex_prev_depth, tex_prev_norm, tex_prev_meta, base_i, prev_pix_f, max_i, lin_z, cur_n, mat_class,
                            depth_reject_scale, depth_bias, hold_x, hold_y, found_w, found_meta))
            {
                hold_spread = true;
                tap_w = found_w;
                w_sum = dot(found_w, 1.0f);
                tap_rough = float4((found_meta >> 4u) & 3u) * asfloat(0x3eaaaaabu);
                hold_counts = found_meta & 15u;
                damp_sum = w_sum;
                max_norm_conf = 1.0f;
                // (only its direction is used, by the test of the view's direction: never a zero length)
                max_abs_prev_z = max(max_abs_prev_z, 1.0f);
            }
        }
#endif

        int hist_avg = 1;
        float no_history = 1.0f;
        float norm_conf_damp = 1.0f;
        if (w_sum > 0.0f)
        {
            float inv_wsum = rcp_rounded(w_sum);
            tap_w *= inv_wsum;
            hist_avg = int(mad(frames_sum, inv_wsum, 0.5f)) + 1;
            // Without a tolerance (GI at Low) no tap compares its surface, and the match stays 0: the history keeps its
            // weight there, as in the translation (`by_hash::LOW_LIGHT_HISTORY`), or each frame would start from nothing.
            norm_conf_damp = damp_sum * inv_wsum;
            if (normal_weight_en > 0.0f)
            {
                norm_conf_damp *= max_norm_conf;
            }
            no_history = 0.0f;
        }
#ifdef XIAOHU_GI_HOLD
        hold_still = hold_still && (no_history < 0.5f);
#endif
#if XIAOHU_GI_HOLD == 2
        // The stored number is no plain count any more, so it cannot be averaged: the pixel with the most weight gives it.
        float top_w = max(max(tap_w.x, tap_w.y), max(tap_w.z, tap_w.w));
        uint hold_was = (tap_w.x == top_w) ? hold_counts.x
            : ((tap_w.y == top_w) ? hold_counts.y : ((tap_w.z == top_w) ? hold_counts.z : hold_counts.w));
        if (no_history < 0.5f)
        {
            hist_avg = (int(hold_was) + 1 >= HOLD_WHOLE) ? HOLD_COUNT : (int(hold_was) + 1);
        }
#endif

#if defined(XIAOHU_RADEON_FLOATS) && !defined(XIAOHU_GI_HOLD)
        // Without a history nothing below is asked: its weight is zero, and one frame is kept.
        bool is_foliage_or_m2 = is_mat1 || (gb_low3 == 2u);
        float3 prev_diff = 0.0f;
        if (w_sum > 0.0f)
        {
            Texture2D<float4> tex_prev_diff = ResourceDescriptorHeap[table_slot(table1, 0x120u)];
            float4 pd_r = tex_prev_diff.GatherRed(s1, gather_uv);
            float4 pd_g = tex_prev_diff.GatherGreen(s1, gather_uv);
            float4 pd_b = tex_prev_diff.GatherBlue(s1, gather_uv);

            // Zero-mask taps with zero weight before multiply (protects against 0 * Inf/NaN).
            float4 w_gath = tap_w.zwyx; // map to Gather (.x=BL, .y=BR, .z=TR, .w=TL)
            bool4 wg_pos = w_gath > 0.0f;
            float prev_exp_scale = asfloat(buf_prev_exp.Load(min(shift_t0_4c0, MAX_BYTE)));
            prev_diff = prev_exp_scale * float3(dot4_gath(select(wg_pos, pd_r, 0.0f), w_gath),
                dot4_gath(select(wg_pos, pd_g, 0.0f), w_gath), dot4_gath(select(wg_pos, pd_b, 0.0f), w_gath));

            // The occlusion's change and the roughness' cut the history's length for a part of the surfaces alone.
            float cap_mod = norm_conf_damp;
            float rough_reject_en = asfloat(cb1.Load(min(cb1_base + 0x0dcu, MAX_BYTE)));
            if ((rough_reject_en > 0.0f) && ((gb_flags & 23u) != 3u) && (gb_low3 != 5u) && (cur_flag_bit7 > 0.0f))
            {
                Texture2D<float4> tex_prev_disocc = ResourceDescriptorHeap[table_slot(table1, 0x0e0u)];
                float4 dis_z = tex_prev_disocc.GatherGreen(s1, uv);
                float4 c200 = asfloat(cb1.Load4(min(cb1_base + 0x200u, MAX_BYTE)));
                float2 df = frac(mad(c200.xy, uv, -0.5f));
                float2 omdf = 1.0f - df;
                float4 dis_rel = abs(dis_z - lin_z) * rcp(max(asfloat(0x3a83126fu), lin_z));
                float4 dis_w = select(dis_rel < asfloat(0x3d4ccccdu),
                    float4(omdf.x * df.y, df.x * df.y, df.x * omdf.y, omdf.x * omdf.y), 0.0f);
                float dis_conf = 1.0f;
                if (any(dis_w > 0.0f))
                {
                    float4 dis_v = tex_prev_disocc.GatherRed(s1, uv);
                    float dis_sum = (dis_w.x + dis_w.y) + (dis_w.z + dis_w.w);
                    float dis_acc = mad(dis_v.z, dis_w.z, mad(dis_v.w, dis_w.w, mad(dis_v.x, dis_w.x, dis_v.y * dis_w.y)));
                    dis_conf = dis_acc * rcp(dis_sum);
                }
                float dis_sq = saturate(dis_conf);
                dis_sq *= dis_sq;
                dis_sq *= dis_sq;

                float2 c0b8 = asfloat(cb1.Load2(min(cb1_base + 0x0b8u, MAX_BYTE)));
                float inv_rr = rcp(c0b8.x - c0b8.y);
                inv_rr = isinf(inv_rr) ? abs(inv_rr) : inv_rr;
                float prev_rough_avg = mad(tap_rough.z, tap_w.z, mad(tap_rough.w, tap_w.w, mad(tap_rough.x, tap_w.x, tap_rough.y * tap_w.y)));
                float rough_f = saturate((abs(cur_roughness - prev_rough_avg) - c0b8.y) * inv_rr);
                float rough_mod = mad(c200.z, cur_roughness - 1.0f, 1.0f);
                cap_mod = dis_sq * norm_conf_damp * rough_f * rough_mod;
            }

            if (is_foliage_or_m2)
            {
                float2 c190 = asfloat(cb1.Load2(min(cb1_base + 0x190u, MAX_BYTE)));
                if (c190.x > 0.0f)
                {
                    cur_hist_weight = mad(c190.y, 1.0f - cur_hist_weight, cur_hist_weight);
                }
            }

            float hist_scale = asfloat(cb1.Load(min(cb1_base + 0x1e8u, MAX_BYTE)));
            spec_hist_factor = hist_scale * cur_hist_weight;
            hist_frames = min(int(max(1.0f, 16.0f * cap_mod * cur_hist_weight * hist_scale)), hist_avg);
        }
#else
        // Gather previous diffuse (table 1 +0x120) and disocclusion depth/conf (table 1 +0x0e0).
        Texture2D<float4> tex_prev_diff = ResourceDescriptorHeap[table_slot(table1, 0x120u)];
        Texture2D<float4> tex_prev_disocc = ResourceDescriptorHeap[table_slot(table1, 0x0e0u)];
#if XIAOHU_GI_HOLD == 2
        float4 pd_r;
        float4 pd_g;
        float4 pd_b;
        hold_taps(tex_prev_diff, gather_uv, hold_spread, hold_x.zwyx, hold_y.zwyx, pd_r, pd_g, pd_b);
#else
        float4 pd_r = tex_prev_diff.GatherRed(s1, gather_uv);
        float4 pd_g = tex_prev_diff.GatherGreen(s1, gather_uv);
        float4 pd_b = tex_prev_diff.GatherBlue(s1, gather_uv);
#endif
        float4 dis_z = tex_prev_disocc.GatherGreen(s1, uv);

        // Zero-mask taps with zero weight before multiply (protects against 0 * Inf/NaN).
        bool4 w_pos = tap_w > 0.0f;
        float4 w_gath = float4(tap_w.z, tap_w.w, tap_w.y, tap_w.x); // map to Gather (.x=BL, .y=BR, .z=TR, .w=TL)
        bool4 wg_pos = bool4(w_pos.z, w_pos.w, w_pos.y, w_pos.x);
        float prev_exp_scale = asfloat(buf_prev_exp.Load(min(shift_t0_4c0, MAX_BYTE)));
        float3 prev_diff;
        prev_diff.x = lmul(prev_exp_scale, dot4_gath(select(wg_pos, pd_r, 0.0f), w_gath));
        prev_diff.y = lmul(prev_exp_scale, dot4_gath(select(wg_pos, pd_g, 0.0f), w_gath));
        prev_diff.z = lmul(prev_exp_scale, dot4_gath(select(wg_pos, pd_b, 0.0f), w_gath));

        // Disocclusion confidence from table 1 +0x0e0 (sampled at current uv matching orig).
        float4 c200 = asfloat(cb1.Load4(min(cb1_base + 0x200u, MAX_BYTE)));
        float2 df = frac_exact(mad(c200.xy, uv, -0.5f));
        float2 omdf = 1.0f - df;
        float inv_z_dis = rcp(max(asfloat(0x3a83126fu), lin_z));
        float4 dis_rel = float4(
            lmul(abs(dis_z.x - lin_z), inv_z_dis),
            lmul(abs(dis_z.y - lin_z), inv_z_dis),
            lmul(abs(dis_z.z - lin_z), inv_z_dis),
            lmul(abs(dis_z.w - lin_z), inv_z_dis));
        float4 dis_ok = select(dis_rel < asfloat(0x3d4ccccdu), 1.0f, 0.0f);
        float4 dis_w = float4(
            lmul(dis_ok.x, lmul(omdf.x, df.y)),
            lmul(dis_ok.y, lmul(df.x, df.y)),
            lmul(dis_ok.z, lmul(df.x, omdf.y)),
            lmul(dis_ok.w, lmul(omdf.x, omdf.y)));
        float dis_conf = 1.0f;
        if (any(dis_w > 0.0f))
        {
            float4 dis_v = tex_prev_disocc.GatherRed(s1, uv);
            float dis_sum = (dis_w.x + dis_w.y) + (dis_w.z + dis_w.w);
            float dis_acc = mad(dis_v.z, dis_w.z, mad(dis_v.w, dis_w.w, mad(dis_v.x, dis_w.x, lmul(dis_v.y, dis_w.y))));
            dis_conf = lmul(dis_acc, rcp(dis_sum));
        }
        float dis_sq = saturate(dis_conf);
        dis_sq *= dis_sq;
        dis_sq *= dis_sq;

        // History cap modulation from roughness mismatch & disocclusion.
        float2 c0b8 = asfloat(cb1.Load2(min(cb1_base + 0x0b8u, MAX_BYTE)));
        float rough_reject_en = asfloat(cb1.Load(min(cb1_base + 0x0dcu, MAX_BYTE)));
        float inv_rr = rcp(c0b8.x - c0b8.y);
        if (isinf(inv_rr))
        {
            inv_rr = abs(inv_rr);
        }
        float prev_rough_avg = mad(tap_rough.z, tap_w.z, mad(tap_rough.w, tap_w.w, mad(tap_rough.x, tap_w.x, lmul(tap_rough.y, tap_w.y))));
        float rough_f = saturate(lmul(abs(cur_roughness - prev_rough_avg) - c0b8.y, inv_rr));
        float rough_mod = mad(c200.z, cur_roughness - 1.0f, 1.0f);

        bool apply_dis_mod = (no_history < 0.5f) && (rough_reject_en > 0.0f) && ((gb_flags & 23u) != 3u) && (gb_low3 != 5u) && (cur_flag_bit7 > 0.0f);
        float cap_mod = apply_dis_mod ? (dis_sq * norm_conf_damp * rough_f * rough_mod) : norm_conf_damp;

        bool is_foliage_or_m2 = is_mat1 || (gb_low3 == 2u);
        if (is_foliage_or_m2)
        {
            float2 c190 = asfloat(cb1.Load2(min(cb1_base + 0x190u, MAX_BYTE)));
            if (c190.x > 0.0f)
            {
                cur_hist_weight = mad(c190.y, 1.0f - cur_hist_weight, cur_hist_weight);
            }
        }

        float hist_scale = asfloat(cb1.Load(min(cb1_base + 0x1e8u, MAX_BYTE)));
        spec_hist_factor = hist_scale * cur_hist_weight;
#ifdef XIAOHU_GI_HOLD
        hold_exp = prev_exp_scale;
        bool hold_moves = false;
#if XIAOHU_GI_HOLD == 1
        hold_smooth = hold_still && (hold_lights & 4u) != 0u && !is_foliage_or_m2 && hold_rough < HOLD_ROUGH;
        [branch]
        if (hold_smooth)
        {
            hold_moves = hold_beside(tex_mv, tex_depth, tex_gb_flags, hold_px, hold_last, dims.zw, mv_scale * dims.xy,
                                     view_step, t1_08.xy, lin_z, hold_metre);
        }
#else
        // (asked by every pixel of the group that got here, moving ones too; leaves keep their memory beside a mover)
        uint hold_lane = (px.x & 7u) + 8u * (px.y & 3u);
        hold_moves = hold_beside(tex_mv, tex_depth, tex_gb_flags, hold_px, hold_last, hold_lane, dims.zw, mv_scale * dims.xy,
                                 view_step, t1_08.xy, lin_z, hold_metre) && (gb_flags & 8u) == 0u;
#endif
#endif
#if XIAOHU_GI_HOLD == 1
        [branch]
        if (hold_smooth)
        {
            Texture2D<float4> tex_new = ResourceDescriptorHeap[table_slot(table1, 0x160u)];
            Texture2D<float4> tex_old = ResourceDescriptorHeap[table_slot(table1, 0x0a0u)];
            float3 own_new = tex_new.Load(int3(px, 0)).xyz * pre_exp.x;
            float3 own_old = tex_old.Load(int3(clamp(hold_px + hold_shift, int2(0, 0), hold_last), 0)).xyz * prev_exp_scale;
            hold_left = hold_metal(tex_new, tex_old, tex_depth, tex_gb_flags, tex_prev_depth, hold_px, hold_shift, hold_last,
                                   lin_z, t1_08.xy, mat_class, pre_exp.x, prev_exp_scale, own_new, own_old, hist_avg, hold_moves,
                                   hold_most);
        }
#endif
        if (no_history < 0.5f)
        {
            int cap_i = int(max(1.0f, 16.0f * cap_mod * cur_hist_weight * hist_scale));
            hist_frames = min(cap_i, hist_avg);
        }

#if XIAOHU_GI_HOLD == 2
        bool hold_long = false;
        [branch]
        if (hold_still)
        {
            uint hold_both;
            hold_near(tex_depth, tex_gb_flags, tex_prev_depth, hold_px, hold_shift, hold_last, lin_z, t1_08.xy, mat_class,
                      hold_like, hold_both);
            bool lone = (hold_both == 0u);
            // The new light around this pixel against its own history. Alone (a leaf before the sky) one ray says little:
            // there only a light that is nowhere around any more counts.
            float2 own = float2(hold_level(cur_diff), hold_level(prev_diff));
            float2 level;
            if (lone)
            {
                level = float2(hold_top(tex_cur_diff, hold_px, hold_last, pre_exp.x, own.x), own.y);
            }
            else
            {
                level = hold_levels(tex_cur_diff, tex_prev_diff, hold_px, hold_shift, hold_last, hold_both, pre_exp.x,
                                    prev_exp_scale, own);
            }
            int way = lone ? min(hold_way(level, HOLD_LONE), 0) : hold_way(level, HOLD_RATIO);
            bool gone = level.y > HOLD_GONE * level.x;
            uint others;
            float2 around = hold_around(tex_cur_diff, tex_prev_diff, tex_depth, tex_prev_depth, hold_px, hold_shift, hold_last,
                                        hold_lane, lin_z, t1_08.xy, pre_exp.x, prev_exp_scale, own, others);
            if (way == 0 && others >= 8u)
            {
                way = hold_way(around, HOLD_RATIO_FAR);
            }
            // A dark metal has next to no matte light, and leaves show what comes through them: those are asked too.
            [loop]
            for (uint k = 0u; k < 2u && way == 0; k++)
            {
                [branch]
                if ((hold_lights & (4u << k)) != 0u)
                {
                    Texture2D<float4> tex_new = ResourceDescriptorHeap[NonUniformResourceIndex(table_slot(table1, (k == 0u) ? 0x160u : 0x060u))];
                    Texture2D<float4> tex_old = ResourceDescriptorHeap[NonUniformResourceIndex(table_slot(table1, (k == 0u) ? 0x0a0u : 0x1a0u))];
                    own.x = hold_level(tex_new.Load(int3(px, 0)).xyz * pre_exp.x);
                    own.y = hold_level(tex_old.Load(int3(clamp(hold_px + hold_shift, int2(0, 0), hold_last), 0)).xyz * prev_exp_scale);
                    if (lone)
                    {
                        level = float2(hold_top(tex_new, hold_px, hold_last, pre_exp.x, own.x), own.y);
                    }
                    else
                    {
                        level = hold_levels(tex_new, tex_old, hold_px, hold_shift, hold_last, hold_both, pre_exp.x,
                                            prev_exp_scale, own);
                    }
                    way = lone ? min(hold_way(level, HOLD_LONE), 0) : hold_way(level, HOLD_RATIO_LIGHTS);
                    gone = level.y > HOLD_GONE * level.x;
                }
            }

            int run = hold_run(int(hold_was));
            run = (way != 0) ? (run + way) : (run - sign(run));
            bool whole = int(hold_was) >= HOLD_WHOLE;
            bool opened = whole && way != 0 && (run >= HOLD_UP || run <= -HOLD_DOWN);
            int left = gone ? 1 : HOLD_OPEN;
            // Beside something that moves the title's own number counts, if it is more than HOLD_BESIDE: never worse than off.
            int beside_most = max(hist_frames, HOLD_BESIDE);
            hist_frames = clamp(opened ? left : hist_avg, 1, HOLD_COUNT);
            hold_stored = opened ? left : (whole ? hold_store(run) : min(int(hold_was) + 1, HOLD_WHOLE));
            if (hold_moves)
            {
                hist_frames = min(hist_frames, beside_most);
                hold_stored = min(hold_stored, min(beside_most, HOLD_WHOLE));
            }
            hold_long = !hold_moves && hist_frames >= HOLD_COUNT;
            if (hist_frames <= HOLD_FILL)
            {
                cur_diff = hold_mean(tex_cur_diff, hold_px, hold_last, hold_like, pre_exp.x, cur_diff);
            }
        }
        else
        {
            hold_stored = min(hist_frames, HOLD_WHOLE);
        }
#endif
#endif

        int max_frames = is_foliage_or_m2 ? int(c084.y) : int(c084.x);
        blend_alpha = 1.0f - rcp(float(min(max_frames, hist_frames)));
#if XIAOHU_GI_HOLD == 2
        hold_blend = blend_alpha;
        if (hold_long)
        {
            blend_alpha = max(blend_alpha, 1.0f - rcp(hold_rests ? HOLD_FRAMES : HOLD_MOVING_FRAMES));
        }
#endif

        // Perceptual sqrt-space blend for HDR (> 1.0) values (0x1118..0x11b0).
#ifdef XIAOHU_RADEON_FLOATS
        float3 cur_s = select(cur_diff > 1.0f, sqrt(cur_diff), cur_diff);
        float3 prev_s = select(prev_diff > 1.0f, sqrt(prev_diff), prev_diff);
#else
        float3 cur_s = select(cur_diff > 1.0f, sqrt(max(cur_diff, 0.0f)), cur_diff);
        float3 prev_s = select(prev_diff > 1.0f, sqrt(max(prev_diff, 0.0f)), prev_diff);
#endif
        float3 blended = mad(prev_s - cur_s, blend_alpha, cur_s);
        cur_diff = select(blended > 1.0f, blended * blended, blended);

        neg_max_prev_depth = -max_abs_prev_z;
    }

    // Write temporally resolved diffuse light.
    float3 diff_out = lmul3(pre_exp.y, cur_diff);
    if (diff_rgb9e5)
    {
        RWTexture2D<uint> out_diff_p = ResourceDescriptorHeap[table_slot(table1, 0x2e0u)];
#if XIAOHU_GI_HOLD == 2
        out_diff_p[px] = hold_still ? hold_pack(diff_out, hold_dice(px, cur_diff, lin_z)) : pack_rgb9e5(diff_out);
#else
        out_diff_p[px] = pack_rgb9e5(diff_out);
#endif
    }
    else
    {
        RWTexture2D<float4> out_diff_u = ResourceDescriptorHeap[table_slot(table1, 0x2c0u)];
        out_diff_u[px] = float4(RADEON_NUMBER(diff_out), 0.0f);
    }

    // Specular flags from table 1 +0x100 (.y).
    Texture2D<uint4> tex_cur_flags = ResourceDescriptorHeap[table_slot(table1, 0x100u)];
    uint cur_flags_y = tex_cur_flags.Load(int3(px, 0)).y;
    bool has_spec1 = (((cur_flags_y >> 2u) & 1u) == 1u);
    bool has_spec2 = ((cur_flags_y & 8u) != 0u);

    // Compute previous view direction alignment weight for specular temporal blend (0x12a8..0x1424).
#if defined(XIAOHU_RADEON_FLOATS) && !defined(XIAOHU_GI_HOLD)
    float spec_angle_w = 0.0f;
    if (blend_alpha > 0.0f && (has_spec1 || has_spec2))
    {
        float4 p150 = asfloat(cb1.Load4(min(cb1_base + 0x150u, MAX_BYTE)));
        float4 p160 = asfloat(cb1.Load4(min(cb1_base + 0x160u, MAX_BYTE)));
        float4 p170 = asfloat(cb1.Load4(min(cb1_base + 0x170u, MAX_BYTE)));
        float3 prev_ray;
        prev_ray.x = lmul(neg_max_prev_depth, mad(p150.x, prev_ndc.x, mad(p150.y, prev_ndc.y, p150.z)));
        prev_ray.y = lmul(neg_max_prev_depth, mad(p160.x, prev_ndc.x, mad(p160.y, prev_ndc.y, p160.z)));
        prev_ray.z = lmul(neg_max_prev_depth, mad(p170.x, prev_ndc.x, mad(p170.y, prev_ndc.y, p170.z)));

        float inv_cam_len = rsqrt(mad(cam_pos.z, cam_pos.z, mad(cam_pos.y, cam_pos.y, cam_pos.x * cam_pos.x)));
        float inv_prev_len = rsqrt(mad(prev_ray.z, prev_ray.z, mad(prev_ray.x, prev_ray.x, prev_ray.y * prev_ray.y)));
        float3 cam_dir = float3(lmul(inv_cam_len, -cam_pos.x), lmul(inv_cam_len, cam_pos.y), lmul(inv_cam_len, cam_pos.z));
        float3 prev_dir = lmul3(inv_prev_len, prev_ray);
        float cos_align = mad(-cam_dir.z, prev_dir.z, mad(cam_dir.x, prev_dir.x, -lmul(cam_dir.y, prev_dir.y)));
        spec_angle_w = saturate((cos_align + asfloat(0xbf7eb852u)) * asfloat(0x4348000du));
    }
#else
    float4 p150 = asfloat(cb1.Load4(min(cb1_base + 0x150u, MAX_BYTE)));
    float4 p160 = asfloat(cb1.Load4(min(cb1_base + 0x160u, MAX_BYTE)));
    float4 p170 = asfloat(cb1.Load4(min(cb1_base + 0x170u, MAX_BYTE)));
    float3 prev_ray;
    prev_ray.x = lmul(neg_max_prev_depth, mad(p150.x, prev_ndc.x, mad(p150.y, prev_ndc.y, p150.z)));
    prev_ray.y = lmul(neg_max_prev_depth, mad(p160.x, prev_ndc.x, mad(p160.y, prev_ndc.y, p160.z)));
    prev_ray.z = lmul(neg_max_prev_depth, mad(p170.x, prev_ndc.x, mad(p170.y, prev_ndc.y, p170.z)));

    float inv_cam_len = rsqrt(mad(cam_pos.z, cam_pos.z, mad(cam_pos.y, cam_pos.y, cam_pos.x * cam_pos.x)));
    float inv_prev_len = rsqrt(mad(prev_ray.z, prev_ray.z, mad(prev_ray.x, prev_ray.x, prev_ray.y * prev_ray.y)));
    float3 cam_dir = float3(lmul(inv_cam_len, -cam_pos.x), lmul(inv_cam_len, cam_pos.y), lmul(inv_cam_len, cam_pos.z));
    float3 prev_dir = lmul3(inv_prev_len, prev_ray);
    float cos_align = mad(-cam_dir.z, prev_dir.z, mad(cam_dir.x, prev_dir.x, -lmul(cam_dir.y, prev_dir.y)));
    float spec_angle_w = saturate((cos_align + asfloat(0xbf7eb852u)) * asfloat(0x4348000du));
#endif

    // Write signed linear depth (`-lin_z` when `has_spec1`, `+lin_z` otherwise), oct normal, and meta.
    RWTexture2D<float4> out_depth = ResourceDescriptorHeap[table_slot(table1, 0x200u)];
    RWTexture2D<float4> out_norm = ResourceDescriptorHeap[table_slot(table1, 0x240u)];
    RWTexture2D<uint> out_meta = ResourceDescriptorHeap[table_slot(table1, 0x220u)];

    out_depth[px] = lmul(has_spec1 ? -1.0f : 1.0f, lin_z);
    out_norm[px] = float4(encode_oct_unorm(cur_n), 0.0f, 0.0f);
    uint packed_meta = (mat_class << 6u) | (uint(cur_spec_bucket * asfloat(0x3edb6db8u)) << 4u) | uint(min(15, hist_frames));
#if XIAOHU_GI_HOLD == 1
    // On a smooth surface the glossy light's own count: the title's cap leaves it at one frame there.
    packed_meta = hold_smooth ? ((packed_meta & 0xf0u) | uint(hold_left)) : packed_meta;
#elif XIAOHU_GI_HOLD == 2
    packed_meta = (packed_meta & 0xf0u) | uint(clamp(hold_stored, 1, 15));
#endif
    out_meta[px] = packed_meta;

    // Shared exposure-tonemap scale when either specular path runs.
    float tm_scale = 0.0f;
    if (has_spec1 || (has_spec2 && blend_alpha > 0.0f))
    {
        Texture2D<float4> tex_exp0 = ResourceDescriptorHeap[table_slot(table0, 0xa00u)];
        float exp0 = tex_exp0.Load(int3(0, 0, 0)).x;
        float tm_k = asfloat(cb0_f00.Load(min(cb0_f00_base + 0x090u, MAX_BYTE)));
        tm_scale = lmul(tm_k, exp0);
    }

    // Specular 1 temporal resolve (0x1458..0x1758).
    if (has_spec1)
    {
        Texture2D<float4> tex_cur_spec1 = ResourceDescriptorHeap[table_slot(table1, 0x160u)];
        float3 s1_col = lmul3(pre_exp.x, tex_cur_spec1.Load(int3(px, 0)).xyz);
#ifdef XIAOHU_GI_HOLD
        float3 hold_seed = s1_col;
#endif
        s1_col = lmul3(rcp(mad(tm_scale, rec709_luma(s1_col), 1.0f)), s1_col);

#if XIAOHU_GI_HOLD == 1
        // The view's turn around this point since the last frame, in radians, sets how many frames still fit.
        float hold_turn = length(float3(-cam_dir.x, cam_dir.y, cam_dir.z) + prev_dir);
        float hold_fit = clamp(HOLD_LAG / max(hold_turn, 1.0e-5f), 1.0f, HOLD_MOVING_FRAMES);
        float hold_keep = 1.0f - rcp(clamp((hold_left >= HOLD_COUNT) ? hold_most : float(hold_left), 1.0f, hold_fit));
        if (blend_alpha > 0.0f || (hold_smooth && hold_keep > 0.0f))
#elif XIAOHU_GI_HOLD == 2
        [branch]
        if (hold_still && hist_frames <= HOLD_FILL && hold_like != 0u)
        {
            s1_col = hold_fill(tex_cur_spec1, hold_px, hold_last, hold_like, pre_exp.x, tm_scale, s1_col);
        }
        if (blend_alpha > 0.0f)
#else
        if (blend_alpha > 0.0f)
#endif
        {
            // Gather order: .w=TL(tap_w.x), .z=TR(tap_w.y), .x=BL(tap_w.z), .y=BR(tap_w.w).
            float4 w_gath = float4(tap_w.z, tap_w.w, tap_w.y, tap_w.x);
            bool4 wg_pos = w_gath > 0.0f;
            Texture2D<float4> tex_prev_spec1 = ResourceDescriptorHeap[table_slot(table1, 0x0a0u)];
#if XIAOHU_GI_HOLD == 2
            float4 ps_r;
            float4 ps_g;
            float4 ps_b;
            hold_taps(tex_prev_spec1, gather_uv, hold_spread, hold_x.zwyx, hold_y.zwyx, ps_r, ps_g, ps_b);
#else
            float4 ps_r = tex_prev_spec1.GatherRed(s1, gather_uv);
            float4 ps_g = tex_prev_spec1.GatherGreen(s1, gather_uv);
            float4 ps_b = tex_prev_spec1.GatherBlue(s1, gather_uv);
#endif

            float prev_exp_scale = asfloat(buf_prev_exp.Load(min(shift_t0_4c0, MAX_BYTE)));
            float3 prev_s1;
            prev_s1.x = lmul(prev_exp_scale, dot4_gath(select(wg_pos, ps_r, 0.0f), w_gath));
            prev_s1.y = lmul(prev_exp_scale, dot4_gath(select(wg_pos, ps_g, 0.0f), w_gath));
            prev_s1.z = lmul(prev_exp_scale, dot4_gath(select(wg_pos, ps_b, 0.0f), w_gath));

            float inv_ps1_tm = rcp(mad(rec709_luma(prev_s1), tm_scale, 1.0f));
#if XIAOHU_GI_HOLD == 2
            float s1_alpha = lmul(lmul(hold_blend, spec_hist_factor), spec_angle_w);
            if (hold_still)
            {
                // As long as the matte light on a rough surface, on a smoother one until the view has turned by HOLD_LAG.
                float hold_turn = length(float3(-cam_dir.x, cam_dir.y, cam_dir.z) + prev_dir);
                float hold_fit = clamp(HOLD_LAG / max(hold_turn, 1.0e-5f), 1.0f, HOLD_MOVING_FRAMES);
                float hold_keep = (hold_rough >= HOLD_ROUGH) ? blend_alpha : min(blend_alpha, 1.0f - rcp(hold_fit));
                s1_alpha = max(s1_alpha, hold_keep * spec_angle_w);
            }
#else
            float s1_alpha = lmul(lmul(blend_alpha, spec_hist_factor), spec_angle_w);
#if XIAOHU_GI_HOLD == 1
            s1_alpha = hold_smooth ? max(s1_alpha, hold_keep * spec_angle_w) : s1_alpha;
#endif
#endif
            s1_col = mad(mad(prev_s1, inv_ps1_tm, -s1_col), s1_alpha, s1_col);
        }

        s1_col = lmul3(rcp(mad(-rec709_luma(s1_col), tm_scale, 1.0f)), s1_col);
        float3 s1_out = lmul3(pre_exp.y, s1_col);
#if XIAOHU_GI_HOLD == 1
        s1_out = hold_smooth ? hold_round_copy(s1_out, hold_dice(px, hold_seed, lin_z)) : s1_out;
#elif XIAOHU_GI_HOLD == 2
        s1_out = hold_still ? hold_round_copy(s1_out, hold_dice(px, hold_seed, lin_z)) : s1_out;
#endif
        if (spec_rgb9e5)
        {
            RWTexture2D<uint> out_spec1_p = ResourceDescriptorHeap[table_slot(table1, 0x260u)];
            out_spec1_p[px] = pack_rgb9e5(s1_out);
        }
        else
        {
            RWTexture2D<float4> out_spec1_u = ResourceDescriptorHeap[table_slot(table1, 0x320u)];
            out_spec1_u[px] = float4(RADEON_NUMBER(s1_out), 0.0f);
        }
        RWTexture2D<float4> out_spec1_always = ResourceDescriptorHeap[table_slot(table1, 0x300u)];
        out_spec1_always[px] = float4(RADEON_NUMBER(s1_out), 0.0f);
    }

    // Specular 2 temporal resolve (0x175c..0x1b60).
    if (!has_spec2)
    {
        if (spec_rgb9e5)
        {
            RWTexture2D<uint> out_spec2_p = ResourceDescriptorHeap[table_slot(table1, 0x280u)];
            out_spec2_p[px] = 0u;
        }
        else
        {
            RWTexture2D<float4> out_spec2_u = ResourceDescriptorHeap[table_slot(table1, 0x2a0u)];
            out_spec2_u[px] = 0.0f;
        }
    }
    else
    {
        Texture2D<float4> tex_cur_spec2 = ResourceDescriptorHeap[table_slot(table1, 0x060u)];
        float3 s2_col = lmul3(pre_exp.x, tex_cur_spec2.Load(int3(px, 0)).xyz);
#if XIAOHU_GI_HOLD == 2
        float hold_u = hold_dice(px, s2_col, lin_z);
        [branch]
        if (hold_still && hist_frames <= HOLD_FILL && hold_like != 0u && blend_alpha > 0.0f)
        {
            s2_col *= rcp(mad(tm_scale, rec709_luma(s2_col), 1.0f));
            s2_col = hold_fill(tex_cur_spec2, hold_px, hold_last, hold_like, pre_exp.x, tm_scale, s2_col);
            s2_col *= rcp(mad(-rec709_luma(s2_col), tm_scale, 1.0f));
        }
#endif

        if (blend_alpha > 0.0f)
        {
            Texture2D<float4> tex_prev_spec2 = ResourceDescriptorHeap[table_slot(table1, 0x1a0u)];
#if XIAOHU_GI_HOLD == 2
            float4 ps2_r;
            float4 ps2_g;
            float4 ps2_b;
            hold_taps(tex_prev_spec2, gather_uv, hold_spread, hold_x.zwyx, hold_y.zwyx, ps2_r, ps2_g, ps2_b);
#else
            float4 ps2_r = tex_prev_spec2.GatherRed(s1, gather_uv);
            float4 ps2_g = tex_prev_spec2.GatherGreen(s1, gather_uv);
            float4 ps2_b = tex_prev_spec2.GatherBlue(s1, gather_uv);
#endif

            float4 sum_rgb = (ps2_r + ps2_g) + ps2_b;
            float4 w_gath = float4(tap_w.z, tap_w.w, tap_w.y, tap_w.x);
            float4 sw2 = float4(
                lmul((sum_rgb.x > 0.0f) ? 1.0f : 0.0f, w_gath.x),
                lmul((sum_rgb.y > 0.0f) ? 1.0f : 0.0f, w_gath.y),
                lmul((sum_rgb.z > 0.0f) ? 1.0f : 0.0f, w_gath.z),
                lmul((sum_rgb.w > 0.0f) ? 1.0f : 0.0f, w_gath.w));
            float sw2_sum = (sw2.z + sw2.w) + (sw2.y + sw2.x);
            float inv_sw2 = rcp(sw2_sum);
            bool4 sw2_pos = sw2 > 0.0f;
            float3 prev_s2;
            prev_s2.x = lmul(inv_sw2, dot4_gath(select(sw2_pos, ps2_r, 0.0f), sw2));
            prev_s2.y = lmul(inv_sw2, dot4_gath(select(sw2_pos, ps2_g, 0.0f), sw2));
            prev_s2.z = lmul(inv_sw2, dot4_gath(select(sw2_pos, ps2_b, 0.0f), sw2));

            s2_col = lmul3(rcp(mad(tm_scale, rec709_luma(s2_col), 1.0f)), s2_col);
            if (any(prev_s2 > 0.0f))
            {
                float prev_exp_scale = asfloat(buf_prev_exp.Load(min(shift_t0_4c0, MAX_BYTE)));
                prev_s2 = lmul3(prev_exp_scale, prev_s2);
                float inv_ps2_tm = rcp(mad(rec709_luma(prev_s2), tm_scale, 1.0f));
#if XIAOHU_GI_HOLD == 2
                float s2_alpha = lmul(lmul(hold_blend, spec_hist_factor), spec_angle_w);
                s2_alpha = hold_still ? max(s2_alpha, blend_alpha * spec_angle_w) : s2_alpha;
#else
                float s2_alpha = lmul(lmul(blend_alpha, spec_hist_factor), spec_angle_w);
#endif
                s2_col = mad(mad(prev_s2, inv_ps2_tm, -s2_col), s2_alpha, s2_col);
            }
            s2_col = lmul3(rcp(mad(-rec709_luma(s2_col), tm_scale, 1.0f)), s2_col);
        }

        float3 s2_out = lmul3(pre_exp.y, s2_col);
        if (spec_rgb9e5)
        {
            RWTexture2D<uint> out_spec2_p = ResourceDescriptorHeap[table_slot(table1, 0x280u)];
#if XIAOHU_GI_HOLD == 2
            out_spec2_p[px] = hold_still ? hold_pack(s2_out, hold_u) : pack_rgb9e5(s2_out);
#else
            out_spec2_p[px] = pack_rgb9e5(s2_out);
#endif
        }
        else
        {
            RWTexture2D<float4> out_spec2_u = ResourceDescriptorHeap[table_slot(table1, 0x2a0u)];
            out_spec2_u[px] = float4(RADEON_NUMBER(s2_out), 0.0f);
        }
    }

    // Half-res packed 6-5-5 metadata temporal blend (0x1b64..0x1d00).
    if (((px.x | px.y) & 1u) == 0u)
    {
        uint2 half_px = px >> 1u;
        Texture2D<uint> tex_cur_half = ResourceDescriptorHeap[table_slot(table1, 0x180u)];
        uint cur_h = tex_cur_half.Load(int3(half_px, 0));
        float3 h_val;
        h_val.x = saturate(float(cur_h & 63u) * asfloat(0x3c820821u));
        h_val.y = saturate(float((cur_h >> 6u) & 31u) * asfloat(0x3d042108u));
        h_val.z = saturate(float((cur_h >> 11u) & 31u) * asfloat(0x3d042108u));

        if (all(saturate(prev_uv) == prev_uv))
        {
            Texture2D<uint> tex_prev_half = ResourceDescriptorHeap[table_slot(table1, 0x140u)];
            uint2 prev_h_px = uint2(round(prev_pix_f * 0.5f));
            uint prev_h = tex_prev_half.Load(int3(prev_h_px, 0));
            float3 ph_val;
            ph_val.x = saturate(float(prev_h & 63u) * asfloat(0x3c820821u));
            ph_val.y = saturate(float((prev_h >> 6u) & 31u) * asfloat(0x3d042108u));
            ph_val.z = saturate(float((prev_h >> 11u) & 31u) * asfloat(0x3d042108u));
#if XIAOHU_GI_HOLD == 2
            h_val = mad(ph_val - h_val, hold_blend, h_val);
#else
            h_val = mad(ph_val - h_val, blend_alpha, h_val);
#endif
        }

        h_val = saturate(h_val);
        uint packed_h = uint(h_val.x * 63.0f) | (uint(h_val.y * 31.0f) << 6u) | (uint(h_val.z * 31.0f) << 11u);
        RWTexture2D<uint> out_half = ResourceDescriptorHeap[table_slot(table1, 0x340u)];
        out_half[(px + 1u) >> 1u] = packed_h;
    }
}
