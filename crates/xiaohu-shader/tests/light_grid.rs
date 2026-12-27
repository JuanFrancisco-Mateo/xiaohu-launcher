//! The light grid's program (`by_hash/code.rs`, `PS_light_proxy_conservative`) takes a tile's edges by the picture's
//! true size, as the programs beside it place the lights' outlines.
use xiaohu_shader::gfx10;

/// `by_hash::Code`, which a test file cannot reach.
struct Code {
    len: usize,
    fnv: u64,
    from: usize,
    to: usize,
    words: &'static [u32],
    every_host: bool,
}

// `code.rs` names this constant.
const DEFRAG_SCAN: &[u32] = include!("../src/emit/by_hash/defrag_scan.rs");
const CODE: &[Code] = include!("../src/emit/by_hash/code.rs");

#[test]
fn a_tiles_edges_are_made_of_the_pictures_size() {
    let rules: Vec<_> = CODE
        .iter()
        .filter(|c| (c.len, c.fnv) == (47232, 0xe7e7_54db_dba2_9163))
        .collect();
    let [rule] = rules[..] else {
        panic!("{} rules for the light grid", rules.len())
    };
    assert!(rule.every_host);
    assert_eq!((rule.from, rule.to), (0, 0xf4));
    // One word is left for the `s_nop` that fills a stretch.
    assert_eq!(rule.words.len() * 4 + 4, rule.to - rule.from);

    // With an end behind it: the program goes on there.
    let code: Vec<u8> = rule
        .words
        .iter()
        .chain([&0xBF81_0000])
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let text: Vec<String> = gfx10::decode(&code)
        .unwrap()
        .iter()
        .map(|i| i.text(true))
        .collect();
    let at = |what: &str| {
        text.iter()
            .position(|t| t == what)
            .unwrap_or_else(|| panic!("no {what} in {text:#?}"))
    };
    // The size is read while s16 still names the view's constants, and used once it is there.
    assert!(
        at("s_buffer_load_dwordx2 s[44:45], s[16:19], 0x000044")
            < at("s_buffer_load_dwordx4 s[16:19], s[16:19], 0x00001c")
    );
    let there = text
        .iter()
        .rposition(|t| t == "s_waitcnt lgkmcnt(0)")
        .unwrap();
    let tile = at("v_cvt_f32_u32 v38, s27");
    for (one_over, share, edges) in [
        (
            at("v_rcp_iflag_f32 v7, s44"),
            at("v_mul_legacy_f32 v7, v38, v7"),
            [
                "v_mul_legacy_f32 v44, v6, v7",
                "v_mul_legacy_f32 v42, v5, v7 clamp",
            ],
        ),
        (
            at("v_rcp_iflag_f32 v2, s45"),
            at("v_mul_legacy_f32 v2, v38, v2"),
            [
                "v_mul_legacy_f32 v43, v4, v2",
                "v_mul_legacy_f32 v41, v11, v2 clamp",
            ],
        ),
    ] {
        assert!(there < tile && tile < share && there < one_over && one_over < share);
        assert!(edges.iter().all(|edge| share < at(edge)));
    }
    // v38 and v7 get their loads only behind that.
    assert!(at("v_mul_legacy_f32 v2, v38, v2") < text.len() - 2);
    assert_eq!(text.last().unwrap(), "s_endpgm");
}

/// Where the outline of a light at `at` (0 to 1 of the picture) falls among the tiles, as the vertex programs place it,
/// and the tile whose edges hold it.
#[test]
fn every_place_of_the_picture_is_in_the_tile_it_is_drawn_to() {
    const TILE: f32 = 32.0;
    let wrong = |size: f32, edge: &dyn Fn(f32, f32) -> f32| {
        let tiles = (size / TILE).ceil();
        (0..1000)
            .map(|n| (n as f32 + 0.5) / 1000.0)
            .filter(|at| {
                let column = (at * size / TILE).floor();
                !(edge(column, tiles)..edge(column + 1.0, tiles)).contains(at)
            })
            .count()
    };
    for size in [1706.0, 960.0, 1120.0, 624.0, 2560.0, 1440.0, 1080.0, 2293.0] {
        assert!(
            wrong(size, &|column, _| (column * TILE / size)
                .min(1.0 + f32::EPSILON))
                <= 1,
            "{size}"
        );
        // The title's: right only where the tiles fill the picture.
        assert_eq!(
            wrong(size, &|column, tiles| column / tiles) > 1,
            size % TILE != 0.0,
            "{size}"
        );
    }
}
