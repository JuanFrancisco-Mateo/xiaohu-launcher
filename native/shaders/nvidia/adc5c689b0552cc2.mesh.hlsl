// adc5c689b0552cc2, mesh: rigid foliage G-buffer mesh shader replacement (SM 6.6).
// Paired with pixel shaders 64ea0f3428db6a24 and d3bf7d8dc468a3d7.
// xiaohu-dxc: -Gis
// Built once more with XIAOHU_SHORT_CHAIN into short-chain/ (README, "Mesh programs with a shorter chain of reads").
// And with XIAOHU_PAIR_HALVES into pair-halves/ and XIAOHU_SHORT_PAIR (both) into short-pair/ (README, "Foliage pairs with fewer numbers a vertex").
#include "view_heap_layout.hlsli"
#include "host_forms.hlsli"
#include "group_vote.hlsli"
#define FOLIAGE_SKINNED 0
#include "foliage_mesh_common.hlsli"
