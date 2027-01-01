# Graphics inside a processor, and handhelds

Radeon 780M, 890M and the like, ROG Ally, Legion Go, the Z1 and Z2 chips. **No such PC has sent a record** (1 Jan 2027): nothing here is measured on one.
Each sentence says whether it is known (read in the code or in a player's record), reckoned from that, or a guess.

## What such a PC gets today, without any switch (known, from the code)
- It counts as a card with its own memory and half of what Windows lets it share, 8 GB at the most (`render/card.rs`, `counts_as`). So it is a small card:
  the smaller console, a picture of 1920x1080 at the most, no generated pictures by the launcher's mode (`settings/classic.rs`), rays off as on every Radeon.
- While it runs, what it may take is the larger of the two budgets Windows gives, and what it has is both together (`render/card.rs`, `raw`). What fetches
  back textures that Windows moved out rests there (`render/astray.rs`): all of its memory would pass for moved out.
- The first start's picks for it (`panels/f1/base/rig.rs`): the smaller console, 1920x1080 with FSR Quality (1280x720 drawn), textures two levels down (one where Windows gives it 4.6 GB or more as its own).
- A Steam Deck keeps the game's own 30 frames a second (`settings/by_screen.rs`). Every other one is held to 60 by a screen of 60 Hz or more.

## What a frame costs there (reckoned)
In the one long record of an RX 6950 XT (29 Dec 2026, 1920x1080 with FSR Quality, rays off, 20 looks over 38 minutes) the card worked 9.05 ms a frame in the
middle, 4.8 to 20.9. Two short records of the same card had 17.2 ms with 640x360 drawn and 17.9 with 1280x720 (a mark around every draw in both): **most of
a frame does not hang on the pixels**, so a smaller picture alone does not make the game playable.

A Radeon 780M has about an eighth of that card in 3DMark Time Spy's graphics score (about 2,800 against about 21,400; both as a web search gave them). By
that alone the same frames take about 70 ms, 14 a second, and between 36 and 160 ms. The record's console is not known, and the smaller console does less,
so: **12 to 25 frames a second in the world is the reckoning for a 780M or a Z1 Extreme at full power, 30 is not expected.** It may well be less: such a
chip shares the PC's memory and its watts with the processor, which a score does not show. A Z2 Extreme or 890M is a third faster (from memory, not looked
up), a Steam Deck little more than half as fast: not playable there.

## The switch
`XIAOHU_NATIVE_HANDHELD=1` (off by itself; `settings/handheld.rs`): four rows get a value where nobody chose one. What the player chose in F1, in the file
or in Classic stays, and so does a row's own variable. `=all` goes before the file and Classic, too (the first start wrote picks into the file, so most
testers have these rows chosen). Nothing is written. It works on any card, so that we can see the rows on ours.

| Row | Value | Why | Expected |
|---|---|---|---|
| `resolution` | 1280x720, in the screen's shape (1280x800 on 16:10) | what comes behind the upscaler is drawn at the picture's size, and so is the upscaler: AMD's page has about 3 ms for 1920x1080 on an RX 6500 XT (as a search gave it) | 2 to 4 ms of some 50 to 70 (reckoned); softer on a screen of 1080 lines |
| `upscaler_mode` | quality (853x480 drawn) | fewer pixels buy next to nothing, see above | about 3 ms against 1280x720 drawn (reckoned from the 0.7 ms of the RX 6950 XT) |
| `frame_rate` | 30 | as on a Steam Deck: 60 is out of reach, and frames between 25 and 45 come unevenly | no more frames; an even pace, less heat |
| `texture_detail` | 2 levels down with 16 GB or less, else 1 | the card's memory is the PC's: the smaller console at 960x540 is reckoned at 4.5 GB with one level less, 170 MiB less with two | fewer long frames from paging on 16 GB (a guess) |

Left out on purpose: generated pictures (AMD's page says not under 60 frames a second going in, and never under 30); crowds, traffic and draw distance
(they act at once, so a tester tries them in F1 with F9 open, one at a time; things from 70 % of the distance are the default already, `XIAOHU_NATIVE_OPTIMISED=2`);
the light estimate (off, rooms are dark).

The log says at the start: `settings: the start for graphics inside a processor is on (XIAOHU_NATIVE_HANDHELD=all): <card>, which counts as <n> MiB, in a
PC with <n> MiB; set, before the file and Classic: resolution = 1280x720, ...; left as chosen: ...`.

## Memory (reckoned)
With 16 GB the game's own memory, Windows and what the card holds (about 4.3 GB at these rows) come out of the same 16. Players with 16 GB and a card of its
own were reported near 10 frames a second in the city. So a handheld with 16 GB is expected to page there, and one with 24 or 32 GB is the one to try first.
The memory set aside for graphics in the firmware is best left at 4 GB with 16 GB: 8 leaves Windows and the game 8.

## For a tester
Put the line `XIAOHU_NATIVE_HANDHELD=all` into `victory-settings.txt` beside the starter and play ten minutes in the city by day, on mains power and in the
device's strongest mode. Look at F9 for the frames a second standing still and driving. Send `victory-report.txt` and the `record-....txt` files, the two
numbers, how much memory the device has and how much of it is set aside for graphics. Then take the line out, play the same ten minutes and send the same.

## What could stop such a PC
Nothing here touches the renderer: these are rows a player can set in F1. Two things to watch: a picture of 1280x800 is none of the title's own sizes and
takes the way of every 16:10 picture (`engine/shapes.rs`), which has not run that small; and the starter files of 29 Dec let a Radeon in only with 2 GB or
more of its own, so with the firmware's "auto" (0.5 GB) the game does not start.
