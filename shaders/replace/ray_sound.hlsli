#ifndef XIAOHU_RAY_SOUND_INCLUDED
#define XIAOHU_RAY_SOUND_INCLUDED

// Whether a ray may be given to the card: no infinity and no NaN in where it starts and where it goes, and it goes
// somewhere. D3D12 leaves any other undefined; the title makes some in the pass that sorts its reflection rays, and other
// projects saw Radeon cards stop there. One that is not sound meets nothing, as one with a NaN did before this. Told by
// the bits: a compiler may take a float to be a finite number. A ray that is sound is traced as it was.
bool ray_sound(float3 origin, float3 direction)
{
    uint3 o = asuint(origin) & 0x7FFFFFFFu;
    uint3 d = asuint(direction) & 0x7FFFFFFFu;
    uint largest = max(max(max(o.x, o.y), o.z), max(max(d.x, d.y), d.z));
    // (`and`, not `&&`: that is a branch.)
    return and(largest < 0x7F800000u, (d.x | d.y | d.z) != 0u);
}

#endif
