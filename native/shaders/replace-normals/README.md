# Six ray programs that find a triangle's normal

The sources of six programs of `crates/xiaohu-native-pc/shaders/programs`, which run in the place of the pack's with `XIAOHU_NATIVE_RAY_NORMALS`
alone (by itself on NVIDIA cards; `0` leaves them out) (`src/render/renewed.rs`). They are those of `../replace` with another `rt_triangle`: a copy beside a
structure that begins with a dword of nought holds 4 bytes a triangle, its normal, from byte 4 (G + 3) on, and not its corners. The pack is still made of those
in `../replace`; these stand in their place while the game runs.
