// xiaohu-dxc: -Gis
// 8bbcbda6008eaa37, compute: CS_Gather_Classified_2, the march through fog and air with the clouds: see fog_march.hlsli.
// (8bbcbda6008eaa37.compute.hlsl beside it is the older text, there for its wide build.)
// SPDX-License-Identifier: GPL-3.0-or-later
#define TILE_LIST 2u
#define LOCAL_FOG 0
#define CLOUD_SHEET 0
#define HEIGHT_HAZE 0
#include "fog_march.hlsli"
