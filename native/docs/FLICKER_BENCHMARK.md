# The flicker and lighting benchmark

A short gameplay run for reproducing and comparing reports of flickering and lighting: the same place, time, weather,
camera and settings every time, pictures of a world standing still, and a moving part with its frame times. It is a
scene (`docs/scenes/flicker-test.txt`, plus nine themed suite scenes under `docs/scenes/suite/`) run by the scene
runner (`XIAOHU_NATIVE_SCENE`).

## Run it

It needs the supported game build (`b99f876b`). Run it on a **copy** of the data folder: the scene moves the player and
the game may autosave meanwhile. The scene chooses no save; the game loads what it always does. In the copy, start from
the autosave slot (`SARC0015`) rather than a manual save (`SARC0000`) so runs do not depend on a manual slot.

```powershell
$env:XIAOHU_NATIVE_DATA_DIR = 'D:\bench\data'      # a copy of your data folder
$env:XIAOHU_NATIVE_SCENE = 'D:\bench\flicker-test.txt'
$env:XIAOHU_NATIVE_SCENE_SHOTS = 'D:\bench\run-a'  # a new folder for every run
$env:XIAOHU_NATIVE_SCENE_END = 'quit'
# then start the game as usual
```

While a `benchmark` scene runs, drifting sticks or accidental nudges are ignored; press Escape in the game window to
cancel cleanly (`"outcome": "cancelled"`).

## Suite scenes

Ten scenes are included in `docs/scenes/`:

- `flicker-test.txt`: static triplet shots + 90-degree camera glide at noon in clear weather.
- `suite/spot-a-dense.txt`: dense city street scene.
- `suite/golden-hour.txt`: low-angle warm sunlight and long shadows.
- `suite/night-lights.txt`: night-time local lamps, signs, and wet/dark contrast.
- `suite/rain-wet.txt`: rainy weather with wet-surface reflections.
- `suite/fog-volumetrics.txt`: foggy atmospheric scattering and volumetrics.
- `suite/crowd-traffic.txt`: populated street with pedestrians and traffic.
- `suite/city-flight.txt`: elevated daytime glide across the skyline.
- `suite/city-flight-night.txt`: elevated night-time glide across illuminated skyline.
- `suite/streaming-glide.txt`: long camera glide stressing texture and geometry streaming.

## What comes out

In the shots folder:

- Named PNG screenshots (`*.png`): repeated frames with time frozen reveal flicker between shots.
- `sheets/`: the renderer's contact sheets for each shot, for locating the pass that goes wrong.
- `summary.json`: machine-readable summary updated at every stop.

`summary.json` has `outcome` (`completed`, `failed`, `cancelled`, or `incomplete`), one entry per stop (`passed`,
`failed` with `error`, `running`, `cancelled`, or `not_run`) with its clock, weather, wanted level, shots, and
measures (`frames`, `duration_ms`, `fps`, `p99_ms`, `worst_ms`, `unfocused`), the lines of `settings.ini`, and the
scene text. **Only `completed` is a good run.** The file is rewritten atomically at every stop, so a crash or hang
leaves `"outcome": "incomplete"`. Environment overrides (`XIAOHU_NATIVE_*`) are not recorded in `settings_ini`; note
them alongside the report.

- A `measure` during which the window showed no new frame fails its stop (`no present progress`).
- A failed stop is recorded and the next `go` runs. A failure before the first `go` ends the run.
- A `go` that does not arrive, a shot not written in 30 s, a save holding up `freeze` for 60 s, and a player ped gone
  for 120 s fail cleanly instead of hanging forever.

## Steps of its own

| step | meaning |
| --- | --- |
| `benchmark NAME` | the first step: stops are summed up in `summary.json`, and a failed one does not end the run |
| `wanted 0..5` | the highest wanted level there may be (every scene begins with 0) |
| `invincible [on\|off]` | the player cannot be hurt; every `go` turns it on |
| `glide X Y Z PITCH HEADING [FOV]` | during the next `measure` the camera glides evenly from the last `camera` to here; degrees are not wrapped, so 0 to 360 is a full turn |
