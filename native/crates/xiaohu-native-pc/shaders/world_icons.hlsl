// Which free-standing pieces of the title's interface plane moved since its last
// picture, and by how much (world_icons.rs). PASS 0: which cells hold anything,
// a texel in eight looked at. PASS 1: the exact bounds of what those cells and
// their neighbours hold. PASS 2, one group: the pieces, each with a small
// picture of itself, and their places in the picture before.
//
// A piece is what hangs together with less than a cell of nothing between. Only
// one that is small, whole and alone in its box counts; everything else, and
// every piece not found again or found where it was, stays as it is. From
// Classic's world_icons.hlsl; the buffers are in a space of their own here.
//
// Compiled by native/tools/frame-shaders/build.ps1:
//   dxc -T cs_6_0 -E main -D PASS=<0 to 2> -Fo world_icons_<pass>.dxil world_icons.hlsl

cbuffer Params : register(b0) {
    uint2 size;      // the plane's, in texels
    uint cell;       // texels
    uint across;     // cells
    uint down;
    uint fresh;      // 1: there is no picture before
    float2 scales;   // the picture's size in the plane's, 0: the same (`fit` in screen.hlsl)
    float4 to_x;     // where the camera's turn takes a far place of this picture in the one before:
    float4 to_y;     // clip space, x * .x + y * .y + .z
    float4 to_w;
};

Texture2D<float4> plane : register(t0);
RWStructuredBuffer<uint> flags : register(u0, space1);
RWStructuredBuffer<uint> cells : register(u1, space1);

#define MOST_CELLS 5184u   // 96 x 54
#define THINGS 64u
#define MOVES 16u
#define THUMB 8u
#define LARGEST 12u        // cells, either way

bool holds(uint2 at) {
    float4 c = plane.Load(int3(at, 0));
    return max(max(c.r, c.g), max(c.b, c.a)) > 1.5 / 255.0;
}

#if PASS == 0

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= across || id.y >= down) {
        return;
    }
    const uint2 from = id.xy * cell;
    const uint2 to = min(from + cell, size);
    uint found = 0;
    [loop] for (uint y = from.y + 3; y < to.y && found == 0; y += 8) {
        [loop] for (uint x = from.x + 3; x < to.x; x += 8) {
            if (holds(uint2(x, y))) {
                found = 1;
            }
        }
    }
    flags[id.y * across + id.x] = found;
}

#elif PASS == 1

groupshared uint least_x;
groupshared uint least_y;
groupshared uint most_x;
groupshared uint most_y;

[numthreads(8, 8, 1)]
void main(uint3 group : SV_GroupID, uint3 in_group : SV_GroupThreadID, uint index : SV_GroupIndex) {
    if (index == 0) {
        least_x = least_y = 0xffffffffu;
        most_x = most_y = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    bool near = false;
    {
        [loop] for (int y = -1; y <= 1; y++) {
            [loop] for (int x = -1; x <= 1; x++) {
                const int2 at = int2(group.xy) + int2(x, y);
                if (all(at >= 0) && at.x < int(across) && at.y < int(down) && flags[uint(at.y) * across + uint(at.x)] != 0) {
                    near = true;
                }
            }
        }
    }
    if (near) {
        const uint2 from = group.xy * cell;
        const uint2 to = min(from + cell, size);
        [loop] for (uint y = from.y + in_group.y; y < to.y; y += 8) {
            [loop] for (uint x = from.x + in_group.x; x < to.x; x += 8) {
                if (holds(uint2(x, y))) {
                    InterlockedMin(least_x, x - from.x);
                    InterlockedMin(least_y, y - from.y);
                    InterlockedMax(most_x, x - from.x);
                    InterlockedMax(most_y, y - from.y);
                }
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (index == 0) {
        const bool any_here = least_x != 0xffffffffu;
        cells[group.y * across + group.x] =
            any_here ? (0x80000000u | least_x | (least_y << 7) | (most_x << 14) | (most_y << 21)) : 0u;
    }
}

#else

struct Thing {
    uint4 box;       // first and last texel, both within
    uint whole;      // 1: small, whole and alone in its box
    uint3 unused;
    uint thumb[64];
};

SamplerState smooth_at : register(s0);
RWStructuredBuffer<Thing> things : register(u2, space1);
RWByteAddressBuffer moves : register(u3, space1);
StructuredBuffer<Thing> before : register(t0, space1);

#define NOTHING 0xffffffffu
#define ROOT 0x80000000u
#define ROUNDS 40u
#define MOST_HELD 1536u    // cells that hold anything; with more this is a menu or a film's bars

groupshared uint label[MOST_CELLS];
groupshared uint held[MOST_HELD];   // the cells that hold anything
groupshared uint holding;
groupshared uint go_on[ROUNDS + 1];
groupshared uint found;
groupshared uint broken;
groupshared uint moved;
groupshared uint box_l[THINGS];
groupshared uint box_t[THINGS];
groupshared uint box_r[THINGS];
groupshared uint box_b[THINGS];
groupshared uint claim[THINGS];

// The piece a cell belongs to, NOTHING without one.
uint piece_of(uint at) {
    uint v = label[at];
    if (v == NOTHING) {
        return NOTHING;
    }
    if ((v & ROOT) == 0) {
        v = label[v];
    }
    return (v != NOTHING && (v & ROOT) != 0) ? (v & 0xffu) : 0xfeu;
}

uint packed(float4 c) {
    const uint4 b = uint4(saturate(c) * 255.0 + 0.5);
    return b.r | (b.g << 8) | (b.b << 16) | (b.a << 24);
}

uint4 bytes(uint v) {
    return uint4(v & 255u, (v >> 8) & 255u, (v >> 16) & 255u, v >> 24);
}

// Where a far place of this picture was in the one before, in texels. False: behind it.
bool turned(float2 at, out float2 was) {
    float2 uv = at / float2(size);
    const float2 s = float2(scales.x != 0.0 ? scales.x : 1.0, scales.y != 0.0 ? scales.y : 1.0);
    uv = (uv - 0.5) / s + 0.5;
    const float2 p = float2(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0);
    const float w = p.x * to_w.x + p.y * to_w.y + to_w.z;
    was = 0.0;
    if (!(w > 1e-6)) {
        return false;
    }
    const float2 q = float2(p.x * to_x.x + p.y * to_x.y + to_x.z, p.x * to_y.x + p.y * to_y.y + to_y.z) / w;
    uv = float2(q.x * 0.5 + 0.5, 0.5 - q.y * 0.5);
    was = ((uv - 0.5) * s + 0.5) * float2(size);
    return true;
}

// How far a piece went one way, from both its edges. An edge that stood, or two
// that went apart: it grew or shrank where it is.
float went(int first, int last) {
    return first * last > 0 ? (first + last) * 0.5 : 0.0;
}

[numthreads(64, 1, 1)]
void main(uint thread : SV_GroupIndex) {
    const uint count = across * down;
    uint i;
    box_l[thread] = box_t[thread] = 0xffffffffu;
    box_r[thread] = box_b[thread] = 0;
    claim[thread] = 0xffffffffu;
    if (thread <= ROUNDS) {
        go_on[thread] = thread == 0 ? 1 : 0;
    }
    if (thread == 0) {
        found = broken = moved = holding = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    [loop] for (i = thread; i < MOST_CELLS; i += 64) {
        const bool holds_any = i < count && cells[min(i, count - 1)] != 0;
        label[i] = holds_any ? i : NOTHING;
        if (holds_any) {
            uint place;
            InterlockedAdd(holding, 1, place);
            if (place < MOST_HELD) {
                held[place] = i;
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    const uint cells_held = holding <= MOST_HELD ? holding : 0;
    if (thread == 0 && cells_held != holding) {
        broken = 2;
    }
    uint h;

    // Every cell takes the least number in its piece.
    [loop] for (uint round = 0; round < ROUNDS; round++) {
        if (go_on[round] != 0) {
            [loop] for (h = thread; h < cells_held; h += 64) {
                i = held[h];
                const uint mine = label[i];
                uint least = min(mine, label[mine]);
                const int2 at = int2(i % across, i / across);
                [unroll] for (uint k = 0; k < 9; k++) {
                    // (NOTHING is larger than any number.)
                    const int2 to = clamp(at + int2(int(k % 3) - 1, int(k / 3) - 1), 0, int2(across, down) - 1);
                    least = min(least, label[uint(to.y) * across + uint(to.x)]);
                }
                if (least < mine) {
                    InterlockedMin(label[i], least);
                    InterlockedMin(label[mine], least);
                    go_on[round + 1] = 1;
                }
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (thread == 0 && go_on[ROUNDS] != 0) {
        broken = 1;
    }
    [loop] for (h = thread; h < cells_held; h += 64) {
        i = held[h];
        if (label[i] == i) {
            uint place;
            InterlockedAdd(found, 1, place);
            label[i] = ROOT | min(place, 0xfdu);
        }
    }
    GroupMemoryBarrierWithGroupSync();
    [loop] for (h = thread; h < cells_held; h += 64) {
        i = held[h];
        const uint piece = piece_of(i);
        if (piece < THINGS) {
            const uint b = cells[i];
            const uint2 from = uint2(i % across, i / across) * cell;
            InterlockedMin(box_l[piece], from.x + (b & 127u));
            InterlockedMin(box_t[piece], from.y + ((b >> 7) & 127u));
            InterlockedMax(box_r[piece], from.x + ((b >> 14) & 127u));
            InterlockedMax(box_b[piece], from.y + ((b >> 21) & 127u));
        }
    }
    GroupMemoryBarrierWithGroupSync();

    // From here on each thread has one piece. (With more of them than threads
    // this is a menu, not a street: none is moved.)
    const bool usable = broken == 0 && found <= THINGS;
    const int4 box = int4(box_l[thread], box_t[thread], box_r[thread], box_b[thread]);
    const int2 span = box.zw - box.xy + 1;
    bool whole = usable && thread < found && all(span >= 4) && all(span <= int(LARGEST * cell))
        && all(box.xy > 0) && box.z < int(size.x) - 1 && box.w < int(size.y) - 1;
    if (whole) {
        const uint2 first = uint2(box.xy) / cell;
        const uint2 last = uint2(box.zw) / cell;
        [loop] for (uint y = first.y; y <= last.y; y++) {
            [loop] for (uint x = first.x; x <= last.x; x++) {
                const uint piece = piece_of(y * across + x);
                if (piece != NOTHING && piece != thread) {
                    whole = false;
                }
            }
        }
    }
    uint thumb[64];
    uint mass = 0;
    [loop] for (i = 0; i < 64; i++) {
        thumb[i] = 0;
        if (whole) {
            const float2 corner = float2(i % THUMB, i / THUMB);
            float4 sum = 0.0;
            // (Side by side: one after the other they were most of the pass.)
            [unroll] for (uint k = 0; k < 9; k++) {
                const float2 at = (corner + (float2(k % 3, k / 3) + 0.5) / 3.0) / float(THUMB);
                sum += plane.SampleLevel(smooth_at, (float2(box.xy) + at * float2(span)) / float2(size), 0);
            }
            thumb[i] = packed(sum / 9.0);
            const uint4 b = bytes(thumb[i]);
            mass += b.r + b.g + b.b + b.a;
        }
    }
    Thing mine_now;
    mine_now.box = whole ? uint4(box) : 0;
    mine_now.whole = whole ? 1 : 0;
    mine_now.unused = 0;
    mine_now.thumb = thumb;
    things[thread] = mine_now;

    float2 centre = (float2(box.xy) + float2(box.zw) + 1.0) * 0.5;
    float2 expected = 0.0;
    bool look = whole && fresh == 0;
    if (look) {
        look = turned(centre, expected);
    }
    float nearest = 1e30;
    float second = 1e30;
    int4 was = 0;
    uint which = 0;
    [loop] for (uint j = 0; j < THINGS; j++) {
        if (!look) {
            continue;
        }
        if (before[j].whole == 0) {
            continue;
        }
        const int4 b = int4(before[j].box);
        if (all(b == box)) {
            // It stands: whatever is drawn in it, it is fixed to the screen.
            look = false;
            nearest = 1e30;
            continue;
        }
        const int2 other = b.zw - b.xy + 1;
        if (any(abs(other - span) > max(3, span / 16))) {
            continue;
        }
        const float away = length((float2(b.xy) + float2(b.zw) + 1.0) * 0.5 - expected);
        if (away >= second) {
            continue;
        }
        uint differs = 0;
        uint total = 0;
        [loop] for (uint k = 0; k < 64; k += 8) {
            [unroll] for (uint n = 0; n < 8; n++) {
                const int4 p = int4(bytes(before[j].thumb[k + n]));
                const int4 q = int4(bytes(thumb[k + n]));
                const uint4 d = uint4(abs(p - q));
                differs += d.r + d.g + d.b + d.a;
                total += uint(p.r + p.g + p.b + p.a);
            }
        }
        if (differs * 4 > max(total, mass)) {
            continue;
        }
        if (away < nearest) {
            second = nearest;
            nearest = away;
            was = b;
            which = j;
        } else {
            second = away;
        }
    }
    // An eighth of the plane beside the camera's turn is another piece, and so may
    // be the nearer of two alike that lie about as far, and one that a nearer
    // piece of this picture came from.
    look = look && nearest < float(size.x) * 0.125 && second > nearest * 2.0 + 8.0;
    const uint mine_is = (min(uint(nearest * 16.0), 0xffffffu) << 8) | thread;
    if (look) {
        InterlockedMin(claim[which], mine_is);
    }
    GroupMemoryBarrierWithGroupSync();
    if (look && claim[which] == mine_is) {
        const float2 by = float2(went(was.x - box.x, was.z - box.z), went(was.y - box.y, was.w - box.w));
        if (any(by != 0.0)) {
            uint place;
            InterlockedAdd(moved, 1, place);
            if (place < MOVES) {
                moves.Store4(16 + place * 32, uint4(box));
                moves.Store4(32 + place * 32, uint4(asuint(by.x), asuint(by.y), asuint(nearest), 0));
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (thread == 0) {
        moves.Store4(0, uint4(min(moved, MOVES), found, broken, moved));
    }
}

#endif
