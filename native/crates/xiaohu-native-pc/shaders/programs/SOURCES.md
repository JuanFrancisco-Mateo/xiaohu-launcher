# Where the sources of these programs are

Each `<name>.dxil` here is compiled from `<name>.compute.hlsl`, which lies beside it or in `native/shaders/replace` (with the `.hlsli` files it names).
`<name>.tabled.dxil` is the same source with the switch that `<name>.compute.tabled` there stands for. A program without a source does not belong here:
the test `every_program_that_comes_compiled_has_its_source` (`src/kept_out.rs`) looks for that.
