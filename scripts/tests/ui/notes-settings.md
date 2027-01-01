# Notes of the page Settings (builder 3)

State on 1 Jan 2027: the quick check passes under pwsh 7 and Windows PowerShell 5.1 (`check.ps1 -Page Settings -Build`).
`Test-NuSettings` has not run inside the launcher yet (no window before the release). It did run, whole, without a window and
without today's launcher, against stand-ins: `E:\vt\tmp\swarm\ui\3\try.ps1` (builds the face from its XAML as `check.ps1 -Build`
does, wires the page, runs its self-test, times the search on 400 made-up rows). So: what the page does with made-up facts is
proved; what today's functions do when the page calls them is not.

## 1. Wishes to the lead, newest first

1. **Which ten rows.** Two lists of ten exist. spec.md 8 (picture 09): Look and speed, Real light, Extra-smooth motion, Before
   you play, Screen, Language, Saves, Keys and controller, Game folder, Advanced. The judge's ten (judgement.md 3): Picture size,
   Sharpness, Ray tracing, Extra frames, Aim for 60 fps, Frame limit, Texture detail, HDR, Screen, Language. I built the first
   level as spec.md has it, and the judge's ten are the group "Most used", first in Advanced, each with its control. Six of the
   judge's ten are therefore one click away and not on the first level. Say if it is to be the other way round.
2. **The game folder.** Today's "Browse..." (`GameBrowse`) is made in code (launcher-gui.ps1 10667), not in the XAML the quick
   check reads, so `Invoke-OldClick 'GameBrowse'` fails the check. The page presses it through `Get-OldPart` (see
   `Invoke-NuSettingsFolder`). Wanted: the check knows the names made in code, or that click's body becomes a function.
   The same holds for `Dlss5Pick` (10671): your own DLSS 5 file has no place in the page yet for that reason.
3. **Before you play.** The row needs two functions of that page's builder: `Get-NuBeforeRemembered` (true or false) and
   `Clear-NuBeforeRemembered`. While they are not there the line says nothing of "remembered" and the button is "Open"
   (`Show-NuPage 'Before'`). The page looks for them by name; nothing else is needed once they exist.
4. **Saves.** Today's launcher has no "Back up now" that I found (no function, no button of that name). The row opens Help.
   If builder 4 makes one, tell me its name; the line "Last backup: ..." waits for the same.
5. **A style for a row that takes the focus whole** (spec.md 8: "the whole row takes focus"). Today the controls take it.
6. **"Affects fps"** (spec.md 9, a chip): nothing in the model or in the judge's table says which rows do. Left out.
7. **Twelve languages** is not said in the Language row: the launcher has eleven (CONTRACT.md 15.2).

## 2. Today's functions the page calls

- `Invoke-F1SettingChange $Item $ChoiceId` (19405): the write of every row with a control, on the first level and in
  Advanced. Read: it reads the file again, writes the row's lines, marks them as chosen by hand, tells Native
  (`Set-NativeChosenFromRow`), then `Update-SettingsUi`, which makes `$script:F1Model` anew. It sets `$ui.SetStatus.Text`
  and `$ui.PadStatus.Text` (off screen; harmless). Not run by me.
- `Invoke-Ask "wish:fps|balanced|picture"` (20006): Look and speed. Read: needs `$script:Readings`; writes the wish and its
  lines with Undo, then `Update-AfterAsk`. The three radio buttons cannot be pressed until the PC is read. Not run by me.
- `Update-SettingsUi -IfChanged` (19473): every two seconds while the page is open, so that what F1 saved is seen. Read: it
  returns at once while the file's stamp is the same.
- `Read-LauncherIni $script:SettingsDir`: the wish now (`wish`).
- `Read-NativeTable $repo`, `Get-NativeRowNote` (launcher-native.ps1 1325, 1551): which rows only Classic had, and today's
  word under such a row. The table is read once, when Advanced first opens.
- `New-F1SliderControl $Item` (18920): today's slider for the rows that have one. It saves by itself through the same
  write. KNOWN limit: after a change from elsewhere it is not set anew until the list is drawn again.
- `Test-ModeFrameGen`, `Get-SixtyGpu`, `Get-SettingsPath`, `Read-VictorySettingsMap`, `Get-NativePlace`, `Set-Status`.
- Intel XeSS (post/e-6): `Get-NativeXessState $repo $menu $place $card $lang` decides whether the button stands (State
  `offer` or `fetch`) and gives its words; `$RunXessFetch` (today's block, 22474) with `Start-Background` fetches (without
  `-Start`: that ties a job to a start of Native); `Set-NativeXessChosen (Get-SettingsPath) $place` writes the choice. The
  question before the fetch is `Show-NuAsk` with launcher-native.ps1's own words (`What`, `Ask`, `Button`). Where the files
  are here already (`Ask` is empty) the press is the choice and nothing is asked. Not run by me against the real functions.
- State read: `$script:F1Model`, `$script:F1Schema`, `$script:F1RtDefault`, `$script:Mode`, `$script:Engine`,
  `$script:ShowClassic`, `$script:Readings.GameDir`, `$script:Pad`, `$script:ReadOnlyMode`, `$script:SettingsDir`, `$repo`,
  `$scripts`.

## 3. Today's controls it presses or reads

As the quick check prints it: `AdvancedExpander`, `CloseOnPlayChk`, `PrebuildPrefBox`, `ShaderFolderBox`, `ShowClassicChk`.
Beside the check: `GameBrowse` through `Get-OldPart` (wish 2).

## 4. Today's parts still shown through Move-OldPart

Each is moved under the list of Advanced when its entry's "Show" is pressed, and looks as today.
- `AdvancedExpander`: the settings file line by line, lines pasted in, the profiles, Reset to defaults (and its question,
  CONTRACT.md 14). Missing to replace it: a list of the file's lines and a paste box in the new look.
- `ShaderFolderBox`: where the prepared files are kept, with its folder picker. Today's code shows it only where it applies.
- `PrebuildPrefBox`: what Play prepares first. It belongs to Before you play once that page has the choice.

## 5. What has no place in the page yet

- The accent colour (`AccentChoices`; CONTRACT.md 15.5 is the lead's).
- Your own DLSS 5 file and the Radeon file (wish 2; CONTRACT.md 14 gives them to Settings > All).
- `StrayBox` (a settings file of another name found), `SetShaderBox` with "Prepare shaders now", `FlipCoverBox`,
  `PipeLruCapChk`, `SetOpenFolder`, `SetReload`.
- "Screen: shown only with two or more screens" (judgement.md 3.9): the row shows whenever today's model has it; the page
  knows no count of screens.
- "Automatic" of ray tracing and of extra frames: the two switches are On and Off. Where nobody chose, the switch shows
  what this PC does by itself (rays: `$script:F1RtDefault`; frames: by the mode, which is wrong where the card cuts them).
  The row's "Default" is reached in Advanced.
- The place of an F1 row is its tab in F1 (from the judge's table), not its name there, which can differ from today's.

## How the search is built, and how fast

One table per model: every row of every tab once (a row on two tabs stands under the later one and is found by both),
plus seven things of the launcher that are no rows. Each has one string in small letters of everything it is found by: new
name, today's name, its English name, its text, its id, the names of its lines in the file, its old tab, its tab in F1,
and old words kept in the page ("mode 7", "series x", "render scale"). A search is one pass with plain string look-ups.
Measured without a window on 407 rows (pwsh 7 / Windows PowerShell 5.1): the table 37 / 44 ms, made when Advanced opens or
the language changes; a search 1.3 / 0.6 ms; 24 rows drawn 31 / 42 ms; the same rows set again after a change 3.6 / 3.2 ms.
Opening Advanced the first time took 84 / 98 ms there, which is more than a blink (50 ms), once.
