//! The packages of VISE that have textures: `packages\<id>` in its folder, each with a `vise.mod.json` that says what it is. Only looked for where VISE is on and
//! Native brings the textures of mods ([`crate::system::mod_textures`]).
//!
//! VISE takes of a package the textures in its folder `textures` and no others (what else lies there may be meant to choose from), and one package after the
//! other by `load_order`, then by name: of two for the same texture the later one counts. A package without a valid `vise.mod.json` is none, nor is one in a
//! folder whose name begins with a point (`.disabled`), nor what a link leads to. So it is here. What VISE also refuses and this does not look for: packages
//! above its limits of size, and libraries that are named twice or as VISE's own are.
//!
//! The rules are from VISE by letilav0 (`core/include/vise/mod_package.hpp`; MIT License, Copyright (c) 2026 letilav0), written anew here.
use std::path::{Path, PathBuf};

use super::is_a_file;

/// What says that a folder is a package, and how long it is at the most.
const MANIFEST: &str = "vise.mod.json";
const LARGEST: u64 = 64 << 10;
const SCHEMA: &str = "vise.mod.v1";
/// `load_order` is no larger than this, and no smaller than the same below nought.
const FARTHEST: i64 = 1_000_000;
/// How deep a text of this kind may go, and how many values it may have.
const DEEPEST: usize = 16;
const VALUES: usize = 4096;

/// The folders with the textures of all packages that are on, in the order in which they count: the last one goes over those before it. The log names those left out.
pub(crate) fn textures(vise: &Path) -> Vec<PathBuf> {
    found(vise, |id, why| tracing::warn!("mods: the textures of VISE's package {} are left out: {why}", crate::mods::shown(id)))
}

/// The same, and `left` hears which ones are left out, and why.
pub(super) fn found(vise: &Path, left: impl Fn(&str, &str)) -> Vec<PathBuf> {
    let root = vise.join("packages");
    if !is_a_folder(&root) {
        return Vec::new();
    }
    let Ok(items) = std::fs::read_dir(&root) else { return Vec::new() };
    let mut all: Vec<(i64, String, PathBuf)> = Vec::new();
    for item in items.flatten() {
        let Ok(id) = item.file_name().into_string() else { continue };
        let folder = item.path();
        let lie = folder.join("textures");
        // (A link is no folder here, as in VISE. And a package without textures is nobody's business.)
        if id.starts_with('.') || !is_a_folder(&folder) || !is_a_folder(&lie) {
            continue;
        }
        match order(&folder, &id) {
            Ok(order) => all.push((order, id, lie)),
            Err(why) => left(&id, &why),
        }
    }
    all.sort();
    all.into_iter().map(|(_, _, lie)| lie).collect()
}

/// A folder itself, and no link to one elsewhere.
fn is_a_folder(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|about| about.file_type().is_dir())
}

/// Where the package in this folder stands among the others, if it is one.
fn order(folder: &Path, id: &str) -> Result<i64, String> {
    let file = folder.join(MANIFEST);
    if !is_a_file(&file) {
        return Err(format!("it has no {MANIFEST}"));
    }
    if std::fs::metadata(&file).map_err(|why| why.to_string())?.len() > LARGEST {
        return Err(format!("its {MANIFEST} is too large"));
    }
    let text = std::fs::read_to_string(&file).map_err(|why| format!("its {MANIFEST} cannot be read: {why}"))?;
    let says = Says::of(&text, id).map_err(|why| format!("its {MANIFEST} {why}"))?;
    if says.files.iter().any(|name| !is_a_file(&folder.join(name.replace('/', "\\")))) {
        return Err(format!("its {MANIFEST} names a file that is not there"));
    }
    Ok(says.order)
}

/// What a `vise.mod.json` says, as far as it matters here.
#[derive(Debug, PartialEq, Eq)]
struct Says {
    order: i64,
    /// What has to be there: its script, and its tables. (A library that is named may be missing.)
    files: Vec<String>,
}

impl Says {
    fn of(text: &str, folder: &str) -> Result<Says, &'static str> {
        // (Some editors put a mark before the text.)
        let Some(Json::Object(all)) = Json::of(text.strip_prefix('\u{feff}').unwrap_or(text)) else { return Err("is not understood") };
        let has = |name: &str| all.iter().find(|(there, _)| there == name).map(|(_, value)| value);
        if !matches!(has("schema"), Some(Json::Text(schema)) if schema == SCHEMA) {
            return Err("is of a kind not known here");
        }
        if !matches!(has("id"), Some(Json::Text(id)) if id == folder && is_an_id(id)) {
            return Err("has another id than its folder's name, or none");
        }
        if ["name", "version"].iter().any(|name| !matches!(has(name), None | Some(Json::Text(_)))) {
            return Err("has a name or a version that is no text");
        }
        let mut files = Vec::new();
        match has("entry") {
            None => {}
            Some(Json::Text(entry)) if is_inside(entry, &[".luau"]) => files.push(entry.clone()),
            Some(_) => return Err("names a script that cannot be one"),
        }
        for (list, ends) in [("plugins", &[".asi", ".so"][..]), ("modshop", &[".modshop.json"][..])] {
            let names = match has(list) {
                None => continue,
                Some(Json::List(names)) => names,
                Some(_) => return Err("has a list of files that is none"),
            };
            for name in names {
                let Json::Text(name) = name else { return Err("has a list of files that is none") };
                if !is_inside(name, ends) {
                    return Err("names a file that cannot be one of its own");
                }
                if list == "modshop" {
                    files.push(name.clone());
                }
            }
        }
        let order = match has("load_order") {
            None => 0,
            Some(Json::Number(number)) => match number.parse::<i64>() {
                Ok(order) if (-FARTHEST..=FARTHEST).contains(&order) => order,
                _ => return Err("has a load_order that is no whole number, or too large a one"),
            },
            Some(_) => return Err("has a load_order that is no number"),
        };
        Ok(Says { order, files })
    }
}

/// Whether a package can be called so: letters, digits, `.`, `_` and `-`, and nothing that Windows or VISE has for itself.
pub(crate) fn is_an_id(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default();
    let is_a_port = matches!(stem.as_bytes(), [b'c', b'o', b'm', b'1'..=b'9'] | [b'l', b'p', b't', b'1'..=b'9']);
    id.len() <= 64
        && id.starts_with(|c: char| c.is_ascii_alphanumeric())
        && id.bytes().all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        && !id.ends_with('.')
        && !id.contains("..")
        && !["lib", "examples"].contains(&lower.as_str())
        && !["con", "prn", "aux", "nul"].contains(&stem)
        && !is_a_port
}

/// Whether this names a file in the package's own folder, with one of these ends.
fn is_inside(name: &str, ends: &[&str]) -> bool {
    let lower = name.to_ascii_lowercase();
    name.len() <= 512
        && !name.contains(['\\', ':', '\0'])
        && name.split('/').all(|step| !["", ".", ".."].contains(&step))
        && ends.iter().any(|end| lower.len() > end.len() && lower.ends_with(*end))
}

// ---- The text ----------------------------------------------------------------------------------------------------------------------------

/// A value of a JSON text. (A profile is read otherwise, by [`super::member`]: that one is changed in its place. Here all of the text has to be right.)
#[derive(Debug, PartialEq, Eq)]
enum Json {
    Text(String),
    Number(String),
    List(Vec<Json>),
    Object(Vec<(String, Json)>),
    /// `true`, `false`, `null`.
    Word,
}

impl Json {
    /// The whole text. Nothing: it is none.
    fn of(text: &str) -> Option<Json> {
        let mut from = Reader { text, at: 0, values: 0 };
        let value = from.value(0)?;
        from.blanks();
        (from.at == text.len()).then_some(value)
    }
}

/// Goes through a text. `at` is always where a letter begins.
struct Reader<'a> {
    text: &'a str,
    at: usize,
    values: usize,
}

impl Reader<'_> {
    fn next(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn blanks(&mut self) {
        while matches!(self.next(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.at += 1;
        }
    }

    /// Goes past this one, if it is what comes next.
    fn takes(&mut self, byte: u8) -> bool {
        let is = self.next() == Some(byte);
        self.at += usize::from(is);
        is
    }

    /// The same behind blanks.
    fn comes(&mut self, byte: u8) -> bool {
        self.blanks();
        self.takes(byte)
    }

    fn digits(&mut self) -> Option<()> {
        let from = self.at;
        while self.next().is_some_and(|byte| byte.is_ascii_digit()) {
            self.at += 1;
        }
        (self.at > from).then_some(())
    }

    fn value(&mut self, deep: usize) -> Option<Json> {
        self.values += 1;
        if deep > DEEPEST || self.values > VALUES {
            return None;
        }
        self.blanks();
        match self.next()? {
            b'"' => self.string().map(Json::Text),
            b'[' => self.list(deep),
            b'{' => self.object(deep),
            b'-' | b'0'..=b'9' => self.number(),
            _ => {
                let rest = &self.text[self.at..];
                let word = ["true", "false", "null"].into_iter().find(|&word| rest.starts_with(word))?;
                self.at += word.len();
                Some(Json::Word)
            }
        }
    }

    fn list(&mut self, deep: usize) -> Option<Json> {
        self.at += 1;
        let mut all = Vec::new();
        if self.comes(b']') {
            return Some(Json::List(all));
        }
        loop {
            all.push(self.value(deep + 1)?);
            if !self.comes(b',') {
                return self.comes(b']').then_some(Json::List(all));
            }
        }
    }

    fn object(&mut self, deep: usize) -> Option<Json> {
        self.at += 1;
        let mut all: Vec<(String, Json)> = Vec::new();
        if self.comes(b'}') {
            return Some(Json::Object(all));
        }
        loop {
            self.blanks();
            let name = self.string()?;
            // (Twice the same name: nobody knows which one is meant.)
            if all.iter().any(|(there, _)| *there == name) || !self.comes(b':') {
                return None;
            }
            let value = self.value(deep + 1)?;
            all.push((name, value));
            if !self.comes(b',') {
                return self.comes(b'}').then_some(Json::Object(all));
            }
        }
    }

    fn number(&mut self) -> Option<Json> {
        let from = self.at;
        self.takes(b'-');
        if !self.takes(b'0') {
            self.digits()?;
        }
        if self.takes(b'.') {
            self.digits()?;
        }
        if self.takes(b'e') || self.takes(b'E') {
            if !self.takes(b'+') {
                self.takes(b'-');
            }
            self.digits()?;
        }
        Some(Json::Number(self.text[from..self.at].to_owned()))
    }

    fn string(&mut self) -> Option<String> {
        if !self.takes(b'"') {
            return None;
        }
        let mut out = String::new();
        loop {
            let c = self.text[self.at..].chars().next()?;
            self.at += c.len_utf8();
            match c {
                '"' => return Some(out),
                '\0'..='\u{1f}' => return None,
                '\\' => out.push(self.escaped()?),
                c => out.push(c),
            }
        }
    }

    /// What stands behind a `\`.
    fn escaped(&mut self) -> Option<char> {
        let c = self.text[self.at..].chars().next()?;
        self.at += c.len_utf8();
        match c {
            '"' | '\\' | '/' => Some(c),
            'b' => Some('\u{8}'),
            'f' => Some('\u{c}'),
            'n' => Some('\n'),
            'r' => Some('\r'),
            't' => Some('\t'),
            'u' => {
                let first = self.four()?;
                if !(0xD800..0xDC00).contains(&first) {
                    return char::from_u32(first);
                }
                // (Twice four digits for one letter.)
                if !(self.takes(b'\\') && self.takes(b'u')) {
                    return None;
                }
                let second = self.four().filter(|second| (0xDC00..0xE000).contains(second))?;
                char::from_u32(0x1_0000 + ((first - 0xD800) << 10) + (second - 0xDC00))
            }
            _ => None,
        }
    }

    fn four(&mut self) -> Option<u32> {
        let digits = self.text.get(self.at..self.at + 4).filter(|digits| digits.bytes().all(|byte| byte.is_ascii_hexdigit()))?;
        self.at += 4;
        u32::from_str_radix(digits, 16).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let path = std::env::temp_dir().join(format!("xiaohu-native-packages-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Folder(path)
        }

        /// A package with this in its `vise.mod.json`, and a folder `textures`.
        fn package(&self, folder: &str, says: &str) -> PathBuf {
            let folder = self.0.join("packages").join(folder);
            std::fs::create_dir_all(folder.join("textures")).unwrap();
            std::fs::write(folder.join(MANIFEST), says).unwrap();
            folder
        }

        /// The packages whose textures count, in their order.
        fn order(&self) -> Vec<String> {
            let name = |lie: PathBuf| {
                assert!(lie.ends_with("textures"));
                lie.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned()
            };
            textures(&self.0).into_iter().map(name).collect()
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn says(id: &str, more: &str) -> String {
        format!(r#"{{ "schema": "vise.mod.v1", "id": "{id}"{more} }}"#)
    }

    #[test]
    fn packages_come_in_the_order_they_ask_for() {
        let folder = Folder::new("order");
        assert!(folder.order().is_empty(), "no packages at all");
        for (id, order) in [("a_last", "7"), ("b", "0"), ("Zebra", "0"), ("c_first", "-3")] {
            folder.package(id, &says(id, &format!(r#", "load_order": {order}"#)));
        }
        folder.package("a_none", &says("a_none", ""));
        // (Without a number it is nought; and of two with the same one the name decides, large letters first, as in VISE.)
        assert_eq!(folder.order(), ["c_first", "Zebra", "a_none", "b", "a_last"]);
    }

    #[test]
    fn only_a_valid_package_that_is_on_counts() {
        let folder = Folder::new("valid");
        let more = r#", "name": "Good \u00e9\ud83d\ude00", "version": "1.0", "plugins": ["plugins/not-there.asi"], "new": [1.5e3, true, null, {}]"#;
        folder.package("good", &format!("\u{feff}{}", says("good", more)));
        let script = folder.package("script", &says("script", r#", "entry": "scripts/main.luau""#));
        assert_eq!(folder.order(), ["good"], "a script that is named has to be there");
        std::fs::create_dir_all(script.join("scripts")).unwrap();
        std::fs::write(script.join(r"scripts\main.luau"), b"").unwrap();
        assert_eq!(folder.order(), ["good", "script"]);

        for (id, says) in [
            ("another", says("Another", "")),
            ("empty", String::new()),
            ("broken", says("broken", ",")),
            ("twice", says("twice", r#", "id": "twice""#)),
            ("new", says("new", "").replace("v1", "v2")),
            ("half", says("half", r#", "load_order": 1.5"#)),
            ("far", says("far", r#", "load_order": 1000001"#)),
            ("text", says("text", r#", "load_order": "1""#)),
            ("out", says("out", r#", "plugins": ["../out.asi"]"#)),
            ("large", says("large", &" ".repeat(LARGEST as usize))),
            ("lib", says("lib", "")),
            (r".disabled\off", says("off", "")),
            (".hidden", says(".hidden", "")),
        ] {
            folder.package(id, &says);
        }
        std::fs::create_dir_all(folder.0.join(r"packages\nothing\textures")).unwrap();
        std::fs::remove_dir(folder.package("no-textures", &says("no-textures", "")).join("textures")).unwrap();
        std::fs::write(folder.0.join(r"packages\a-file"), b"x").unwrap();
        assert_eq!(folder.order(), ["good", "script"]);
    }

    #[test]
    fn a_text_is_understood_whole_or_not_at_all() {
        assert_eq!(Json::of(r#" "a\n\"\\\/\u0041\ud83d\ude00é" "#), Some(Json::Text("a\n\"\\/A\u{1F600}é".into())));
        assert_eq!(Json::of("[ ]"), Some(Json::List(Vec::new())));
        assert_eq!(Json::of("-0.5E+3"), Some(Json::Number("-0.5E+3".into())));
        for broken in [
            "", "{", "[1,]", "[1 2]", "{\"a\":1,}", "{\"a\" 1}", "{a:1}", "01", "1.", "-", "+1", "1e", "tru", "\"", "\"\\x\"", "\"\\é\"", "\"\\u12\"", "\"\\u12é\"", "\"\\ud83d\"",
            "\"\\ude00\"", "\"\n\"", "1 1", "'a'", "é",
        ] {
            assert_eq!(Json::of(broken), None, "{broken}");
        }
        assert!(Json::of(&("[".repeat(DEEPEST) + &"]".repeat(DEEPEST))).is_some());
        assert!(Json::of(&"[".repeat(100_000)).is_none());
    }

    #[test]
    fn a_package_names_only_files_of_its_own() {
        for good in ["a.asi", "plugins/a.ASI", "a b/ü.asi", "..a/b.asi"] {
            assert!(is_inside(good, &[".asi"]), "{good}");
        }
        for bad in ["", ".asi", "a.dll", "/a.asi", "a//b.asi", "./a.asi", "a/../b.asi", r"a\b.asi", "C:/a.asi", "a.asi/"] {
            assert!(!is_inside(bad, &[".asi"]), "{bad}");
        }
        for good in ["a", "A.b_c-1", "com10", "console"] {
            assert!(is_an_id(good), "{good}");
        }
        for bad in ["", ".a", "-a", "a b", "a.", "a..b", "Lib", "examples", "nul.x", "COM1", "ä"] {
            assert!(!is_an_id(bad), "{bad}");
        }
    }
}
