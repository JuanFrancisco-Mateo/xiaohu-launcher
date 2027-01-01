# The new face of the launcher: contract for its builders

Branch `post/ui` (from `post/next430`), for the version after 4.3.0. What it must look like: `E:\vt\tmp\swarm\ui\FINAL`
(`spec.md`, `final.html`). Which setting goes where: `E:\vt\tmp\swarm\ui\D`. This file says how the parts fit together.
It is changed by the lead only. A builder who needs something changed writes it at the top of his page's notes file
(see 12) and goes on with what he has.

Marks used below: KNOWN = read in the code. RECKONED = follows from what was read, not yet run. OPEN = to be settled.

## 1. The rule above all

Since 4.3.1 the new face is the one that opens. Today's launcher stays whole behind it, as its model and as the way back.
The logic stays today's functions. A page calls them. A page never copies them and never changes them.

The developers' files (this one, the notes, `check.ps1`, `texts.ps1`) stand in `scripts\tests\ui`, because everything of
`scripts\` but its tests goes into the players' zip. `scripts\tests\new-face.ps1` proves that `scripts\ui` holds only what
the face loads.

## 2. The switch

- Nobody chose: the new face (`$NewFaceByDefault` in launcher-gui.ps1, the one line to put the old one in front again).
- launcher.ini `new_face=0`: the old face, chosen under Settings > Advanced > The old launcher. `new_face=1`: the new one,
  chosen by "New launcher" among the old face's quick links. Both close the window and open the launcher again.
- `XIAOHU_LAUNCHER_NEW=0` or `=1` goes before launcher.ini.
- Where the new face does not load or build, the old one opens by itself and says so in one sentence. The same where the
  last start with the new face never came to be drawn: `new_face_open=1` stands in launcher.ini from the moment the face is
  put up until its first beat. Nothing is remembered of that: the next start tries the new face again.
- For `-SelfTest` and `-Snapshot` only the written `-New` counts, so that today's tests test today's launcher on every PC.
- `-NewPage <Play|Before|Mods|Settings|Help>` (only with the new face): the window opens on that page; the self-test
  and the snapshot do that page alone.
- `$script:NuOn` is true while the new face is the one on screen.

## 3. How it is loaded (KNOWN)

`launcher-gui.ps1` runs from top to bottom: logic (lines 1 to 9900), the XAML of today's window (11100 to 13554), the
window built from it (`$window`, `$ui`, 13564), today's window functions (13595 to 25490), then the tail, which shows it.

With the new face all of that still happens. Then, just before the window is shown, its content (the root of all
`$ui` controls) is taken out and the new face is put in (`Enter-NuFace`). So there is one window, and it is today's:
closing and what is asked before it, minimising while the game runs, the boxes today's code shows with the window
as their owner, the one-launcher-per-folder mark and the pad's timer all stay today's, unchanged. Today's content
lives on outside the window, never on screen, as the model behind the new face (see 7): its controls still hold
their state and run their handlers. Where the new face does not build, nothing is swapped and today's launcher opens.

`scripts\ui\frame.ps1` is dot-sourced at the tail of `launcher-gui.ps1`, at script level, and it dot-sources the five
page files. So every function and variable of today's launcher is in reach of a page, and everything a page defines
lands in the same script scope. That is why every name of ours carries `Nu`.

The only lines added to `launcher-gui.ps1` (fifteen, lead only, each marked `# new face`):
1. in `param`: `[switch]$New` and `[string]$NewPage = ''`;
2. where the script starts itself again for STA: both are passed on;
3. before the headless self-test: `-New -SelfTest` goes on to the window part instead;
4. at the tail, before `if ($Snapshot) { Invoke-Snapshot }`: the frame is loaded; with `-New` its own snapshot or
   self-test runs and ends the script;
5. before `$window.ShowDialog()`: `Enter-NuFace`.

Two things of today's window the frame takes the place of, by standing after them or before them, without a change
to today's code: `Invoke-PadAction` (the frame defines it again: the tabs and Back are ours) and the window's keys
(the frame sees each key first; Ctrl+1 to 9 and Ctrl+Enter of today's window act on pages that are not on screen).
## 4. Files and who owns them

| File | What | Owner |
| --- | --- | --- |
| `scripts\ui\frame.ps1` | window, styles, colours, tabs, focus, keyboard, pad, status, texts, bridges, test and snapshot runs | lead |
| `scripts\tests\ui\check.ps1` | the checks without a window and without the launcher (see 10) | lead |
| `scripts\tests\ui\texts.ps1` | the texts into the language files, and what each language lacks (see 8) | lead |
| `scripts\ui\files-place.ps1` | on which drive the shaders and the prepared world lie, and the question for another | lead |
| `scripts\ui\before-first.ps1` | the three steps of a new download, on the page Before | first steps |
| `scripts\ui\page-play.ps1` | Play | builder 1 |
| `scripts\ui\before-play.ps1` | the page between Play and the game | builder 1 or 2 |
| `scripts\ui\page-mods.ps1` | Mods | builder 2 |
| `scripts\ui\page-settings.ps1` | Settings: ten rows, and all with search | builder 3 |
| `scripts\ui\page-help.ps1` | Help: this PC, report, saves, keys, the rest | builder 4 |
| `scripts\tests\ui\notes-<page>.md` | what the page uses of today's launcher, and wishes to the lead | the page's builder |

A builder changes his own page file and his own notes file, nothing else: not `launcher-gui.ps1`, not another page,
not `frame.ps1`, not `locales\*.json` (see 8). Each builder works in a checkout of his own made from `post/ui`; the
lead joins the branches. ASCII only, as today. Windows PowerShell 5.1 and PowerShell 7 both: no `? :`, no `??`,
no `&&`, no `-Parallel`, no `[type]::new()` on WPF types where `New-Object` does it, no `using`.

## 5. What a page file holds

`<P>` is the page's id: `Play`, `Before`, `Mods`, `Settings`, `Help`. Four functions, all needed:

| Function | Does |
| --- | --- |
| `Get-Nu<P>Xaml` | returns the page's XAML as one string: a fragment, its root `<Grid x:Name="Nu<P>Root">`, no `xmlns`, no `Window`. Takes no arguments, touches no control, reads no file: the quick check calls it without a window. |
| `Connect-Nu<P>` | wires the page's controls. Called once after each build of the face (the face is built again when the language changes). Attaches handlers to `$nu` controls only, never to `$ui` controls, timers or the window: those would pile up. |
| `Update-Nu<P>` | refreshes the page from today's state. Called when the page opens, after each action, and about twice a second while the page is open. Must be cheap: keep a stamp of what was shown and leave the controls alone while it is the same. Never starts work by itself more than once (see 9). |
| `Test-Nu<P>([scriptblock]$check)` | the page's self-test, in today's form: `& $check <true or false> '<what was proved, in plain words>'`. The face is built off-screen before it runs. It leaves everything as it found it. |

Two more, when the page wants them:

| Function | Does |
| --- | --- |
| `Get-Nu<P>Shots` | the states to draw for `-Snapshot`: a list of `@{ Name = 'ready'; Set = { ... } }`. `Set` puts the page into that state with made-up facts (see 10). Without it one picture is drawn as the page stands. |
| `Close-Nu<P>` | called when the page is left: stop what only the open page needs. |

At load a page file does three things only: defines functions, gives its English texts (`Add-NuEnglish`, see 8), and
makes its own state table `$script:Nu<P>State = @{}`. What the page must remember across a rebuild lives there, not
in controls. Nothing else runs at load: no file read, no process, no control.

## 6. Names of controls

- Every `x:Name` starts with `Nu` and the page's id: `NuPlayBtn`, `NuBeforeReadyBar`, `NuModsSearch`, `NuSetRow3`,
  `NuHelpReportBtn`. The frame's own start with `NuFrame` or `NuTab`. The quick check fails a name without its prefix.
- `$nu['<name>']` is the control. `$nu` is filled anew at each build. `$ui` is today's window: see 7.
- `Nu<P>Focus` (optional): the control that gets the focus when the page opens. Without it the first one that can.
- Fixed by the frame, for tests and for the pad: `NuFrameRoot`, `NuTabPlay`, `NuTabMods`, `NuTabSettings`,
  `NuTabHelp`, `NuFramePages` (holds the five roots), `NuFrameStatus`, `NuFrameGame`, `NuFrameAsk` (the small question
  over the page), `NuFrameOld` (where a part of today's window is shown, see 7).
- Rows a page makes in code (a list of mods, of settings) need no name; keep them in `$script:Nu<P>State`.

## 7. Today's launcher as the model: what a page may call

Three ways, in this order of liking.

**A. Call today's functions and read today's state.** Never write today's `$script:` state directly; call the function
that does.

State a page may read (KNOWN to exist; `$null` until read in the background):
`$repo`, `$scripts`, `$script:SettingsDir`, `$script:ReadOnlyMode`, `$Snapshot`, `$SelfTest`, `$script:XiaohuVersion`,
`$script:Readings` (this PC: `GameDir`, `GpuName`, `CardMB` and more), `$script:Mode`, `$script:Recommended`,
`$script:ShaderStatus`, `$script:LastRunSummary`, `$script:RunFacts`, `$script:F1Schema`, `$script:F1Model`,
`$script:Engine`, `$script:Playthroughs`, `$script:Jobs`, `$script:GameStateNow` and `$script:GameStateSaid` (whether
the game runs, and today's words for it).

For every page: `Read-LauncherIni $script:SettingsDir`, `Write-LauncherIni`, `Get-SettingsPath`, `Read-SettingsFile`,
`Read-SettingsForChange`, `Set-SettingEntry`, `Remove-SettingEntry`, `Write-SettingsFile`, `Set-Status`,
`Start-Background` (work off the window's thread; its `Done` block runs on it), `Get-AskLanguage`, `ConvertTo-XmlText`.
Saved files and their keys stay exactly as they are.

By page (KNOWN to exist by name and line; what each does in every case is for the page's builder to read before he
calls it, and to write into his notes file):

- Play: `Get-PlayCommand` (1159), `Read-LastRunSummary` (970), `Update-LastRunCard` (20356), `Start-UpdateCheck`
  (16396), `Start-UpdateInstall` (16497), `Get-WishNow`, `Get-WishPlan`, `Get-WishChanges`, `Save-WishChanges`,
  `Undo-WishChanges`, `Get-WishRowState` (launcher-wish.ps1), `Test-PlaythroughReady`, `Start-Playthrough`. The three
  looks (Balanced, Smoother, Prettier) are the three wishes `balanced`, `fps`, `picture` (`Invoke-Ask 'wish:fps'`).
  "Tune my PC" is Native's own tune, begun in the game (F1) until `Start-NativeTune` is there (15.4); it is not
  `XIAOHU_TUNE`, which is Classic's "Tune for this PC (experimental)".
- Before: `Get-ReadyPlan`, `Get-ReadyView`, `Get-ReadyNow`, `Start-Ready`, `Step-Ready`, `Stop-Ready`,
  `Stop-ReadyForGame` (get-ready.ps1), `Test-TexturesAheadShouldAskOnPlay`, `Resolve-TexturesAheadPlayAskResult`
  (textures-ahead.ps1), `Invoke-TxPlayAskCheck`, `Complete-TxPlayAsk`, `Save-TxPlayAsked`, `Start-Game` (21294),
  `Start-GameNow` (20952), `Start-NativeGame` (22278), `Get-ChosenEngine`. Warning, KNOWN: `Start-Game` asks its
  questions in an overlay of today's window (`PrebuildOverlay`). The frame shows that overlay inside the new window
  whenever it comes up (see C), so nothing is asked unseen; this page's job is to ask first, so that it seldom does.
- Mods: launcher-mods.ps1 (`Get-EffectiveModsCatalog`, `Select-BrowseMods`, `Invoke-RefreshModsCatalog`,
  `Get-BrowseModInstallStatus`, `Install-BrowseMod`, `Remove-BrowseMod`, `Set-BrowseModEnabled`,
  `Read-InstalledBrowseMods`, `Get-CachedModImagePath`, `Invoke-FetchModImage`, `Read-ModFavourites`,
  `Toggle-ModFavourite`, `Get-BuiltinReplayEditorStatus`, `Install-BuiltinReplayEditor`, `Remove-BuiltinReplayEditor`,
  `Find-WrongPlaceMods`, `Copy-WrongPlaceModsToNative`, `Get-BrowseModsText`), `Get-ActiveModsContext` (13720),
  `Test-ModsGameRunning` (14128).
- Settings: `New-F1SettingsModel` (2581), `Get-F1SettingCurrentValue`, `Get-F1ChoiceSpec`, `Get-F1Slider` and its
  kin, `New-F1SettingRowControl` (18985: today's row, ready made), `New-F1SliderControl`, `Save-F1Slider`,
  `Update-SettingsUi` (19468), `Reset-SettingsFile`, `Read-LocaleCatalog`, `Resolve-LocaleText`,
  `Get-DesiredLocaleTag`.
- Help: `Start-Readings` (17553), `$SysRows` with `$ui["Val<Id>"]` (this PC's rows), `Start-Report` (19571),
  `Update-SavesUi` (15702), `Get-EngineSaveSummary`, `Get-EngineSavePaths`, `Update-TrophiesUi`, `Show-PadPage`.

**B. Where today's logic sits in the click of a button and not in a function: press that button.** The bridges of
the frame, and the only way a page touches `$ui`:

| Bridge | Does |
| --- | --- |
| `Invoke-OldClick '<name>'` | raises the click of today's button; its handler runs as if pressed. False when it is not there or not enabled. |
| `Set-OldChecked '<name>' $true` | sets today's toggle, check box or radio button; its handlers run. |
| `Set-OldChosen '<name>' <index or tag>` | chooses in today's combo box; its handlers run. |
| `Set-OldText '<name>' '<text>'` | types into today's text box (a search, a name). |
| `Get-OldText '<name>'` | the text, content or chosen item of today's control, as a string. `''` when it is not there. |
| `Get-OldValue '<name>'` | `IsChecked`, `Value` or `SelectedIndex`, whichever the control has. |
| `Test-OldShown '<name>'` | whether today's launcher would show it now: it and what holds it are set visible (today's nine pages do not count; none is on screen). |
| `Test-OldEnabled '<name>'` | `IsEnabled`. |

The name is always a plain string in quotes on the same line, so that the quick check can list what each page uses of
today's window, and fail a name that is no longer there.

**C. Where a whole part is not rebuilt yet: show today's part.** `Move-OldPart '<name>' '<name of a Nu host>'` takes
the named part out of today's window and puts it into a `Border` or `ContentControl` of the page. It works as before,
because its handlers and `$ui` entries go with it, and today's styles are in reach of the new window. Use it to lose
nothing while a page is young; list each use in the notes file, for each is to be replaced before the new face is
the only one. The frame itself does this with `PrebuildOverlay`.

**Never:** `[System.Windows.MessageBox]` in a page (use `Show-NuAsk`); `$window` in a page (the frame owns it);
`$ui.Something = ...`; a copy of a function of today's; a write while `$script:ReadOnlyMode`.

KNOWN limit: today's content is never laid out (it is not on screen). What needs a layout there (`ActualWidth`, a
list's rows as controls, a template's parts) is not there. A function of today's that reads such things must be
tried before it is relied on; say so in the notes file.

## 8. Texts and the twelve languages

KNOWN: today's texts come from `locales\<tag>.json` (`messages`, key to text) through
`Get-LauncherText '<key>' '<English>' @(<what fills {0} {1}>) <language>`; English in the code is the fallback.
There are twelve files (cs de en es fr it pl pt-BR ru tr zh-CN zh-TW).

- Every text of the new face has a key `<page>.<name>` in lower case: `play.title`, `before.world`, `set.row.rays`.
  A page gives its English once, at load: `Add-NuEnglish @{ 'play.title' = 'Ready to play'; 'play.last' = 'Last session: {0} fps on average' }`.
- In XAML a text is written `@@play.title@@`. The frame puts the text in, in the player's language, escaped for XML.
  No English word stands in the XAML itself. The quick check fails a `Text=`, `Content=`, `Header=` or `ToolTip=`
  with letters that is not such a mark, and a mark without English.
- In code: `Get-NuText 'play.last' @(71)`.
- In the files of the languages the key is `launcher.new.<page>.<name>`. Nobody writes those lines by hand:
  `scripts\tests\ui\texts.ps1 -English` puts the English of all pages into `locales\en.json`, `-Merge <tag> -From <list>`
  puts translations into a language file (a list is one text a line: key, a tab, the text), `-Missing <file>` lists
  what each language lacks. A text a language lacks is shown in English. Translations use the words today's file
  of that language has for the same thing. After a page's English changed: `texts.ps1 -English`, and the changed
  keys go back on the list of that language.
- When the player changes the language, the face is built again: `Get-Nu<P>Xaml`, `Connect-Nu<P>`, `Update-Nu<P>`.
  That is why state lives in `$script:Nu<P>State`.
- Plain words (rules-ui.txt): no "render scale", "Series X", "shader cache", "env", "console window", no file names,
  no names of other projects, no game's name. Say what one gets.
- German and Russian are a third longer, Chinese shorter and taller. No fixed `Width` on anything that holds text;
  `TextWrapping="Wrap"` on every `TextBlock`; buttons by `MinWidth` and `Padding`; rows by `Auto` and `*`. The
  snapshot at 960x520 in `de` and `ru` reports every cut text (today's `Get-UiCutTexts`).
- Keys of the keyboard and buttons of the pad are not texts: write them with the style `NuKey`.

## 9. The frame: what a page gets

Pages and tabs:
- `Show-NuPage '<P>'` opens a page; `Get-NuPage` says which is open. Play, Mods, Settings, Help are the four tabs.
  `Before` is no tab: Play opens it, and it ends with the game started or with `Show-NuPage 'Play'`.
- A page with a view inside it (Advanced inside Settings) defines `Invoke-Nu<P>Back`: true when it went one step
  back by itself. Esc and B ask it first.
- Names the frame looks for: `NuPlayBtn` (the big button of Play: Ctrl+Enter presses it, Home goes to it),
  `Nu<P>Search` (Ctrl+F goes there), `Nu<P>Scroll` (the `ScrollViewer` the pad's right stick scrolls), `Nu<P>Focus`.
- `$script:NuSmall` is true below 1000 wide or 640 high (spec, 2 and 3); the frame lowers its bars and gives the
  pages less air by itself. A page reads it in `Update-Nu<P>` to drop pictures and second lines.
- `Request-NuRefresh` (`'<P>'` or nothing for the open page): refresh soon, once, however often it is asked.
- `Show-NuAsk -Title <text> -Text <text> -Buttons @(@{ Text = <text>; Accent = $true; Do = { ... } }, ...)`: the small
  question over the page (after a crash; before something is deleted). One sentence, at most three buttons, Esc and B
  choose the last one. `Hide-NuAsk`.
- `Read-NuAsk <title> <text> @(<button texts>) [<which is the main one>]`: the same question, asked so that the code
  that asks waits for the answer; gives back the place of the button pressed (the last one for Esc and B). With it
  the frame asks today's `Confirm-NativeMods` in the new look while the new face is on.
- `Invoke-NuWhenIdle { ... }`: work that makes something ahead (the first rows of a long list), run one piece at a
  time while the window has nothing else to do. A piece is short, may never run (no window), and looks whether its
  controls are still there. Ask for it in `Connect-Nu<P>`.
- `Set-Status '<text>'` as today; the frame shows it in its status line.
- `Set-NuHints @(@{ Pad = 'A'; Text = 'play.hint.play' }, @{ Pad = 'X'; Text = 'play.hint.change'; Press = 'NuPlayChangeBtn' })`:
  the line at the bottom right that says what the pad's buttons do on this page now. A presses what has the focus and
  B goes back, always; X and Y press the control named in `Press`. Call it in `Update-Nu<P>` when it changes. The
  keyboard's line at the bottom left is the frame's.

Keyboard, focus and pad belong to the frame; a page does not handle keys of its own except inside a text box.
- Tab and arrows move, Enter and Space press, Esc goes back (closes the question, leaves Before, else goes to the
  tab). Ctrl+1 to Ctrl+4 and Ctrl+Tab change the tab. Ctrl+F goes to the search of the open page: name it
  `Nu<P>Search`. Ctrl+Enter is Play from anywhere. F5 refreshes.
- Pad, through what the launcher has already (`Read-PadPresses`, `Invoke-PadPress`, `$script:Pad`, `$PadTimer`):
  stick and D-pad move, A presses, B goes back, LB and RB change the tab, the right stick scrolls. X and Y press
  the control a page named in `Set-NuHints`; Y without a name goes to the page's search; Menu goes to Play.
  (Today's reading hands over every button; the frame gave these three their names.)
- Everything that can be pressed can get the focus and shows it (the focus ring is in the styles). Nothing is
  reachable by mouse alone. Set `AutomationProperties.Name` (an `@@key@@`) on every control without a text of its own.
- High contrast: colours come from the brushes below only, never written into a page. The frame swaps them.

Styles and brushes (`{StaticResource ...}`; the list is fixed, ask for more rather than make your own):
- Text: `NuH1`, `NuH2`, `NuBody`, `NuMuted`, `NuCaps`, `NuKey`.
- Buttons: `NuBtn`, `NuBtnAccent`, `NuBtnGhost`, `NuBtnPlay`, `NuTab`, `NuChoice` (a radio button as a pill, with a
  tick when chosen), `NuChoiceCard` (a radio button as a card: its content is your own panel), `NuBtnTile` (a button
  as a tile: its content is your own panel and fills it). The text of a button wraps where it is long.
- Boxes: `NuCard`, `NuCardChosen`, `NuCardWarn`, `NuRow` (a settings row), `NuRowFocus` (a `ContentControl`: a row
  that takes the focus as one thing; give the controls inside `Focusable="False"`; Enter, Space and A act on the
  first control of the row, left and right change it: the radio buttons of a choice, a switch, a list, a slider).
- Inputs: `NuToggle`, `NuCombo`, `NuCheck`, `NuSlider`, `NuSearch`, `NuBar` (progress).
- Inside a `ScrollViewer`: `NuPageBody` (the whole page scrolls; the `ScrollViewer` has `Margin="-12,-12,-16,-12"`) and
  `NuListBody` (a list scrolls; `Margin="0,0,-16,0"`). They keep 12 free for the focus ring and put the bar beside the content,
  so that every page ends at the same right edge. `NuCardTick`: the tick of a `NuChoiceCard`.
- Three cards in a row: `UniformGrid Margin="0,0,-16,0"`, each card `Margin="0,0,16,0"`; so all are equally wide.
- Brushes: `NuInk` (page), `NuPanel` (card), `NuPanel2` (raised), `NuLine`, `NuLine2`, `NuText`, `NuTextMuted`,
  `NuAccent`, `NuAccentLight`, `NuOnAccent`, `NuChosen`, `NuOk`, `NuWarn`, `NuBad`. In code: `Get-NuResource 'NuOk'`.
  `NuAccent` and `NuAccentLight` follow the accent colour the player chose, as today's do.
- A control without a `Nu` style looks like today's: the text of today's styles is part of the new face (taken from
  today's window, not written twice), for parts moved over (7 C) and for scroll bars, tool tips and lists. Pages name
  the `Nu` ones only; the quick check fails another key.
- The focus shows on whatever has it, mouse, keyboard or pad alike (ring and glow are in the button styles). A
  control of a page's own making that can take the focus must show it too.

Work that takes time: `Start-Background { ... } @(<arguments>) { param($result, $err) ... }`. The window's thread is
never held longer than a blink (50 ms). No `Start-Sleep`, no waiting for a process, no web request on it.

## 10. How the checks, -SelfTest and -Snapshot reach a page

Four steps, from cheap to dear. The first three need no launcher and show no window.

1. The quick check, a second or two, both PowerShells:
   `pwsh -NoProfile -File scripts\tests\ui\check.ps1` and `powershell -NoProfile -File scripts\tests\ui\check.ps1`
   (one page: `-Page Play`). It parses every file of `scripts\ui`, proves ASCII, LF line ends and the 5.1 rules,
   calls each `Get-Nu<P>Xaml`, proves the XAML is well-formed, every name carries its prefix, every text is a mark
   with English, every style and brush named is one of the list, every `Old` bridge names a control that today's
   launcher has (also one made in code, like `GameBrowse`), and the four functions are there.
2. `check.ps1 -Build`: WPF builds the whole face from its XAML (today's styles in it). About a second more.
3. `check.ps1 -Tests` (under Windows PowerShell 5.1 with `-STA`): the frame's own test and every page's `Test-Nu<P>`
   at 1200x800 and at 960x520, then every state a page draws is set and shown. Today's launcher is not loaded: the
   few things every page takes for granted are stand-ins (`Read-LauncherIni`, `Write-LauncherIni`, `Set-Status`,
   `Get-LauncherText`, `Get-ScreenHz`, a settings folder in TEMP, `$ui` with `StatusText`, `PrebuildOverlay`,
   `PlayBtn`), everything else of today's is not there or fenced. Half a minute. A page that fails it is not joined.
4. The self-test beside today's real functions: `pwsh -NoProfile -STA -File scripts\launcher-gui.ps1 -New -SelfTest`
   (one page: `-NewPage Play`). Builds today's window and the new face off-screen, runs `Test-NuFrame` and each
   `Test-Nu<P>`, exit 0 when all hold. The settings folder is a copy in TEMP while it runs, and the real files are
   proved untouched afterwards, as today's self-test does.
   The pictures: `... -New -Snapshot <dir> [-SnapshotLang de] [-SnapshotWidth 960 -SnapshotHeight 520]`.
   For each page and each of its shots: `<dir>\new-<page>-<shot>.png`. Read-only: nothing is written but the pictures.

**The fence.** In steps 3 and 4 and for the pictures nothing of today's launcher that reaches outside may run by a
page's doing: no game, no program, no fetch, no folder or web page opened, no file picker, no copy of the saves, no
mod put in or taken out. The frame stands in for those functions (`$NuFenced` in frame.ps1: `Start-Game`,
`Start-Background`, `Start-Report`, `Open-Path`, `Invoke-Ask`, `Invoke-F1SettingChange`, the mods and textures
functions and the rest): a call is noted in `$NuFencedCalls` and nothing is done. The bridges that press today's
controls (`Invoke-OldClick`, `Set-OldChecked`, `Set-OldChosen`, `Set-OldText`) note and do nothing likewise. A
stand-in a test defines inside its own script block stands nearer and wins, so a test still proves what its buttons
call. A page that calls a function of today's which reaches outside and is not on the list: tell the lead.

In a shot's `Set` and in a test, facts are made up by setting today's state for the moment (`$script:Readings = @{...}`)
or by the page's own seam: `$script:Nu<P>State.Facts`, which `Update-Nu<P>` reads first when it is there. Both are
put back by the frame after the shot or the test.

What a page's self-test must prove at least: the page builds; every control it wires exists; refresh with nothing
read yet (`$script:Readings` is `$null`) shows a calm waiting state and throws nothing; refresh twice changes nothing
the second time; each button calls what it says (prove it with a stand-in function defined inside the test's own
script block, as today's tests do); read-only mode writes nothing. The test must hold in step 3 and in step 4:
beside stand-ins and beside today's real functions.

## 11. What the frame does by itself, so that pages need not

- Shows today's status text in its line for ten seconds after it changes (else what the keyboard does), and whether
  the game runs, in today's words.
- Shows today's question over the page (`PrebuildOverlay`: shaders, textures ahead, the second engine's setup) inside
  the new face whenever today's code opens it, with today's keys for it.
- Follows the accent colour and the language: when the language changes the face is built again.
- Builds a page that does not load or build as an empty page that says so, and builds the others.
- Nothing about closing, minimising, the boxes of today's code or the one-launcher mark: the window is today's.
## 12. The notes file of a page

`scripts\tests\ui\notes-<page>.md`, short, kept true:
1. Wishes to the lead (a style, a bridge, a change of this contract), newest first.
2. Today's functions the page calls, each with one line on what was found out about it.
3. Today's controls it presses or reads (the quick check prints this list; copy it).
4. Today's parts it still shows through `Move-OldPart`, and what is missing to replace each.
5. What of today's launcher has no place in the page yet. Nothing may be lost: what has no place goes to
   Settings > All or to Help, and is named here until it is there.

## 13. Commits

Author and committer `VIctory contributors <contributors@project.invalid>`, last line
`Co-Authored-By: Claude Code <noreply@anthropic.com>`. One commit for each thing, plain words. No pushing.
What was not run yet is marked "(not run yet)" in the message.

## 14. Everything today's launcher asks or says by a box of its own (KNOWN, by line in launcher-gui.ps1)

All of these still come up as today, owned by the window, because the window is today's. Each needs a place of its
own in the new face before the new face is the only one; until then it is correct, only not in the new look. The
page named is the one whose builder gives it that place (`Show-NuAsk`, or a line on the page) and lists it as done.

| What is asked or said | Where today | Page |
| --- | --- | --- |
| The question over the page: shaders before Play (choice, progress, "Play now"), textures ahead, the second engine's setup | `PrebuildOverlay` and its five panels, 13416; `Show-PrebuildChoiceDialog` 20719 | Before (shown by the frame until then) |
| The shaders could not be prepared | `Show-PrepareFailure` 20583 | Before |
| A game process is left over: close it? / it could not be closed | `Confirm-ClearLeftoverGameProcesses` 20911, 20945 | Before |
| The copy of the game is incomplete / its files are in cloud storage | `Start-Game` 21311, 21316 | Before |
| Native for the first time; an older Native; copy the saves; this PC is below what Native needs; the NVIDIA shader heap | `Confirm-NativeFirst` 22279, `Confirm-NativeOlder` 22006, `Confirm-NativeCopy` 22213, `Confirm-NativePc` 22414, `Confirm-NativeHeap` 22431 | Before |
| Closing while Native is being set up | the window's `Closing`, 22634 | frame (stays a box of the window) |
| Take over the saves again | `Start-NativeSavesAgain` 22227 | Help (saves) |
| Which saves to import; import done | `Read-ImportTarget` 15963, `Show-ImportDone` 15988 | Help (saves) |
| Mods with Native: go on? | `Confirm-NativeMods` 14166 | Mods |
| Add a mod from a file (file picker) | `Microsoft.Win32.OpenFileDialog`, 23349 to 23609 | Mods |
| DLSS 5 and the Radeon file: choose your file, what was found, use it? | click handlers around 23059 to 23135, with file pickers | Settings > All |
| The game folder and the shader folder (folder picker) | `FolderBrowserDialog` 23323 | Settings (row Game folder), Before (first start) |
| Reset to defaults: sure? | 23485 | Settings > All |
| The launcher could not be built or stopped | `Show-Fatal` 97 | stays as it is |

Not boxes, but cards of today's page Play that speak up by themselves; each needs its place too: the update
(`UpdateBanner`: Play), the last run and a crash (`LastRunCard`: Play, spec 10), a second launcher that hung
(`HungLauncherCard`: Play's PC line), a start of Native that failed (`Show-EngineFail`: Play), Classic retired
(`Update-ClassicRetiredUi`: Settings > All), the two questions (`AskCard`: Play's three looks and Before),
graphics memory (`Show-Vram`: Play's PC line), the driver notices at the foot (12503, 12515: Play's PC line),
the missing DLSS files (Play's PC line or Before), the weaker processor (`Show-WeakCpu`: Play's PC line).

## 15. Open, and who settles it

1. Languages: done. All twelve have every text, Czech (`cs`) since 1 January 2027.
2. Sending a report (owner). "Something is wrong" makes a report, saves it in the launcher's folder and copies it; it sends
   nothing, and says so. Sending needs a place to send to and the owner's yes.
3. The accent colours: the big button's amber is fixed; the other accents follow the player's choice, which is made on the old
   page Settings (Advanced > The old page Settings).
4. Shown as today's own parts under the list of Advanced, each to be rebuilt some day: the engine, full resolution, the prepared
   world with every size and Delete, the old pages Play, This PC, Mods and Settings, the settings file, what Play prepares.
5. Not in the new face at all: the question "How did it run?" after a session, the offer "Better picture", the tips.

## 16. What one page gives another

A page looks for another page's function by name (`Get-Command`) and is calm without it, so that each page still
stands alone in a test. The names are fixed:

| Function | Of page | For |
| --- | --- | --- |
| `Get-NuBeforeRemembered`, `Clear-NuBeforeRemembered` | Before | Settings' row "Before you play": whether Play starts at once, and "Ask me again" |
| `Test-NuBeforeDue` | Before | Play: whether the big button opens the page before the game |
| `Start-NuHelpBackup` | Help | Settings' row Saves: "Back up now" (call `Show-NuPage 'Help'` first; Help shows how it went) |
| `Invoke-NuHelpReport` | Help | Play, after a crash: the report |
| `Invoke-NuSettingsFolder` | Settings | Before, when the game was not found: today's Browse for the game folder |
| `Show-NuSettingsView 'all' '<words>' '<group>'` | Settings | any page: Advanced, with words typed or a group open (`Show-NuPage 'Settings'` first) |
| `Get-NuPlaces`, `Show-NuPlaceAsk 'shaders'/'world'` | files-place.ps1 | Before and Settings: the drive of each, and the question for another |

New keys in launcher.ini, only added: `new_face`, `new_face_open` (2), `first_run` (first-run.ps1); (Before): `before_play_remember`, `before_play_world`, `before_play_tune`,
`before_play_goal`, `before_play_size`, `before_play_tuned`; (Play) `play_crash_said`. Nothing existing is renamed.
