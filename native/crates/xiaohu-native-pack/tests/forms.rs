//! For a look at what the pack holds, by hand alone (`--ignored`): makes programs for one kind of card and writes a digest of each, and the programs
//! themselves if asked. Two states of the converter that must not differ for a card are run each, and the two files of digests compared.
//!
//! - `XIAOHU_NATIVE_FORMS_FROM`: the game's folder, or one of containers (`<hash>.cdxil`).
//! - `XIAOHU_NATIVE_FORMS_TO`: the folder to write in.
//! - `XIAOHU_NATIVE_FORMS_CARD`: the kind of card (`nvidia-32`, `other-32`, `amd-64-later`, ...).
//! - `XIAOHU_NATIVE_FORMS_EVERY`: of the game's, each so-many-th alone (1).
//! - `XIAOHU_NATIVE_FORMS_HEAP=1`: the converter's alone, with every view out of the heap, as our bench for random inputs takes them.
//! - `XIAOHU_NATIVE_FORMS_KEEP=1`: the programs too, `<hash>.<stage>.dxil`.
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use xiaohu_native_pack::{Card, hash, of_game, program, set_card};
use xiaohu_native_shader::emit;

fn named(name: &str) -> Option<String> {
    std::env::var(format!("XIAOHU_NATIVE_FORMS_{name}")).ok().filter(|v| !v.is_empty())
}

fn containers(from: &Path) -> Vec<(u64, Vec<u8>)> {
    let mut all: Vec<(u64, Vec<u8>)> = std::fs::read_dir(from)
        .expect("a folder")
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "cdxil"))
        .map(|e| std::fs::read(e.path()).expect("a container"))
        .map(|c| (hash(&c), c))
        .collect();
    if all.is_empty() {
        let every = named("EVERY").and_then(|n| n.parse().ok()).unwrap_or(1).max(1);
        all = of_game(from, 6).expect("the game's files").into_iter().step_by(every).collect();
    }
    all.sort();
    all
}

#[test]
#[ignore = "by hand: it wants a folder"]
fn write_forms() {
    let (from, to) = (PathBuf::from(named("FROM").expect("where from")), PathBuf::from(named("TO").expect("where to")));
    let card: Card = named("CARD").expect("a kind of card").parse().expect("a kind of card");
    let (keep, heap) = (named("KEEP").is_some(), named("HEAP").is_some());
    std::fs::create_dir_all(&to).unwrap();
    let all = containers(&from);
    set_card(card);
    let (next, lines) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..6 {
            let work = || {
                while let Some((hash, container)) = all.get(next.fetch_add(1, Relaxed)) {
                    if heap {
                        let made = emit::with_own_turns(|| emit::with_rooted(false, || emit::with_tables(false, || emit::translate(container))));
                        let line = match made {
                            Ok(m) => {
                                std::fs::write(to.join(format!("{hash:016x}.{}.dxil", format!("{:?}", m.stage).to_lowercase())), &m.dxil).unwrap();
                                format!("{hash:016x} {:?} {}", m.stage, blake3::hash(&m.dxil).to_hex())
                            }
                            Err(why) => format!("{hash:016x} missing: {why}"),
                        };
                        lines.lock().unwrap().push(line);
                        continue;
                    }
                    for made in program(*hash, container, card.nvidia) {
                        let line = match made {
                            Ok(m) => {
                                if keep {
                                    std::fs::write(to.join(format!("{hash:016x}.{}.dxil", format!("{:?}", m.stage).to_lowercase())), &m.code).unwrap();
                                }
                                format!("{hash:016x} {:?} form {} {} {} {}", m.stage, m.form, if m.ours { "own" } else { "made" }, blake3::hash(&m.bindings).to_hex(), blake3::hash(&m.code).to_hex())
                            }
                            Err(m) => format!("{hash:016x} {:?} missing: {}", m.stage, m.why.replace('\n', " ")),
                        };
                        lines.lock().unwrap().push(line);
                    }
                }
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).unwrap();
        }
    });
    let mut lines = lines.into_inner().unwrap();
    lines.sort();
    println!("{} containers, {} forms, {} of ours, {} missing", all.len(), lines.len(), lines.iter().filter(|l| l.contains(" own ")).count(), lines.iter().filter(|l| l.contains(" missing: ")).count());
    std::fs::write(to.join(format!("digests-{card}.txt")), lines.join("\n") + "\n").unwrap();
}
