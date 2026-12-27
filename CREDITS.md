# Credits

Xiaohu builds on other people's work. Thank you to:

- **VIctory** (trustno1-coder/VIctory-NVIDIA): the original project everything started from.
- **larp** (larpcity/larp): the v3 base, its shader fixes, many later fixes and speed-ups, and the Intel Arc fixes.
- **vicebridge**: finding that a waiting queue pass should stop and release its locks at the in-flight list limit.
- **Heatwave** (GPL-3.0-or-later): the idea of leaving the render-target flag off 3D alias-pool volumes where it costs extra memory. The code here is our own.
- **Bionov** (via larp): the idea of fading reflections by the whole frame number instead of its low three bits.
- **PandaChanMan** (via larp): finding why distant street lamps sampled cube-array light profiles as 2D arrays.
- **r3d** (via larp): why lights past the sixteenth of a tile made dark boxes on night roads, and where the game keeps that limit.
- **zeldapkmn** and **MarkPorohnja** (via larp, GPL-3.0-or-later): room for the texels of full-size reflections in two of the
  reflection programs; the other three are from Coroq (below).
- **SousaTrashBin's fork** and **VGLALALA** (via larp, GPL-3.0-or-later): why some Radeon cards hang while the world loads with
  ray tracing, and leaving those dispatches out. The code is written anew.
- **PANDIK's fork** (via larp): reading the game's files past Windows' file cache on PCs with little memory.
- **Darner** (TrustNo1/Darner, tyr0nsur/Darner) and **VI-Patch** by ZiZc3: the weather fix; the find that the game
  frees a program a frame still draws with; Darner also that the light
  grid's edges go by the count of tiles and not by the picture's size.
- **vodka** (skuza-oss/vodka): ideas for performance; the find that the screen pass of the ray-traced local shadows
  judges a tile as a whole (the rule for it in `crates/xiaohu-shader/src/emit/by_hash/whole.rs`); and (with frizzynero,
  via larp) the sun-shadow tile material-flag 4-bit mask fix.
- **VIctory-Intel-Arc** (MRSEEO/VIctory-Intel-Arc): ideas for Intel Arc support.
- **larp-amd** (iceboerg00/larp-amd): ideas for AMD support.
- **conewaffler** and **vanya890** (larp pull request 6596), **soothad**, **Neutralepflaume** and **JonasGMorsch** (via vodka and
  VGLALALA's vodka-rdna, all GPL-3.0-or-later): what the light probes' ray program costs a Radeon, and making the values its
  branches share once (`crates/xiaohu-shader/src/emit/bitcode/opt/place.rs`: after their pass, changed for our optimiser).
- **vodka-rdna** (VGLALALA, GPL-3.0): the finds that Radeon cards gain by their own float operations with the NaN rules kept, and
  that cards before the RX 9000 are better served by FSR 3.1. The code for both is our own.
- **JustCity** (JustNowaa/JustCity): ideas from comparing builds.
- **foxhound**: ideas from comparing builds.
- **Coroq** (InternalEXE/coroq, GPL-3.0-or-later): ideas for timers, memory, controllers, start and window handling, and places
  it found in the game. Its finds in the game's shaders came to us by way of larp: waits that half a wave can jump over, the
  lamps' shadows, the place of a ray's record, the history of bounced light at Low, and three of the reflection programs. The code for them here is our own, but for the march through fog, air and clouds
  (`shaders/replace-candidates/fog_march.hlsli`): taken over from it and changed, copyright (C) 2026 the Coroq
  contributors. Also the find why glass is black from under water, the eight bytes that mend it, and
  the finds that the game prepares its scene for rays with ray tracing off too and has a form without, that two of
  its threads can free the same asset, and that the thread which brings the world in falls behind with few cores.
- **larp-more-better** (GPL-3.0): the finds that the game counts a save's wait for memory in frames, and that its memory
  for materials can run out. The code for both here is our own.
- **vi-ultrawide** (outcome/vi-ultrawide): the ultrawide HUD idea.
- **Larp More Better** (larp-more-better, GPL-3.0-or-later): four faults of the game it mends and the places it found
  for them (a pool without room, the brightness while the phone is opened, loading screens without a limit, prompts
  on the handbrake key). The code for them here is our own. Also the find that a part of a thing that is gone is still
  asked for.
- **geanpn** (larp-more-better's pull request 120, GPL-3.0-or-later), by way of **Golden Hour** and **RYUKI**: the find that
  the game widens what it loads and draws at each pull of the trigger, and where. The code for it here is our own.
- **PengVIn** (GPL-3.0-or-later): the finds that a vehicle's list of places outgrows the room the game reads it into during
  a pause, that a search for a thing that is gone never ends, and that a page of the menus keeps an animation of
  another screen. The code for them here is our own. The arithmetic that keeps distant lights from flashing before an
  upscaler (`main_steady` in `crates/xiaohu-gpu/src/upscale_sanitize.rs`) is taken over from it. Also the finds that the
  area for near things swings with the camera still, that a phone photo is copied before its flash is gone and that the
  light cache is not cleared after a change of the settings (`apps/xiaohu/src/title_looks`, our own code), and that the game ends when more jobs wait than it has room for.
- **larp-club-sandwich** (ZakME/larp-club-sandwich, GPL-3.0-or-later): what the game leaves out of ray-traced reflections. The
  places and bytes in `apps/xiaohu/src/reflected.rs` (lamps, wheels, people, houses, cranes) are taken over from it.
- **Beer** (0.15.5, GPL-3.0-or-later): how the light of the probes stays calm on smooth metal and under a moving camera without
  leaving trails or old light. The rule, its numbers and several of its functions are taken over from its program for
  `34fb51b8a0312e82` and changed (`shaders/replace/gi_hold.hlsli`). Also the find that the game's hair colours can be
  written over before they are read is one we share; the code for that here is our own.
  And the idea of a slider for the game's color tint, with the place where the game takes it; the code here is our own.
- **Clancy** (ka1qux/clancy-larp, GPL-3.0-or-later): the find that a thread waiting for its turn in a queue of the game's keeps its
  processor from the thread it waits for, and that recording jobs without a place in their ring are left out. The code
  for both here is our own.
- **Kelvaroq-Resurrectum** (GPL-3.0-or-later): the find that the game asks whether no model is loaded.
- **mythical-larp** and **VIne-xmem**, by way of PengVIn and **Suspect** (DKSus17/Suspect), GPL-3.0-or-later: the find that
  the game reads the bounds of interiors that are not made yet.
- **Redemption Editor** (rossignolli/redemption-editor, GPL-3.0): the replay editor that the camera suite (`camera-suite`) is
  made from. Its own notices and its source are in that folder.
- **GTA6 Director** (MIT, Copyright (c) 2026 Marayco): how the look of a person is built once more as a whole: the order of
  the calls and the game's four routines that go with it. The code for it here is our own.
- **Darner** and **Coroq** once more: which small functions the game asks how full its streets are. The code in
  `apps/xiaohu/src/streets.rs` is our own and goes another way.
- **Tequila** (recompdev/tequila), **Beer** (readmet3xt-lab/Beer-by-Foxhound) and **Larp More Better** once more, all
  GPL-3.0-or-later: the idea of giving DLSS Ray Reconstruction the rays of the reflections as they are, and how far they went.
  **NEAT** (clemthohere/NEAT-Xbox-compatibility-layer, GPL-3.0-or-later): that the reflecting colour of skin and hair is read
  in another way for it. **Beer** 0.15.5 again, whose players found it: that single rays which meet a lamp on wet asphalt stay
  as jumping points unless they are held to those around them, that a reflection on a rough surface is best told to lie on it,
  and that the G-buffer it reads needs memory no other target shares. The code for all of it here is our own and goes another
  way.
- Mark Jarzynski and Marc Olano, "Hash Functions for GPU Rendering" (Journal of Computer Graphics Techniques, 2020): the hash
  `pcg3d` in `crates/xiaohu-gpu/src/refl_calm/raw.hlsl`.
- **Beer** (Beer-XOF/Beer, v0.15.5, GPL-3.0-or-later): crash log caller bytes and 12-row raw stack dump on jumps to unreadable addresses (`crates/xiaohu-loader/src/crash.rs`, rewritten here without heap allocation).
- **Beer** (Beer-XOF/Beer, v0.15.5, GPL-3.0-or-later): first-person recovery after putting binoculars away (`Views`/`Shown` optical-view check in `crates/xiaohu-hle/src/firstperson.rs` and `apps/xiaohu/src/hooks.rs`).
- **Beer** (Beer-XOF/Beer, v0.15.5-0.15.6, GPL-3.0-or-later): gameplay-only watcher for Direct3D 12 background shader threads (`NtGetNextThread`, `BELOW_NORMAL`, EcoQoS, soft 2-LP CPU sets in `crates/xiaohu-gpu/src/d3dbg.rs`).
- **larp** once more, and **vodka**, from which larp has part of it (GPL-3.0): the ray-traced lamp shadows above low. The
  light above the class in the byte of their atlas, the places for it in two translated programs, the mean of nine values
  and the tenth for a pixel at rest (`shaders/replace/linear_shadow_atlas.hlsli`, `emit/by_hash/shadow_atlas.rs`). That
  they are builds beside the title's own, and the choice between them, is ours.
- **larp** (GPL-3.0-or-later) again: that on an NVIDIA card a copy or an indirect fetch does not wait behind a barrier that
  names no access, the rule for it and the test on a card (`crates/xiaohu-gpu/src/barriers.rs`, `full_ahead_of_copies_for`).
- NVIDIA DLSS, frame generation, Reflex and Streamline; AMD FSR; Intel XeSS: upscaling and frame generation.
- Tracy and PresentMon: measuring frame times.

And to every tester who sent logs and reports.
