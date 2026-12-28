// Movements as large as the output have another grid than the depth, and our frame generation (mvfg.hlsl) reads both at one place: the depth is brought
// to that grid once, by whole texels, so that edges stay edges. What is used of the depth can be smaller than its texture.
// Compiled: dxc -T cs_6_0 -E main -Fo mvfg_depth.dxil mvfg_depth.hlsl (native/tools/frame-shaders/build.ps1)
cbuffer Sizes : register(b0) { uint2 grid; uint2 used; };
Texture2D<float> depth : register(t0);
RWTexture2D<float> scaled : register(u0);

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= grid))
        return;
    uint2 q = ((2u * id.xy + 1u) * used) / (2u * grid);
    scaled[id.xy] = depth.Load(int3(q, 0));
}
