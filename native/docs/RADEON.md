# What a Radeon's programs have that no other card's have

Everything here is on by itself for AMD's cards and does nothing for any other: `emit::radeon()` is asked first, everywhere. NVIDIA's and Intel's
programs are byte for byte what they are without this file. (To see it again: `crates/xiaohu-native-pack/tests/forms.rs`, once before and once after.)

## Groups, each with a switch
`0`, `off`, `false` or `no` turns one off, `1` and the like on. All but the last are on: they are what Radeons run with in our classic engine. What is
otherwise stands in the word for the kind of card (`amd-64-later-other4`), so the pack is made again with it.

| Switch `XIAOHU_NATIVE_RADEON_...` | What | Where |
|---|---|---|
| `CURES` | Against lost cards and wrong pictures, below | |
| `JOINS` | The pass that starts the probes' rays: values worked out in several branches once, joins inside one another. Without it 2 KB of memory a lane | `emit/bitcode/opt/{place,nests}.rs` |
| `TAILS` | Inside loops, a join entered from the side copied for each way in: fewer registers | `emit/bitcode/opt/tails.rs` |
| `MESH` | A mesh program writes each output in one place: 1 KB of the group's memory for 15 to 30 | `emit/bitcode/mesh_once.rs` |
| `WRAPS` | The check of an address that wraps as one maximum | `emit/bitcode/opt/lean/forms.rs` |
| `WAVES` | RX 9000: waves of 64 lanes for 23 compute programs | `emit/radeon.rs` |
| `OWN` | The probes' light and the mask of the reflections, by hand for a Radeon | `pack/build_radeon.rs` |
| `LONGER` | The converter's where the program by hand is longer in a Radeon's code | `pack/src/radeon.rs` |
| `TEST` (off) | What no Radeon has run: four more programs with rays by the converter, and the light of the frames before by hand | `pack/src/radeon.rs` |

## The cures
- No ray with an infinity or a NaN in it, without a direction, or that ends before it begins, reaches the card: `emit_ray_sound` in `emit/rayquery.rs` for the converter's,
  `shaders/replace/careful_rays.hlsli` for those by hand.
- `3592426e3e9142d8` is always the converter's: by hand its last loop goes on for as long as a ray has candidates.
- The glass and six more pixel programs leave at the kill (`LEAVING` in `emit/mod.rs`, always; three in `emit/radeon.rs`).
- The bounced light (RX 6000) and the rain say that their places in the heap differ between lanes (`emit/radeon.rs`).
- A lane at a loop's limit takes the loop's own way out (`emit/lower/radeon.rs`).
- RX 9000: a scalar read through a root view, which has no end for the card, is held to where a buffer can be (there too).
- An instance left out of a scene for rays has no mask, and none lies flat in the world (`shaders/rays.hlsl` with `RADEON`).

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
