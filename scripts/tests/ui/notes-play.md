# Notes of builder 1: Play (page-play.ps1) and the page before the game (before-play.ps1)

What was run: `check.ps1 -Page Play -Build` and `-Page Before -Build` under pwsh 7 and Windows PowerShell 5.1: ok.
Each page's own self-test (`Test-NuPlay`, `Test-NuBefore`) and every shot's state ran in both PowerShells against
the face built without a window, with stand-ins for today's launcher (a harness of my own, not in the repo:
`E:\vt\tmp\swarm\ui\B\harness.ps1`), and the reading of this PC ran against today's real `Get-ReadyPlan` and
`Get-TexturesAheadLocalInfo`. NOT run yet: `launcher-gui.ps1 -New -SelfTest`, `-Snapshot`, a window, a game.

## 1. Wishes to the lead (newest first)

1. **A way in for Native's tune.** Today it can only be begun inside a running game (F1): `panels\f1\tune.rs`
   `begin` needs the game's data folder and a save to copy, writes `tune-job.txt` and starts the game anew with
   `XIAOHU_NATIVE_BENCHMARK=tune <fps> <hand>` in a copy of the data folder. The launcher cannot set that variable
   itself: the run refuses a data folder that is no copy (`scene\bench.rs`, `asked`). Wanted: a function of today's
   launcher `Start-NativeTune <fps> <hand>` that starts the game so that it begins the tune once its world is there
   (the engine needs a small switch for it). The page looks for a command of that name: the day it is there, the
   card "Tune for your PC" gets its tick and its goals and the big button calls it with 60, the screen's rate or 40
   and `$false`. Until then the card says where the tune starts today (in the game, F1) and has no tick.
2. Contract 7 calls `XIAOHU_TUNE` "Tune my PC". It is Classic's "Tune for this PC (experimental)", which tries speed
   switches while playing. It is not Native's tune and is not used here.
3. `Start-Ready` and `Stop-Ready` do nothing while `$script:GetReadyOffered` is `$false` (`Test-ReadyOn`). So the
   page uses what the card "Prepare textures" uses: `Set-TexturesAheadChoice`, `Set-TexturesAheadWorld`,
   `Start-TexturesAhead`, `Stop-TexturesAhead`; sizes come from `Get-ReadyNow` and `Get-ReadyPlan`, which only read.
   The shaders are left to today's PLAY, which makes them as its first step and shows how far it is (the frame shows
   that panel). With the switch on, `Start-Ready` could make the shaders as one step more on this page.
4. State the page reads that contract 7 does not list: `$script:TxJob`, `TxLastDone`, `TxLastFailed`,
   `TxConfirmKind`, `TxUserPicked`, `TxMode`, `TxSizeGB`, `TxWorldOn`, `TxWorldReqGB`, `TxWorldNo`, `TxPacked`,
   `TexturesAheadOffered`, `TexturesAheadKeepFreeGB`, `ReadyLook`, `PlayLimit`, `Engine`. None is written.
5. For builder 3, the row "Before you play" of Settings. New keys in launcher.ini, only added:
   `before_play_remember` (1), `before_play_world` and `before_play_tune` (0 or 1), `before_play_goal`
   (60, screen, picture), `before_play_size` (10, 20, 30, -1 for everything), `before_play_tuned` (1 once the
   launcher has started a tune), `play_crash_said` (the log of the crash that was said). "Ask me again" is: take
   `before_play_remember` away. "Open" is: `Show-NuPage 'Before'`.
6. For builder 4: after a crash the first button opens Help and calls `Start-Report`. Say if Help wants it otherwise.
7. "Choose the folder" (the game was not found) opens Settings for now, where the row Game folder will be.
8. The pad's X and Y (contract 15, 4): Y is "Just play" on the page before the game; its hint is set for then.
9. A style wish, not pressing: a card that is a radio button (`NuChoice` lays its content out in one row, so a
   title with wrapping labels under it cannot be one control). The three looks are a `NuChoice` with the labels
   under it, outside the control.

## 2. Today's functions the pages call

- `Start-Game`: today's PLAY. It pauses a running preparing by itself (`Stop-TexturesAheadForGame`), asks what it
  has to ask in today's overlay and boxes, and makes the shaders as the first step of a start of Native.
- `Get-ReadyNow`, `Get-ReadyPlan` (get-ready.ps1): only read. The plan without a choice is 30 GB of textures and
  25 GB of the world, less where the room is short; `Out` says why neither: `hdd`, `unknown`, `room`, `have`.
  `have` (more lies there than the plan would make) is shown as ready, not as left out.
- `Get-TexturesAheadLocalInfo`, `Get-TxCacheSsd`, `Get-TexturesAheadAllGB`: the drive, its free room, what lies there.
  It lists a folder, so the page reads it when it opens and every five seconds, not twice a second.
- `Set-TexturesAheadChoice <mode> <GB>`, `Set-TexturesAheadWorld $true <GB>`, `Start-TexturesAhead`,
  `Stop-TexturesAhead`: the size, the world's tick, start, pause. `Start-TexturesAhead` stops with a question
  (`$script:TxConfirmKind`) before more than 100 GB or before something is made anew: the page asks it with
  `Show-NuAsk`, and its Yes and No press today's `TxConfirmYesBtn` and `TxConfirmNoBtn`.
- `Format-TxDuration`: the time left, from the seconds today's program says while it runs. Before it runs nobody
  knows how long it takes, and the page says no number.
- `Request-ReadyLook`: asks beside the window whether the shaders are made (every five minutes at most, never in a
  test or a picture). Only where the answer is "not made" the page says that the first start prepares the game.
- `Invoke-Ask 'wish:fps|balanced|picture'`: a look. `Get-AskNow`, `Get-AskPc`, `Get-WishPlan`: what each look sets
  on this PC; the labels under a look are the parts of that plan (frame generation, picture, ray tracing), without
  the mode and without numbers. To be tried in a window: `Invoke-Ask` fills today's card (`Show-AskCard` calls
  `UpdateLayout` and `BringIntoView` on a card that is not on screen).
- `Read-LauncherIni`, `Write-LauncherIni`: the keys of wish 5. `Get-ScreenHz`: the goal "the rate of my screen"
  (offered from 61 to 500, as Native's F1 does). `Start-Report`: after a crash.
- Read only: `$script:Readings` (GameDir, GpuName, CardMB, Cpu.Cores, PhysicalCores), `$script:LastRunSummary`
  (HasRun, Title, Kind, LogName), `$script:PlayLimit.Fps`, `$script:RunFacts.Minutes`, `$script:ReadOnlyMode`.

## 3. Today's controls the pages press or read

- page-play.ps1: DlssNoticeCard, DlssNoticeGetBtn, DlssNoticeText, DriverDownloadBtn, DriverNoticeCard,
  DriverNoticeText, HungLauncherCard, HungLauncherCloseBtn, HungLauncherText, PlayBtn, UpdateBanner,
  UpdateBannerSub, UpdateBannerTitle, UpdateLaterBtn, UpdateNowBtn, WeakCpuCard, WeakCpuText, WeakCpuUseBtn.
- before-play.ps1: PlayBtn, TxConfirmNoBtn, TxConfirmText, TxConfirmYesBtn.

## 4. Today's parts still shown through Move-OldPart

None by these pages. The frame shows `PrebuildOverlay` (shaders at the first start, the second engine's setup).

## 5. What of today's launcher has no place in these pages yet

- Prepared data: a size between the three and everything (the slider, 10 to 135 GB), the world's own size (25 or
  50 GB), "Less room", another drive for it, "Delete prepared textures", the measured "helps on this drive" line,
  the line after an update of the game ("Renew"). All on today's card "Prepare textures": to Settings > All.
- Play: the list of modes and the render scale (the three looks take their place; by name in Settings > All), the
  fourth answer "Like a PS5 Pro", Undo of a look and "what stays on" (today's `AskCard`), the question "How did it
  run?" after a session, the 60 fps card (`SixtyCard`), graphics memory (`VramBox`), "Prepare shaders" by hand,
  the playthrough row, the choice of the engine, "Report of the last run" after a normal end.
- The PC line shows the first of four of today's notices in today's words, which can be more than one sentence:
  driver, missing DLSS or FSR files, a second launcher that hung, the weaker processor. Not yet: a failed start of
  Native (`Show-EngineFail`), the second button of the driver notice ("Play anyway", "Do not show again").
- An update is shown as a row with today's two buttons. "Update and play" of the spec is not built: what today's
  `Start-UpdateInstall` does after the update was not read to its end.
- After a crash: one sentence and two buttons, once for each crash. It says what is known ("stopped unexpectedly
  last time"), not that the saves are safe, and it makes a report; it sends nothing.
- New in 4.3: the tiles have their keys and one button each, no drawings yet. The Replay Editor's button goes to
  Mods (installing is builder 2's); Photo Mode and Tune my PC explain themselves in one sentence.
- Before the game, below 1000 wide: the two cards stand one under the other and the page scrolls; the big button
  is not held at the bottom.
