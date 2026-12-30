#ifndef XIAOHU_FOLIAGE_LEAVES_INCLUDED
#define XIAOHU_FOLIAGE_LEAVES_INCLUDED

// Which mesh groups of a far plant are left out, and how much the rest grows for it. After R. Cook,
// J. Halstead, M. Planck, D. Ryu, "Stochastic Simplification of Aggregate Detail" (2007): of many
// small things alike a share can go if the others take over their area.
// Included behind the helpers of a foliage mesh program (RawView, raw_*), built with XIAOHU_FAR_LEAVES.
//
// - What goes is a whole mesh group (some 30 leaves), before any of its corners is worked out. A leaf
//   less inside a group saves next to nothing.
// - Which ones: by the group's number in its mesh and nothing else, so it is the same in every frame,
//   from every side, and for a plant that moves. The numbers are spread by the golden ratio:
//   neighbours in the mesh, which mostly are neighbours on the plant, do not go one after the other.
// - How many: none within LEAVES_NEAR metres, all of the share from LEAVES_FAR on. Each group has its
//   own distance in between and fades out over LEAVES_FADE of the way. Seen through a scope a plant
//   counts as near as it looks (a view of 45 degrees is 1).
// - The rest grows on the pixel side: the title's pixel programs keep a pixel of a leaf when its
//   opacity times the plant's fade beats a noise, so a fade above 1 widens each leaf's soft edge,
//   and one towards 0 dissolves it. In the builds with XIAOHU_PAIR_HALVES, which is how leaves are
//   drawn, the plant's fade is a byte and cannot be above 1: there it goes in TEXCOORD0.z, which those
//   pairs send and nobody reads, and the pixel programs' own builds with XIAOHU_FAR_LEAVES take it.
static const float LEAVES_NEAR = 20.0f;
static const float LEAVES_FAR  = 60.0f;
static const float LEAVES_FADE = 0.1f;
// A mesh of so few groups loses none; one of LEAVES_MANY more the whole share.
static const float LEAVES_FEW  = 4.0f;
static const float LEAVES_MANY = 8.0f;

struct Leaves
{
    float stays; // 1: as it is, 0: left out
    float grows; // what the rest of the plant is multiplied with there
};

Leaves leaves_whole()
{
    Leaves l;
    l.stays = 1.0f;
    l.grows = 1.0f;
    return l;
}

/// Group `group` of a mesh of `groups`, so many `metres` away; `asked`: the share left out far away.
Leaves leaves_of(float asked, uint groups, uint group, float metres)
{
    Leaves l = leaves_whole();
    float share = min(asked, 0.9f) * saturate((float(groups) - LEAVES_FEW) / LEAVES_MANY);
    float way = (metres - LEAVES_NEAR) / (LEAVES_FAR - LEAVES_NEAR);
    // (False for what is not a number: such a group is kept.)
    if (share > 0.0f && way > 0.0f)
    {
        float number = float((group * 2654435769u + 0x80000000u) >> 8u) * asfloat(0x33800000u);
        if (number < share)
        {
            float past = way - number / share;
            l.stays = (past > 0.0f) ? max(1.0f - past / LEAVES_FADE, 0.0f) : 1.0f;
        }
        // What is gone at this distance, half of the fading ones counted in.
        l.grows = 1.0f / (1.0f - share * saturate(way - 0.5f * LEAVES_FADE));
    }
    return l;
}

/// The same for group `group` of plant `plant` (its place among the instances), `share` in hundredths.
/// For a plant on bones the sphere is that of its rest: it is near enough. The distance is taken from
/// where the title itself says the eye is (`passCb`, as for the wind's fade).
Leaves leaves_at(uint share, RawView meshlets, RawView mats, RawView passCb, CbvView viewCb, uint groups, uint group, uint plant)
{
    uint4 record = raw_u4(meshlets, 12u + (group << 4u));
    float4 m0 = raw_f4(mats, plant * 64u + 0u);
    float4 m1 = raw_f4(mats, plant * 64u + 16u);
    float4 m2 = raw_f4(mats, plant * 64u + 32u);
    uint4 cell = cbv_u4(viewCb, 0xd0u);
    float3 at = adjust_world_origin(float3(m0.w, m1.w, m2.w), asfloat(cell.xyz),
                                    float2(float(int(cell.w << 16u) >> 16), float(int(cell.w) >> 16)));
    float3 vx = cbv_f4(viewCb, 0x160u).xyw, vy = cbv_f4(viewCb, 0x170u).xyw, vz = cbv_f4(viewCb, 0x180u).xyw;

    float reach = float(1u << ((record.z >> 28u) + 7u));
    float unit = reach * asfloat(0x3a000801u);
    float3 local = float3(float(record.z & 0xfffu), float((record.z >> 12u) & 0xfffu), float(record.w & 0xfffu)) * unit - reach;
    float3 middle = m0.xyz * local.x + m1.xyz * local.y + m2.xyz * local.z + at - raw_f3(passCb, 0x54u);
    float size = sqrt(max(dot(m0.xyz, m0.xyz), max(dot(m1.xyz, m1.xyz), dot(m2.xyz, m2.xyz)))) * f16tof32(record.x >> 16u);
    float3 up = float3(vx.y, vy.y, vz.y), away = float3(vx.z, vy.z, vz.z);
    float zoom = sqrt(dot(up, up) / dot(away, away)) * 0.41421356f;
    return leaves_of(float(share) * 0.01f, groups, group, (length(middle) - size) / max(zoom, 1.0f));
}

/// The plant's fade for its pixel program, so that the program's factor becomes `stays * grows` times
/// what the title's `fade` makes of it: that factor is 1 - weight * (1 - fade). (Of two models that
/// change over into one another the second has the rest of 1 as its factor, so the two still add up.)
float leaves_fade(float fade, float weight, Leaves l)
{
    float times = l.stays * l.grows;
    // Without the weight the fade does nothing there: a group then goes at once and none grows.
    if (times == 1.0f || !(weight > 0.01f))
    {
        return fade;
    }
    return 1.0f - (1.0f - times * (1.0f - weight * (1.0f - fade))) / weight;
}

#endif
