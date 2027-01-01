# Where the sources of these programs are

Each `<name>.dxil` here is compiled from `<name>.compute.hlsl`, which lies beside it or in `native/shaders/replace` (with the `.hlsli` files it names).
`<name>.tabled.dxil` is the same source with the switch that `<name>.compute.tabled` there stands for. A program without a source does not belong here:
the test `every_program_that_comes_compiled_has_its_source` (`src/kept_out.rs`) looks for that.

`be6ce5d849d51127` and `922e1d0ee1e19a85` are one source, `sun_chequered.hlsli`, with a word more or less. `native/tools/sun-chequered.ps1` makes both (`-Check`: says whether the two here are what it makes).
