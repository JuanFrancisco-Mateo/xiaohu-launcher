# What the files that are not text come from

| File | Made by |
| --- | --- |
| `assets/meter/truekeys_meter.gfx`, `crates/controls/src/meter_font.rs` | `tools/build_meter_movie.py --font DejaVuSans-Bold.ttf`, as TrueKeys has it at commit `4393c80`. Run again on 28 Dec 2026, it gave both files byte for byte |
| `assets/input_icons_truekeys.gfx` | `tools/build_icon_library.py`, from the pictures in `assets/kenney` and `assets/keycaps` (needs Python's Pillow) |
| `assets/keycaps/glyphs.bin` | TrueKeys has it as it is. `KGLY`, how many and how large (two numbers of 16 bits), then for each keycap its name in 16 letters and its picture, four bytes a point |

Names of tools in the comments that are not here (`guide.py`, `make_icon_library.py`) are not in TrueKeys' own sources either: the first only watches
the program while it runs, the second is the old name of `build_icon_library.py`.
