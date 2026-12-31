# What a Radeon's programs have that no other card's have

Everything here is on by itself for AMD's cards and does nothing for any other: `emit::radeon()` is asked first, everywhere. NVIDIA's and Intel's
programs are byte for byte what they are without this file. (To see it again: `crates/xiaohu-native-pack/tests/forms.rs`, once before and once after.)

## Groups, each with a switch
`0`, `off`, `false` or `no` turns one off, `1` and the like on. All but `TEST`, `NO_BOXES`, `PEOPLE` and `KILLS_GO_ON` are on: they are what Radeons run with in our classic engine. What is
otherwise stands in the word for the kind of card (`amd-64-later-other4`), so the pack is made again with it.

| Switch `XIAOHU_NATIVE_RADEON_...` | What | Where |
|---|---|---|
| `CURES` | Against lost cards and wrong pictures, below | |
| `JOINS` | The pass that starts the probes' rays: values worked out in several branches once, joins inside one another. Without it 2 KB of memory a lane | `emit/bitcode/opt/{place,nests}.rs` |
| `TAILS` | Inside loops, a join entered from the side copied for each way in: fewer registers | `emit/bitcode/opt/tails.rs` |
| `MESH` | A mesh program writes each output in one place: 1 KB of the group's memory for 15 to 30 | `emit/bitcode/mesh_once.rs` |
| `WRAPS` | The check of an address that wraps as one maximum | `emit/bitcode/opt/lean/forms.rs` |
| `WAVES` | RX 9000 alone: waves of 64 lanes for 23 compute programs | `emit/radeon.rs` |
| `OWN` | The probes' light and the mask of the reflections, by hand for a Radeon | `pack/build_radeon.rs` |
| `LONGER` | The converter's where the program by hand is longer in a Radeon's code | `pack/src/radeon.rs` |
| `TEST` (off) | What no Radeon has run: four more programs with rays by the converter, and the light of the frames before by hand | `pack/src/radeon.rs` |
| `NO_BOXES` (off) | The rays of the programs by hand are told that there are only triangles (`RAY_FLAG_SKIP_PROCEDURAL_PRIMITIVES`), as the converter's always are: 53 of the 64 looked for boxes, too. Needs `CURES`; `TEST` goes before it for its four | `pack/build_radeon.rs`, `boxless` |
| `PEOPLE` (off) | RX 7000 and 9000: in `dd24ff46af3ae6ee` (how people's bodies moved, with rays) a test made twice is made once. AMD's compiler for the RX 7000 is reported to take the wrong side of the second | `emit/bitcode/opt/people.rs` |
| `KILLS_GO_ON` (on with an RX 9000, off with an RX 7000) | Killed lanes of a pixel program go on to its end, but for the seven programs cards were lost over. Off, they leave at the kill as on an RX 6000. An RX 9060 XT ran 36,000 frames with it on | `emit/radeon.rs`, `kills_go_on` |

## The cures
- No ray with an infinity or a NaN in it, without a direction, or that ends before it begins, reaches the card: `emit_ray_sound` in `emit/rayquery.rs` for the converter's,
  `shaders/replace/careful_rays.hlsli` for those by hand.
- `3592426e3e9142d8` is always the converter's: by hand its last loop goes on for as long as a ray has candidates.
- In every pixel program the killed lanes leave at the kill on an RX 6000 and 7000. (With `KILLS_GO_ON` the glass and six more still do: `LEAVING` in `emit/mod.rs`, three in `emit/radeon.rs`.)
- The rain says that its places in the heap differ between lanes (`emit/radeon.rs`), and on an RX 6000 so does the program that cuts out decals (`DECALS_CUT` in
  `emit/shader.rs`). Not on the later cards: there that brought the driver down (NOTICE#04). It is no fault to leave it out: the pack shows that all its lanes
  go through the decals by one count, and take the same place at each.
- A lane at a loop's limit takes the loop's own way out (`emit/lower/radeon.rs`).
- RX 9000: a scalar read through a root view, which has no end for the card, is held to where a buffer can be (there too).
- An instance left out of a scene for rays has no mask, and none lies flat in the world (`shaders/rays.hlsl` with `RADEON`).
- A walk along a ray by hand ends after 65,536 hits where the title lets it go on for 4,294,967,295 (six programs).

## Around the programs
- `XIAOHU_NATIVE_ANY_CARD=1` lets a Radeon in. `XIAOHU_NATIVE_SMALL_CARD=1` lets one be named with `XIAOHU_NATIVE_ADAPTER` that has less than 2 GB of its own
  beside a real one: for our own tries on the one in a processor, in no player's file.
- NVIDIA's libraries are not looked for with a Radeon, and the places of samplers are not asked for (`render/sampler_places.rs`;
  `XIAOHU_NATIVE_SAMPLER_PLACES=1` asks all the same).
- One inside a processor counts as a card with half the PC's memory, 8 GB at the most.

## In the renderer
What the renderer does otherwise on a Radeon, whatever pack it has. Each has a switch, on by itself: `0` turns it off. All are after our classic engine;
none has been seen on a card with this renderer yet.

| Switch `XIAOHU_NATIVE_RADEON_...` | What | Where |
|---|---|---|
| `NEIGHBOURS` | With rays: a structure built where one given back began stays in the list of places when a piece is dealt out over the old one's end. Without it the thing is missing from reflections until it is built again. (`1` turns it on for another maker's card, too.) | `render/rays.rs`, `piece` |
| `KEEPS_HEAPS` | Under Windows: heaps with nothing in them stay, and what showed them goes on showing them until their places are dealt out again. Only as many go back as bring 896 MiB of the card's memory free (short of memory is one below 768), or all but 48 MiB when Windows refused somebody memory lately | `render/space.rs`, `heaps_go` |
| `CABLES` | RX 7000 under Windows: the cables' mesh pipeline without conservative rasterization. Lines far away get a little thinner | `render/pipelines.rs`, `not_conservative` |
| `PLANTS` | RX 7000 under Windows: each draw of the plants a car throws up in the fields waits for those before it | `render/recorder.rs`, `in_turn` |
| `COMPILER_GUARD` | Under Windows: a crash in AMD's compiler in play costs the pipeline and a thread, not the game. The pipeline is left out from then on and tried once more, alone, before the next play. After five such crashes, or when another thread is at one pipeline for two minutes after one, the saves are written, a message says why, and the game ends; what was in hand then is tried alone, too. The driver gets pipelines from the threads for them alone in play, so it is not woken by a program of ours either | `render/parked.rs` |
| `UNBOUND` (off) | What stands for bytes nobody bound has memory as far as 32 bits reach, one tile of noughts over and over, and another for what is written there. It goes before `RX9000_NOTHING`. No Radeon has run it | `render/unbound.rs` |
| `BROKEN_POINTS` | With rays: corners that are no numbers yet, because their file is still loading, lie at one point and not nowhere | `shaders/rays.hlsl`, `corners` |
| `UNBUILT` | Under Windows, with rays: a pass that names a structure the engine has not had built yet is left out, and does not run over the one with nothing in it. A few while a world loads | `render/structures.rs`, `asks_too_early` |
| `GATHERS` | Under Windows, with rays: the two programs that gather light along rays wait for all that was written before them, and what follows waits for them | `render/recorder.rs`, `gathers` |
| `KEPT` | Under Windows, in the first setup: a process of its own has the driver make its files for finished code, and when all is compiled another one has it make all once more, which finds what the driver has not kept (`driver-kept.txt` beside the pipelines; the exit code 0x80000b5e is no crash) | `render/prepare.rs`, `Proof` |
| `BUILDS` (`<n>`, off) | With rays: at most so many structures are built beside each other, on any Radeon. An RX 6000 has 4 by itself, later cards no limit | `render/rays.rs`, `builds_at_once` |
| `HOLD_FREED` | Under Windows, with rays: freed bottom-level structures wait until every living top-level scene has rebuilt (and empty scenes whose top-level structure still holds instances are rebuilt to empty). `0` turns it off, `1` turns it on for any card | `render/rays.rs`, `render/hooks_rays.rs` |
| `PLACES` | Under Windows, with rays: the list of structure places lives in a default-heap Enhanced-Barriers buffer updated on the card with `WriteBufferImmediate` (`MARKER_OUT`) and pre/post `COPY_DEST` barriers instead of a legacy `COMMON` CPU-mapped buffer, gated on DIRECT+COMPUTE support. `0` turns it off | `render/rays.rs`, `render/structures.rs` |

Without a switch: every root view the ray-structure builder reads (packed triangle blocks and 16-bit corner numbers, small corners, kept positions/normals, and instance descriptions) is bounded to the contiguous backed span shown to the card (`render/rays.rs`, `render/structures.rs`, `shaders/rays.hlsl`), the pass for glass (`cad3ecfdcdcf2a7d`) is left out on every Radeon under Windows (`left_out`), and a program that asks for a ray structure in a table nobody set gets one with nothing in it, not address nought (`Rays::of_no_table`).

Additional ray-structure diagnostic switches (off by default on every card):
- `XIAOHU_NATIVE_RT_EXACT_BARRIERS=1`: emits explicit Enhanced Barriers (including `SYNC_EMIT_RAYTRACING_ACCELERATION_STRUCTURE_POSTBUILD_INFO` and `ALL_SHADING` `AS_READ <-> AS_WRITE`) around acceleration-structure builds, copies, and every shader pass that binds a ray-tracing structure (`render/rays.rs`, `render/structures.rs`, `render/recorder.rs`).
- `XIAOHU_NATIVE_RT_PLACED=1` (640 MiB) or `<MiB>` (64 to 2048): backs ray structures with a single placed buffer in one default heap instead of the 2 GiB reserved tiled resource (`render/field.rs`, `render/rays.rs`).

### An RX 9000 with rays
Three of three RX 9000 cards were lost with ray tracing on (29 Dec 2026: two RX 9070 XT runs, one RX 9060 XT), none without. Twice the card could not read an
address where only a heap was. The cause is not proven. What follows is for such a card alone (device 0x7500 to 0x75ff), under Windows and while ray tracing is
on (`render/careful.rs`, with a test over all numbers of cards). No other pack is needed.

**By themselves only `PIECES` and `RECORD` are on; `1` turns another on.** In 4.1.2 `NOTHING`, `PLACES`, `INPUTS` and `HITS` were on as well, and an RX 9070 XT hung 26 s
after the start, as the world appeared. With those four off it went on (30 Dec 2026). One run of each: which of them it was, or whether it was one, is not known.

| Switch `XIAOHU_NATIVE_RX9000_...`, `0` off, `1` on | What | Where |
|---|---|---|
| `PIECES` | The game's memory stays in reach of the card from when it is new. Else each piece is opened as a heap and put away until it is shown; Classic opens none. **It hides a read that strays there and does not mend it.** All of it, some 1.8 GB, from 24 GB of the PC's memory on; below that a quarter of it, which is all as well with 16 GB. Windows cannot put that on the disk. `XIAOHU_NATIVE_PC_PIECES_STAY` goes first | `system/pieces.rs`, `stay_by_themselves` |
| `NOTHING` | What stands for bytes nobody bound has 4 GiB of addresses and no memory, so it reads as noughts wherever a program looks. It had 1 MiB, and the converter sends an offset out of all bounds to 64 bytes less than 2 GiB behind the beginning | `render/recorder.rs`, `nothing_without_end` |
| `PLACES` | A structure is noted in the list of places by the card, in the list of commands that builds it, and not by the processor when that is recorded. So no list takes a structure for built that a later one builds. Classic gives each list a table of its own | `render/rays.rs`, `noted` |
| `INPUTS` | What a structure is built of counts as missing where it goes over the end of the piece of the game's memory that the card is shown; the builder read on behind it | `render/structures.rs`, `lies_whole` |
| `RECORD` | A lost card's report says what of ours lies at the address, before it and behind it (the game's memory shown or not, windows, heaps, structures, what builds work in, textures), what a read out of all bounds began in, and names all pieces begun, not 38 | `render/careful.rs`, `render/crash.rs`, `around_it` |
| `UNBUILT` | Of the passes before a first build only `3592426e3e9142d8` is left out, as in Classic; the others write that nothing was hit. Radeons were reported to stop there, and no loss of an RX 9000 on record came while a world was loading | `render/structures.rs`, `runs_unbuilt` |
| `HITS` | The programs that shade hits wait for what is before them, sixteen at a time, and what is computed behind waits for them | `render/recorder.rs`, `turn_of_hits` |

F1 says beside Ray tracing on every RX 9000 that it is experimental there, with rays or without: that is the one thing such a card has otherwise without them.

## What was not taken from Classic, and why
- Its program by hand for the light of the frames before (`34fb51b8a0312e82`): a third shorter, but only because it has neither the light leaves borrow
  at night nor the test for whose colour a history holds. With `TEST` there is the base's, in strict floats and with what is no number kept out of
  its pictures; without, the converter's.
- Its translator for fifteen programs that trace rays: up to four tenths shorter, but where that is most it makes up the corners of the triangle a ray
  hit, with a face that looks back along the ray. The programs by hand read the true ones.
- Its translation of the two filters of the lamps' shadows and of the water under lamps (`LONGER` in `pack/src/radeon.rs` says why).
- Fences between the atomics of the console's builder of structures, and limits for its reads by address: no such program runs here, the renderer
  builds structures itself.
- Classic's lists' words in the user data: views come through the root signature here.
