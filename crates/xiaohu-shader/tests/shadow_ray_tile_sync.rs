//! Check the shared tile handoff in the five 32-thread shadow-ray replacements.

const SYNC: &str = "GroupMemoryBarrierWithGroupSync();";

fn body(source: &str) -> String {
    let (_, main) = source.split_once("void comp_main()").expect("compute body");
    let (body, _) = main.split_once("[WaveSize(32)]").expect("entry point");
    body.lines()
        .map(|line| line.split("//").next().unwrap_or("").trim())
        .collect()
}

fn depth(code: &str) -> usize {
    code.matches('{').count() - code.matches('}').count()
}

// Checkerboard runs at function scope. The other passes have one uniform mode check.
fn ordered(code: &str, write: &str, read: &str, level: usize) -> bool {
    let Some((before, after)) = code.split_once(SYNC) else {
        return false;
    };
    let Some((_, pending)) = before.split_once(write) else {
        return false;
    };
    depth(before) == level && !pending.contains(read) && after.contains(read)
}

#[test]
fn checkerboard() {
    let code = body(include_str!(
        "../../../shaders/replace/559d9f0184e15fe3.compute.hlsl"
    ));
    assert!(ordered(&code, "_67[0u] = _5529;", "_67[0u]", 1));
}

#[test]
fn half() {
    let code = body(include_str!(
        "../../../shaders/replace/002e93a6cc2aa355.compute.hlsl"
    ));
    assert!(ordered(&code, "_79[512u] = _17861;", "_79[512u]", 2));
}

#[test]
fn quarter() {
    let code = body(include_str!(
        "../../../shaders/replace/0e64f14fae060d04.compute.hlsl"
    ));
    assert!(code.contains("uint _19578 = (_19174 + 2080u) >> 2u;"));
    assert!(ordered(
        &code,
        "_91[(_19174 + 2080u) >> 2u] = _19544;",
        "_91[_19578]",
        2
    ));
}

#[test]
fn eighth() {
    let code = body(include_str!(
        "../../../shaders/replace/96ccb14ef981fd85.compute.hlsl"
    ));
    assert!(code.contains("uint _22651 = (_22213 + 2112u) >> 2u;"));
    assert!(ordered(
        &code,
        "_92[(_22213 + 2112u) >> 2u] = _22614;",
        "_92[_22651]",
        2
    ));
}

#[test]
fn full_adaptive() {
    let code = body(include_str!(
        "../../../shaders/replace/dbdbf36298727135.compute.hlsl"
    ));
    assert!(ordered(&code, "_77[512u] = _33649;", "_77[512u]", 2));
    let (before, after) = code.split_once(SYNC).expect("tile barrier");
    let (outer, lanes) = before.split_once("if (_35269)").expect("outer lane branch");
    assert!(outer.contains("bool runTail = false;"));
    assert_eq!(code.matches("runTail").count(), 3);
    let (_, producer) = lanes.split_once("if (_35315){").expect("inner lane branch");
    assert!(producer.contains("runTail = true;}_35267 = _36554;}else{_35267 = _36543;}"));
    let tail = after.strip_prefix("if (runTail){").expect("guarded tail");
    let (inputs, _) = tail.split_once("_77[512u]").expect("tile read");
    assert!(!inputs.contains('}'), "read escaped runTail");
    for (operand, usage) in [
        ("_33227", "_33777 = 0.5f + float(_33227);"),
        ("_33228", "_33660 = float(_33228);"),
        ("_33229", "_33772 = float(_33229);"),
        ("_33231", "_33676 = 0.5f + float(_33231);"),
    ] {
        assert!(
            outer.contains(&format!("uint {operand};")),
            "{operand} must survive both branches"
        );
        assert!(
            producer.matches(&format!("{operand} = ")).count() == 2,
            "missing {operand} assignment"
        );
        assert!(tail.contains(usage), "lost {operand} in tail");
    }
}

/// The full-rate program runs a tile in two waves of 32: the marks the tile keeps from the frame
/// before are written once, by thread 0, after both waves have read them.
#[test]
fn full_writes_its_marks_after_both_waves_read_them() {
    const READ: &str = "[uint2(_274, _275)].xxxx;";
    const WRITE: &str = "heap_rwtex2d_float(_13697)[uint2(_274, _275)] = asfloat(tile_flags);";
    const MARKS: &str = "[uint2(_274, _275)] =";
    const MEET: &str = "AllMemoryBarrierWithGroupSync();";
    let code = body(include_str!(
        "../../../shaders/replace/07c93bfb77fecebb.compute.hlsl"
    ));
    let (before, _) = code.split_once(MEET).expect("sync");
    assert_eq!(depth(before), 2, "every thread comes by");
    assert_eq!(code.matches(READ).count(), 1, "the marks are read once");
    assert!(before.contains(READ));
    assert!(!before.contains(MARKS), "marks erased while the other wave may still read them");
    assert_eq!(code.matches(WRITE).count(), 1, "the marks are written once");
    let (until, _) = code.split_once(WRITE).expect("the write");
    let (outer, guard) = until.rsplit_once(MEET).expect("the last sync before the write");
    assert_eq!(depth(outer), 2, "every thread comes by the last one too");
    let (_, inside) = guard.split_once("if (0u == ((_115 << 3u) + _110)){").expect("thread 0 alone");
    assert_eq!(depth(inside), 0, "the write stands straight in thread 0's part");
    assert!(inside.contains("tile_flags |= 1u;"), "thread 0 adds bit 0 itself");
    assert!(!outer.contains("tile_flags |="));
}

#[test]
fn rejects_missing_or_late_sync() {
    let check = |code: &str| ordered(code, "store;", "load;", 1);
    assert!(check(&format!("{{store;{SYNC}load;}}")));
    assert!(!check("{store;load;}"));
    assert!(!check(&format!("{{store;load;{SYNC}}}")));
}

#[test]
fn rejects_sync_inside_either_lane_branch() {
    let check = |code: &str| ordered(code, "_77[512u] = _33649;", "_77[512u]", 2);
    let start = "{{if (_35269){if (_35315){_77[512u] = _33649;";
    let end = "if (runTail){uint x = _77[512u];}}}";
    assert!(check(&[start, "}}", SYNC, end].concat()));
    assert!(!check(&[start, "}", SYNC, "}", end].concat()));
    assert!(!check(&[start, SYNC, "}}", end].concat()));
}
