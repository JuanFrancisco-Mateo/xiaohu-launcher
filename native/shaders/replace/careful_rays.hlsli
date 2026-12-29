// For a Radeon: every ray of a program by hand with the care such a card wants. The build puts this before the program's own source
// (`crates/xiaohu-native-pack/build_radeon.rs`), as it does `no_rays.hlsli` for a card without rays; no other card's program has it.
//
// A ray with an infinity or a NaN in where it starts or where it goes, or that goes nowhere, is undefined in D3D12. The title makes some in the pass
// that sorts its reflection rays, and such cards stopped there. Here one of those is traced as a ray that asks for no instance and meets nothing, which
// is what the programs make of one with a NaN by themselves. Told by the bits: a compiler may take a float to be a finite number. A ray that is
// sound is traced as it was.
//
// (Not as a query of our own round the card's: the compiler makes no place for a query inside a structure, says nothing of it, and AMD's driver
// refuses the program.)

#ifndef XIAOHU_NATIVE_CAREFUL_RAYS_HLSLI
#define XIAOHU_NATIVE_CAREFUL_RAYS_HLSLI

bool careful_is_sound(float3 origin, float3 direction)
{
    uint3 o = asuint(origin) & 0x7FFFFFFFu;
    uint3 d = asuint(direction) & 0x7FFFFFFFu;
    uint largest = max(max(max(o.x, o.y), o.z), max(max(d.x, d.y), d.z));
    // (`and`, not `&&`: that is a branch. 0x00800000 is the smallest normal number: a card may take a smaller one for nought, and three of those go nowhere.)
    return and(largest < 0x7F800000u, (d.x | d.y | d.z) >= 0x00800000u);
}

// When a ray begins and ends: not behind where it starts, and the end not before the beginning. A beginning below nought is nought (as in the
// converter's, `emit/rayquery.rs`); any other that is not so makes a ray that asks for nothing.
bool careful_times(inout RayDesc ray)
{
    uint begins = asint(ray.TMin) < 0 ? 0u : asuint(ray.TMin);
    uint ends = asuint(ray.TMax) == 0x80000000u ? 0u : asuint(ray.TMax);
    bool fit = and(and(begins <= ends, begins < 0x7F800000u), ends <= 0x7F800000u);
    ray.TMin = select(fit, asfloat(begins), 0.0f);
    ray.TMax = select(fit, asfloat(ends), 0.0f);
    return fit;
}

// (Where the program looks at a ray for a NaN in front of every call, the build puts the first test in that place, and only the times are left.)
RayDesc careful_ray(RayDesc ray)
{
    careful_times(ray);
#ifndef CAREFUL_ASKED_BEFORE
    bool sound = careful_is_sound(ray.Origin, ray.Direction);
    ray.Origin = select(sound, ray.Origin, float3(0.0f, 0.0f, 0.0f));
    ray.Direction = select(sound, ray.Direction, float3(0.0f, 0.0f, 1.0f));
#endif
    return ray;
}

uint careful_mask(uint mask, RayDesc ray)
{
    bool sound = careful_times(ray);
#ifndef CAREFUL_ASKED_BEFORE
    sound = and(sound, careful_is_sound(ray.Origin, ray.Direction));
#endif
    return sound ? mask : 0u;
}

#define TraceRayInline(SCENE, FLAGS, MASK, RAY) TraceRayInline(SCENE, FLAGS, careful_mask(MASK, RAY), careful_ray(RAY))

#endif
