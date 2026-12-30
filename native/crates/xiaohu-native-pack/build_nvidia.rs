//! The second half of `build.rs`: the programs an NVIDIA card's pack has beside its others (`shaders/nvidia/programs.txt`, `src/nvidia.rs`), compiled
//! into `nvidia.bin`, a file of its own, and listed in `nvidia.rs`. Nothing of this goes into another card's pack.
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

#[path = "build_support/dxc_assembler.rs"]
mod dxc_assembler;
#[path = "build_support/wide_loads.rs"]
mod wide_loads;

/// A line of `programs.txt`.
struct Line {
    group: String,
    name: String,
    /// `None`: the program takes no nought from the host.
    zero: Option<u32>,
    /// It binds what the usual form does, whose binding data has this digest.
    like: Option<String>,
    built: Vec<String>,
}

impl Line {
    fn read(text: &str) -> Self {
        let words: Vec<&str> = text.split_whitespace().collect();
        let [group, name, zero, built @ ..] = &words[..] else { panic!("programs.txt: `{text}`") };
        assert!(["ground", "boned", "leaves", "rays", "hidden", "fog", "light", "surface", "rest", "base", "same"].contains(group), "programs.txt: `{text}`");
        assert!(built.iter().all(|b| ["chain", "halves", "words", "near", "vote", "fewer", "wide"].contains(b)), "programs.txt: `{text}`");
        // (What one of these asks for stands in the place of the host's nought, of which there is one. The vote and the leaves share a word, and the leaves'
        // shorter chain knows of the leaves alone.)
        let has = |what: &str| built.contains(&what);
        assert!(!(has("near") || has("vote") || has("fewer")) || zero.parse::<u32>().is_ok(), "programs.txt: `{text}`");
        assert!(!(has("near") && (has("vote") || has("fewer"))), "programs.txt: `{text}`");
        assert!(!(has("chain") && (has("near") || has("vote"))), "programs.txt: `{text}`");
        let like = zero.strip_prefix('=').map(str::to_owned);
        assert_eq!(like.is_some(), ["light", "surface"].contains(group), "programs.txt: `{text}`");
        assert!(like.as_ref().is_none_or(|l| l.len() == 16 && built.is_empty()), "programs.txt: `{text}`");
        Self { group: (*group).to_owned(), name: (*name).to_owned(), zero: zero.parse().ok(), like, built: built.iter().map(|b| (*b).to_owned()).collect() }
    }

    fn has(&self, what: &str) -> bool {
        self.built.iter().any(|b| b == what)
    }

    /// The words that have the source ask for something in the place of the host's nought. (A pixel program asks for nothing itself: it takes what a mesh
    /// program that does hands it.)
    fn asks(&self) -> Vec<&'static str> {
        let all = [("near", "XIAOHU_PLANTS_NEAR"), ("vote", "XIAOHU_GROUP_VOTE"), ("fewer", "XIAOHU_FAR_LEAVES")];
        all.into_iter().filter(|(what, _)| self.has(what)).map(|(_, define)| define).collect()
    }

    /// How often all of it is built, with what the source then asks for and with what stands behind the names of the files: once, and a program that can
    /// ask for something once more, for those who want that. So everybody else runs the one that does not ask.
    fn builds(&self) -> Vec<(Vec<&'static str>, &'static str)> {
        let mut builds = vec![(Vec::new(), "")];
        if !self.asks().is_empty() {
            builds.push((self.asks(), ".asks"));
        }
        builds
    }

    /// Whether its source is of `shaders/nvidia`.
    fn is_ours(&self) -> bool {
        !["base", "same"].contains(&&*self.group)
    }

    /// Whether it stands in the place of the translation as it is.
    fn stands(&self) -> bool {
        ["ground", "boned", "leaves", "rays", "hidden", "fog", "light", "surface"].contains(&&*self.group)
    }
}

/// Compiles one source of ours with these words defined.
fn compile(dxc: &Path, folder: &Path, name: &str, defines: &[&str], to: &Path) -> Result<(), String> {
    let profile = match name.split_once('.').expect("two parts").1 {
        "compute" => "cs_6_6",
        "pixel" => "ps_6_6",
        "mesh" => "ms_6_6",
        other => panic!("{name}: stage {other}"),
    };
    let from = folder.join(format!("{name}.hlsl"));
    let text = std::fs::read_to_string(&from).map_err(|e| format!("{}: {e}", from.display()))?;
    let run = Command::new(dxc)
        .args(["-nologo", "-T", profile, "-E", "main", "-HV", "2021", "-O3", "-Qstrip_reflect", "-Qstrip_debug", "-DXIAOHU_VIEW_HEAP_SIZE=1000000u"])
        // (Compared with the title's program in the order of its sums: `shaders/replace` of the translating engine has the same mark.)
        .args(["-Gis", "-enable-16bit-types"].into_iter().filter(|word| text.lines().any(|l| l.trim().strip_prefix("// xiaohu-dxc: ") == Some(*word))))
        .args(defines.iter().map(|d| format!("-D{d}")))
        .arg(&from)
        .arg("-Fo")
        .arg(to)
        .output()
        .map_err(|e| format!("{}: {e}; name the compiler in DXC", dxc.display()))?;
    if run.status.success() { Ok(()) } else { Err(format!("{name}: {}", String::from_utf8_lossy(&run.stderr))) }
}

/// The wide build of a compiled program.
fn widen(dxc: &Path, tools: &dxc_assembler::Assembler, from: &Path, to: &Path) -> Result<(), String> {
    let run = Command::new(dxc).arg("-dumpbin").arg(from).output().map_err(|e| format!("dxc -dumpbin: {e}"))?;
    if !run.status.success() {
        return Err(format!("dxc -dumpbin: {}", String::from_utf8_lossy(&run.stderr)));
    }
    let listing = String::from_utf8(run.stdout).map_err(|e| format!("its listing: {e}"))?;
    let (text, _) = wide_loads::widen(&listing.replace("\r\n", "\n"))?.ok_or("it takes no raw view from the heap: no `wide` for it in programs.txt")?;
    let part = to.with_extension("ll");
    std::fs::write(&part, text).map_err(|e| format!("{}: {e}", part.display()))?;
    let made = tools.assemble(&part)?;
    std::fs::write(to, made).map_err(|e| format!("{}: {e}", to.display()))
}

/// `base`: where `build.rs` has put the compiled programs of `shaders/replace`; what is made here goes there too.
pub fn make(dxc: &Path, base: &Path) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/nvidia");
    println!("cargo:rerun-if-changed={}", folder.display());
    for tool in ["build_nvidia.rs", "build_support"] {
        println!("cargo:rerun-if-changed={}", Path::new(env!("CARGO_MANIFEST_DIR")).join(tool).display());
    }
    let list = std::fs::read_to_string(folder.join("programs.txt")).expect("shaders/nvidia/programs.txt");
    let lines: Vec<Line> = list.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(Line::read).collect();
    let at = |line: &Line, form: &str| -> PathBuf { base.join(format!("nvidia-{}{form}.dxil", line.name)) };
    // The compiler's library, which assembles, lies beside it (Windows' kits).
    let library = dxc.with_file_name("dxcompiler.dll");
    let (next, failed) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                let tools = match dxc_assembler::Assembler::open(&library) {
                    Ok(tools) => tools,
                    Err(why) => return failed.lock().unwrap().push(why),
                };
                while let Some(line) = lines.get(next.fetch_add(1, Relaxed)) {
                    let one = |(asks, beside): (Vec<&'static str>, &'static str)| -> Result<(), String> {
                        let mut usual = base.join(format!("{}.dxil", line.name));
                        let at = |form: &str| at(line, &format!("{beside}{form}"));
                        if line.is_ours() {
                            usual = at("");
                            let chain: &[&str] = if line.has("chain") { &["XIAOHU_SHORT_CHAIN"] } else { &[] };
                            compile(dxc, &folder, &line.name, &[chain, &asks[..]].concat(), &usual)?;
                        }
                        let pair = match (line.has("halves"), line.has("words")) {
                            (true, _) if line.has("chain") => Some("XIAOHU_SHORT_PAIR"),
                            (true, _) => Some("XIAOHU_PAIR_HALVES"),
                            (_, true) => Some("XIAOHU_PACKED_HALVES"),
                            _ => None,
                        };
                        if let Some(define) = pair {
                            compile(dxc, &folder, &line.name, &[&[define][..], &asks[..]].concat(), &at(".pair"))?;
                        }
                        if line.has("wide") {
                            widen(dxc, &tools, &usual, &at(".wide"))?;
                            if pair.is_some() {
                                widen(dxc, &tools, &at(".pair"), &at(".pair-wide"))?;
                            }
                        }
                        Ok(())
                    };
                    if let Err(why) = line.builds().into_iter().try_for_each(one) {
                        failed.lock().unwrap().push(format!("{}: {why}", line.name));
                    }
                }
            });
        }
    });
    let failed = failed.into_inner().unwrap();
    assert!(failed.is_empty(), "our programs for NVIDIA's cards:\n{}", failed.join("\n"));
    let mut all: Vec<u8> = Vec::new();
    let mut out = String::from("fn programs(all: &'static [u8]) -> Vec<Own> {\n    vec![\n");
    for line in &lines {
        let (hash, stage) = line.name.split_once('.').expect("two parts");
        // (A program with two sources: `<hash>-<word>` is the second.)
        let hash = hash.split('-').next().expect("a hash");
        for (asks, beside) in line.builds() {
            let mut put = |there: bool, form: &str| {
                if !there {
                    return "None".to_owned();
                }
                let code = std::fs::read(at(line, &format!("{beside}{form}"))).expect("a compiled program");
                all.extend(&code);
                format!("Some(&all[{}..{}])", all.len() - code.len(), all.len())
            };
            let pairs = line.has("halves") || line.has("words");
            let (code, pair, wide, pair_wide) = (put(line.stands(), ""), put(pairs, ".pair"), put(line.has("wide"), ".wide"), put(pairs && line.has("wide"), ".pair-wide"));
            let has = |what: &str| !asks.is_empty() && line.has(what);
            let votes = stage == "mesh" && (has("vote") || has("fewer"));
            out += &format!("        Own {{ hash: 0x{hash}, stage: {stage:?}, words: {}, asks: {}, near: {}, votes: {}, zero: {:?}, like: {:?}, code: {code}, pair: {pair}, wide: {wide}, pair_wide: {pair_wide} }},\n", line.has("words"), !asks.is_empty(), has("near"), votes, line.zero, line.like);
        }
    }
    out += "    ]\n}\n";
    std::fs::write(base.join("nvidia.bin"), &all).expect("our programs for NVIDIA's cards");
    std::fs::write(base.join("nvidia.rs"), out).expect("the list of our programs for NVIDIA's cards");
}
