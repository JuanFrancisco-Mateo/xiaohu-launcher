# A Radeon with ray tracing off: what rests, and what still runs

Read from the code and from the records of four Radeons (RX 6700 XT, 6950 XT, 9060 XT, 9070 XT; 28 and 29 December 2026, versions 4.0.1 and 4.1.1). We
have no such card: nothing here was measured by us, and every gain is an expectation. "Known" stands in the code or in a record, "reckoned" is worked out
from those numbers, "guessed" is a reading.

With `ray_tracing` = off nothing is built for rays and the engine does not bring its scene for them up to date. That is all that rests. The engine is a
console's and has its rays always: all its passes for them are still recorded and run, over structures with nothing in them, and our own light in their
place (`estimate.rs`) runs on top of that.

## What rests

- Structures: none is built, each is the one with nothing in it (`render/rays.rs`, `on`). No record without rays has time for them.
- The engine's scene for rays on the processor (`engine/ray_scene.rs`, `ray_rest`, on by itself).
- Ray Reconstruction, raw reflections, our filters, the pace of the light caches, "faster rays": each asks `light::rays()`.
- On a Radeon `HOLD_FREED`, `PLACES`, the placed buffer, the exact barriers and `UNBUILT`; on an RX 9000 the whole set of `RX9000_...` switches.

## What still runs

| What | Known | Expected to cost | What there is for it |
|---|---|---|---|
| The programs that shade what rays hit: some 1,300 dispatches a frame, of about 1,000 programs, and no ray hits anything | `engine/parts.rs`, `EMPTY_DISPATCH` and `HITS_REST`; `render/light.rs`, `HITS` | Guessed: most of the third of a frame that every Radeon record has in 1,350 to 3,000 kinds too small to be named (9.6 ms of 29.1 on an RX 9060 XT at 1440p, 9.3 of 17 on an RX 6950 XT at 1080p), at the card's fixed price for a dispatch | `XIAOHU_NATIVE_PC_HITS_REST=1` (`hits_rest`), off until somebody has compared the pictures |
| The chain of the screen's probes (lay, trace, sort, shade, filter, gather, mix with the frames before), whose light `raise` of ours then writes over whole | 4.7 ms of 28.9 by name on the RX 9060 XT, 0.5 of 17 on the RX 6950 XT; `shaders/estimate.hlsl`, `raise` | Reckoned: about 1.5 of the 1.9 ms that stand under `34fb51b8a0312e82` there are our own `place`, `gather` and `raise`, which had no name of their own in those versions | `XIAOHU_NATIVE_ESTIMATE_SHARED=1`, `XIAOHU_NATIVE_ESTIMATE_SKIP_GATHER_MORE=1`, `XIAOHU_NATIVE_RAYLESS_PROBES=1`, all off until somebody has compared the pictures |
| Every program that traces keeps its queries: the pack goes by what the card can do (`apps/start`, `native/card.rs`, `kind_of`), not by the setting | 0.04 and 0.08 ms a frame for the two the record names | Nothing. The pack `-without-rays` would gain no time on such a card, and no Radeon has run its programs | Nothing, and nothing is wanted |
| The pipelines of all the above are compiled at the first start and loaded at each start, also of what `hits_rest` leaves out | `render/programs.rs`, `of` and `ahead`; `render/prepare.rs`, `all`. The six slowest compiles of an RX 9060 XT's first start were programs that trace, 7 to 19 s each | Guessed: up to a fifth of a Radeon's first start | Nothing yet. It is worth something only once `hits_rest` is on; the step before play would have to be told the programs' names, which only the game's process knows |
| `GATHERS`: the two programs that gather along rays wait in front and behind | `render/recorder.rs`, `gathers_in_turn` does not ask for rays | Under 0.1 ms each | Left alone: nobody knows whether what stopped Radeons there was the structure or what the two read beside it |
| 32 MiB of the card for the list of where structures lie | `render/rays.rs`, `SHORT_LIST` | Memory alone | `XIAOHU_NATIVE_RAY_LIST_SHORT=1`, off, in no set for a Radeon |

On a Radeon `hits_rest` is to be tried before `XIAOHU_NATIVE_PC_EMPTY_DISPATCH`: that one has the card read a count for each of the 1,300 dispatches,
which few games ask of AMD's driver; `hits_rest` only sends fewer.

## For a tester with a Radeon

One at a time, with ray tracing off in F1, ten minutes of driving in the city each. Send the log of each run.

1. `XIAOHU_NATIVE_PC_PARTS=hits_rest,nothing`. The line `parts:` says what it is worth. Do rooms, wet roads and windows look as before?
2. `XIAOHU_NATIVE_PC_PARTS=estimate_shared,nothing` with `XIAOHU_NATIVE_PC_RENDER_TIMES=1`. The line `parts:`, and the times of "our own: light estimate". Look at rooms by day.
3. `XIAOHU_NATIVE_PC_RENDER_TIMES=1` alone: for the first time on a Radeon it says what the engine's passes for rays and our own light each take without rays.
4. `XIAOHU_NATIVE_RAY_LIST_SHORT=1`. The log says "no rays, and the list of their structures takes 64 KiB in place of 32 MiB".
