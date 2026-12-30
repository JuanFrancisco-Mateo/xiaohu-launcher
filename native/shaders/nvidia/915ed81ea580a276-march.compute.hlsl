// xiaohu-dxc: -Gis
// 915ed81ea580a276, compute: CS_Gather_Classified_3, the march through fog and air with the clouds and the fog volumes of the scene: see fog_march.hlsli.
// (915ed81ea580a276.compute.hlsl beside it is the older text, there for its wide build.)
// SPDX-License-Identifier: GPL-3.0-or-later
#define TILE_LIST 3u
#define LOCAL_FOG 1
#define CLOUD_SHEET 0
#define HEIGHT_HAZE 0
#include "fog_march.hlsli"
