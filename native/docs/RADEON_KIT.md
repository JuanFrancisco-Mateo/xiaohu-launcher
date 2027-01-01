# The Radeon test kit (`RADEON-TEST.cmd`)

We have no AMD card. This one file lets a player with a Radeon RX 6000, 7000 or 9000 tell us what nine switches are worth there, and whether one of
them stops the card. It is for the released **4.2.4** (`3a7f0f214`): every switch in it exists there, so a player needs nothing new but the file.
Nothing is published by it and nothing is sent: the player sends the report.

## For the player
1. Play Native once from `Xiaohu-Launcher.cmd` until you can walk about in the city, save, close the game, wait a minute.
2. Save your work in other programs. If you have your own tuning in AMD Software (overclock, undervolt, fan curve), export it first: a switch that
   stops the driver can put it back to defaults.
3. Put `RADEON-TEST.cmd` into your Xiaohu folder, beside `Xiaohu-Launcher.cmd`, and double-click it. Read the window, press Enter.
4. Leave the PC alone for about an hour. The game opens and closes up to twelve times. The window names the run that goes on: if the picture looks
   wrong, write that name down.
5. At "All done" there is one text file on the Desktop, `xiaohu-radeon-report-<date>.txt`. Look through it, then send it with a line about what you saw.

Ctrl+C in the kit's window stops it early; it still writes the report of what ran. Saves and settings are only copied, into the temp folder, and the
copies are deleted; in such a run Native writes no save of the game.

From a command line it takes `-XiaohuDir "<folder>"`, `-GameDir "<folder>"`, `-Only <run>[,<run>]`, `-SceneSeconds <n>`, `-AnyCard` (our own trials on
another maker's card) and `-NonInteractive`. Folders may have spaces, brackets, ampersands and apostrophes in them: the .cmd hands the line over in a
variable and the kit takes it apart itself.

## What it does
* One run that is not counted (60 s), Native as it is (`base-first`), one run for each switch, Native as it is once more (`base-last`).
* Every run is the same drive: `XIAOHU_TEST_SCENE=city-day,seat=foot,for=200`, noon, sunny, the clock held, on foot along the same street by the
  clock (`BENCH.md`). Ray tracing off, no generated frames, no limit of frames, no mods, FSR as the upscaler; size and quality are the player's own.
  The report says for each run whether it went the same points as the first base run (`way`; a run that got a point further went the same way).
* Every switch's variable is set to `0` in every run, and the run's own to `1`: so a run differs from the base by one switch whatever the player's own
  lines say. `SECOND_QUEUE`, `PC_COMPUTE_WAITS` and `PC_EXACT_WAITS` are held at `0` too.
* `XIAOHU_NATIVE_RECORD=radeon` is on, as the launcher has it on a Radeon, so a lost card leaves Native's own record. It marks every draw for the
  first two minutes of the world, which costs a Radeon 5 to 14 % (reckoned from two players' records, `E:\vt\tmp\swarm\a\03\notes.md`). So the mean,
  the slowest hundredth and the card's time count only from when the record says "from here on at each change of targets" (the kit watches for that
  line; on our RTX 4070 that left 146 of 200 s), or from 85 s behind `READY` where it does not see it, to the drive's `END`.
* **Long frames** (over 33, 50 and 100 ms, and the longest) are counted over the whole drive, `READY` to `END`, for every run, and with them the
  pipelines a draw stood for (the log's `a draw waited .. ms for it (from disk | compiled)`) and the log's last `pipelines:` line.
* A run that loses the card (`0x887A0005/6/7`, Windows' event 4101) or ends by itself is written down and not tried again. After a lost card the kit
  waits until Windows says the card works. After a second one it ends. `near-written` is left out where `near` did not come through.
* The report is one text file: the PC (card, driver, Resizable BAR, processor, Windows, memory), a table of the runs, for each run how long its
  start took, its long frames, what the card's time went to and the log's lines that say a switch is in force, for a failed run the end of its
  log and Native's record, and the same table once more for a program. It is made of numbers and chosen lines; names, folders, addresses and keys
  are taken out, and a line that still has a path or one of the PC's names in it at the end is left out whole and counted. Of other adapters only
  real cards are named.

## The nine, in the order they run
First the two that count by their long frames; then from what can only change the picture to what no Radeon has run. All are off by themselves on
a Radeon in 4.2.4, need no new pack, and count with an AMD card (read in the code of `3a7f0f214`). "Expected" is an estimate from players' logs of
4.0 and 4.1 (`E:\vt\tmp\swarm\a\01\table.md`) and from A02's list (`a\02\defaults.md`): nobody has measured any of them on a Radeon.

| Run | Variable `XIAOHU_NATIVE_...=1` | What | Expected, and why | For the tester: the log's line, what to look at |
|---|---|---|---|---|
| `relatives` | `PC_RENDER_RELATIVES` | "Shorter shader waits": a draw takes the other form of its pipeline while its own is not there | **fewer long frames, no higher mean.** On an RX 6950 XT the windows with a compile had a worst frame of 165 ms against 20 (A01); at least one in five of those waits goes (A02). AMD's compiler makes nothing more for it | `a draw takes the other form of its pipeline`; long frames against the base runs'; things that should fade in and are there at once |
| `more-shaders` | `PC_RENDER_AHEAD_COMPLETE` | "Load more shaders at the start". Only on a PC with more than 16 GB of memory (the engine rests it below, and so does the kit) | **fewer long frames; the start takes longer** (the report's `start` column). Not known how many pipelines it has ready that a start has not | `a start fills the pipeline room`; long frames, and `start` against the base runs' |
| `fsr31` | `RADEON_FSR31_DEFAULT` | RX 6000 and 7000: FSR 3.1 where AMD's library would take FSR 4 | shorter `upscaler` (0.8 ms of 17 on an RX 6950 XT at 1080p, which FSR it was is not known). Left out on an RX 9000 | `FSR: made for at most ..: 3.1.x` (the base run's line names what answers today); thin lines far away |
| `post-rest` | `PC_POST_REST` | bloom and the brightness pyramid every other pair of frames, no `CS_DepthUpscale` | fewer compute programs, the largest named cost on every Radeon (2.4 to 9.8 ms) | `the engine: post_rest: on`; glow around lamps, brightness that pumps |
| `sky-rest` | `PC_SKY_REST` | sky, clouds and atmosphere every other pair of frames | as above | `the engine: sky_rest: on`; clouds that move evenly |
| `discards` | `PC_DISCARDS` | depth the engine says is not needed is not copied | fewer copies and layout changes (1.2 ms a frame on RDNA2 for layouts, clears and copies together) | `the engine: discards: on`; holes, things that show through |
| `submit-batch` | `PC_SUBMIT_BATCH` | up to 16 lists handed to the card in one call | 43 to 66 lists a frame on a Radeon; the driver's processor time (AMD: "minimize the number of command buffer submissions") | `the engine: submit_batch: on`; stutter |
| `near` | `PC_RENDER_NEAR` | targets and depth rest in `DIRECT_QUEUE_COMMON`. RX 6000 and 7000 only | "back to the layouts between lists" is 0.58 ms on an RX 6950 XT against 0.10 to 0.15 on RDNA4: most of 0.45 ms at 1280x720 drawn, more with more pixels (A04). Next to nothing on an RX 9000, so left out there | `targets and depth rest in DIRECT_QUEUE_COMMON`; flicker, black or coloured squares |
| `near-written` | `PC_RENDER_NEAR` and `PC_RENDER_NEAR_WRITTEN` | the same for what shaders write. RX 6000 and 7000 only | a little more of the same | `what shaders write have the direct queue's own layouts`; wrong light |

What to send us is the same for all: the report. To try one alone: `RADEON-TEST.cmd -Only near` (several with commas).

**Not in it, and why.**
* What the notes of this round warn of for the card itself:
  `SECOND_QUEUE` (the two programs that gather light would go to a queue of their own, out of reach of the wait that is there because Radeons are
  reported to stop at them, and they run without ray tracing too: A07, A15; A02: "High: all four hangs stand inside runs of compute programs").
  It can come back with A07's `RADEON_SECOND_QUEUE`, which is not in 4.2.4.
  `PC_COMPUTE_WAITS` and `PC_EXACT_WAITS` (smaller waits than one for everything, where other makers' drivers are known to let things through:
  `render/waits.rs`; A02 "leave as it is", A03, A24 "a wrong picture or a lost card for under 1 %").
* `PC_WAITS_BUT_TARGETS` and `PC_NOREBAR_WINDOW` count with an NVIDIA card alone (`render/layouts.rs`, `render/cvv.rs`): on a Radeon a run with them
  measures nothing. `PC_ROWS_ASKED` is on by itself.
* `RADEON_KILLS_GO_ON` and the other switches of the programs need the pack made anew, twenty minutes on a first start.
* Everything for ray tracing: every RX 9000 with rays has lost its card, so rays want a kit of their own, for the RX 6000 and 7000 first.
* What is newer than 4.2.4 (A04's `PC_LAYOUT_LEDGER`, A02's `RADEON_SINGLE_TARGET`, A07's, A03's): one entry each in `$Switches` once a release has them.

## Reading a report
* Hold a switch against the mean of the two base runs, and believe nothing smaller than what those two differ by (the report says how much: 1.1 %
  on our RTX 4070).
* `relatives` and `more-shaders` are held against the base runs' long frames, not their fps. Those differ much from run to run (12 and 4 over 33 ms in
  our two base runs), so one report shows little: it takes several cards, or the same switch several times (`-Only relatives`).
* `force: NO` means the log never said that the switch took hold: the run's numbers are a third base run, no more. The base runs say which switches
  the log names as off ("off, as the log says"), which shows that the words the kit looks for are the log's.
* `way: OTHER` means the drive went other points: leave that run out.
* A switch goes on by itself for a family only after several cards of that family, on more than one driver, with no lost card and no wrong picture.
  One family's runs say nothing about another's.

## Changing it
The table `$Switches` at the top of the PowerShell part is all there is to a switch: its run's name, the variables, the families it is for, the memory
it needs, a run that must come through before it, whether it counts by long frames, and the words the log writes when it is in force and when it is
off. `RADEON-TEST.cmd -SelfTest` tries the kit's reading, cleaning and planning without the game; `scripts\tests\radeon-test.ps1` does that, starts
the kit through `cmd.exe` with awkward folders in both PowerShells, and runs the whole sequence with a made-up PC and a made-up Native. Neither
starts the game.

**Tried for real:** once, on our RTX 4070 with `-AnyCard -Only near` (1 January 2027): four runs, no crash, `near` in force by the log. That trial
found three faults, mended since: a status line with "0 panics" in it was taken for a crash; the card's memory was read as 4095 MB without
administrator rights, which also chose the smaller default size; and a drive that got one point further counted as another way. **On no Radeon yet.**
