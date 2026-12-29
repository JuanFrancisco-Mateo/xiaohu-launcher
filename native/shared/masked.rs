//! The player's Windows name is kept out of the logs: they get shared as they are, and paths of the profile's folder are all over them.
//!
//! The folder `USERPROFILE` names is looked for as it is. A path can have a name in it all the same: another account's, or under Wine the one of Linux
//! (`Z:\home\alice`), which no variable tells. So what stands behind `Users` or `home` in a whole path goes too ([`without_accounts`]).
//!
//! Both workspaces have this file (the native program's core names it by its path).
use std::io::Write;

/// What stands in the name's place, as in the logs `xiaohu-native zip-logs` packs.
const NAME: &[u8] = b"<user>";

fn is_separator(b: u8) -> bool {
    matches!(b, b'/' | b'\\')
}

/// The profile's folder (`USERPROFILE`), and a text's bytes that may still become it.
pub struct Mask {
    /// The folder's parts (`C:`, `Users`, the name); none: nothing is looked for.
    parts: Vec<Vec<u8>>,
    held: Vec<u8>,
}

/// How a text begins with the folder.
enum Found {
    No,
    /// It ends before that is known.
    Perhaps,
    /// The name is there, from and to.
    Name(usize, usize),
}

impl Mask {
    pub fn new() -> Mask {
        Mask::of(&std::env::var("USERPROFILE").unwrap_or_default())
    }

    fn of(profile: &str) -> Mask {
        let parts: Vec<Vec<u8>> = profile.trim().split(['/', '\\']).filter(|p| !p.is_empty()).map(|p| p.as_bytes().to_vec()).collect();
        // (A folder with nothing above it is a word like any other.)
        Mask { parts: if parts.len() < 2 { Vec::new() } else { parts }, held: Vec::new() }
    }

    fn look(&self, text: &[u8]) -> Found {
        let (mut at, mut name) = (0, 0);
        for (i, part) in self.parts.iter().enumerate() {
            if i > 0 {
                // (One or two of them: paths in quotes have each twice.)
                let run = text[at..].iter().take_while(|b| is_separator(**b)).count();
                match (run, at + run == text.len()) {
                    (_, true) => return Found::Perhaps,
                    (0, _) => return Found::No,
                    _ => at += run,
                }
            }
            name = at;
            let here = &text[at..];
            let len = part.len().min(here.len());
            if !here[..len].eq_ignore_ascii_case(&part[..len]) {
                return Found::No;
            }
            if len < part.len() {
                return Found::Perhaps;
            }
            at += len;
        }
        match text.get(at) {
            None => Found::Perhaps,
            // (A longer name that begins alike.)
            Some(b) if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-') || !b.is_ascii() => Found::No,
            Some(_) => Found::Name(name, at),
        }
    }

    /// The text behind what came before, the name left out. Its last bytes wait for the next call if they may be the folder's beginning.
    pub fn next(&mut self, text: &[u8]) -> Vec<u8> {
        if self.parts.is_empty() {
            return text.to_vec();
        }
        self.held.extend_from_slice(text);
        let first = self.parts[0][0];
        let (mut out, mut copied, mut at) = (Vec::with_capacity(self.held.len()), 0, 0);
        while at < self.held.len() {
            if self.held[at].eq_ignore_ascii_case(&first) {
                match self.look(&self.held[at..]) {
                    Found::No => {}
                    Found::Perhaps => break,
                    Found::Name(from, to) => {
                        out.extend_from_slice(&self.held[copied..at + from]);
                        out.extend_from_slice(NAME);
                        copied = at + to;
                        at = copied;
                        continue;
                    }
                }
            }
            at += 1;
        }
        out.extend_from_slice(&self.held[copied..at]);
        self.held.drain(..at);
        out
    }

    /// What still waited: the text is over.
    pub fn rest(&mut self) -> Vec<u8> {
        // (With an end behind it what waits is the folder or is not.)
        let mut out = self.next(b"\n");
        out.append(&mut self.held);
        out.pop();
        out
    }
}

impl Mask {
    /// A whole text (a line, or some) without the name of the profile, or of any other account in a path.
    pub fn whole(&mut self, text: &[u8]) -> Vec<u8> {
        let mut out = self.next(text);
        out.append(&mut self.rest());
        without_accounts(&out)
    }
}

impl Default for Mask {
    fn default() -> Self {
        Mask::new()
    }
}

/// A whole text without the names of accounts in paths: `...\Users\<name>` and `.../home/<name>`, with whichever separators.
///
/// Where such a name ends nobody says, for there may be spaces in it: at a separator, a quote, an end of the line, before `: ` or before the next
/// `word=` of a line of the log. Rather too much goes than too little. Folders of the game's that are called so (`data/users/`) stay: something of a path
/// stands right before them.
pub fn without_accounts(text: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let (mut copied, mut at) = (0, 0);
    while at < text.len() {
        match account(text, at) {
            Some((from, to)) => {
                out.extend_from_slice(&text[copied..from]);
                out.extend_from_slice(NAME);
                (copied, at) = (to, to);
            }
            None => at += 1,
        }
    }
    out.extend_from_slice(&text[copied..]);
    out
}

/// From and to where the name is, if a path that has one begins or goes on at `at` with a separator.
fn account(text: &[u8], at: usize) -> Option<(usize, usize)> {
    let separators = |from: usize| text[from..].iter().take_while(|b| is_separator(**b)).count();
    if !is_separator(text[at]) || at > 0 && (is_separator(text[at - 1]) || text[at - 1].is_ascii_alphanumeric() || matches!(text[at - 1], b'_' | b'-' | b'.') || !text[at - 1].is_ascii()) {
        return None;
    }
    let before = &text[..at];
    if text[at..].starts_with(b"//") && [&b"http:"[..], b"https:"].iter().any(|scheme| before.len() >= scheme.len() && before[before.len() - scheme.len()..].eq_ignore_ascii_case(scheme)) {
        return None;
    }
    let root = at + separators(at);
    let end = [&b"users"[..], b"home"].iter().find(|r| text.get(root..root + r.len()).is_some_and(|t| t.eq_ignore_ascii_case(r))).map(|r| root + r.len())?;
    let run = separators(end);
    let from = end + run;
    let rest = &text[from..];
    let field = |i: usize| {
        let word = rest[i + 1..].iter().take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.')).count();
        word > 0 && rest.get(i + 1 + word) == Some(&b'=')
    };
    let len = (0..rest.len()).find(|&i| match rest[i] {
        b'/' | b'\\' | b'"' | b'\r' | b'\n' | b'\t' | 0 => true,
        b':' => rest.get(i + 1) == Some(&b' '),
        b' ' => field(i),
        _ => false,
    });
    let to = from + len.unwrap_or(rest.len());
    let name = &text[from..to];
    (run > 0 && !name.iter().all(|b| *b == b' ') && !matches!(name, b"." | b"..") && !name.starts_with(NAME)).then_some((from, to))
}

/// Writes whole lines without the name.
pub struct Masked<W>(W, Mask);

impl<W: Write> Masked<W> {
    pub fn new(to: W) -> Masked<W> {
        Masked(to, Mask::new())
    }
}

impl<W: Write> Write for Masked<W> {
    fn write(&mut self, text: &[u8]) -> std::io::Result<usize> {
        let out = self.1.whole(text);
        self.0.write_all(&out).map(|()| text.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(profile: &str, text: &str) -> String {
        let mut mask = Mask::of(profile);
        let mut out = mask.next(text.as_bytes());
        out.extend(mask.rest());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn the_name_goes_and_the_rest_stays() {
        for (text, wanted) in [
            (r"file=C:\Users\Al Ice\AppData\x.bin end", r"file=C:\Users\<user>\AppData\x.bin end"),
            (r"c:/users/AL ICE/a and C:\Users\Al Ice\b", r"c:/users/<user>/a and C:\Users\<user>\b"),
            (r#"{"at":"C:\\Users\\Al Ice\\x"}"#, r#"{"at":"C:\\Users\\<user>\\x"}"#),
            (r"home C:\Users\Al Ice", r"home C:\Users\<user>"),
            (r"C:\Users\Al Ice2\x C:\Users\Bob\x Al Ice CC:", r"C:\Users\Al Ice2\x C:\Users\Bob\x Al Ice CC:"),
            ("C:\\Users\\Al Ice\nnext C", "C:\\Users\\<user>\nnext C"),
        ] {
            assert_eq!(whole(r"C:\Users\Al Ice", text), wanted);
        }
        assert_eq!(whole(r"D:\Profiles\Zoë", r"D:\Profiles\Zoë\x"), r"D:\Profiles\<user>\x");
        assert_eq!(whole("", r"C:\Users\Al Ice\x"), r"C:\Users\Al Ice\x");
        assert_eq!(whole("C:", r"C:\x"), r"C:\x");
    }

    #[test]
    fn text_in_pieces_comes_out_the_same() {
        let text = r"a CC:\Users\Alice\x C:\Users\Alice, C:\User C:\Users\Alicent C:";
        for size in 1..text.len() {
            let mut mask = Mask::of(r"C:\Users\Alice");
            let mut out: Vec<u8> = text.as_bytes().chunks(size).flat_map(|c| mask.next(c)).collect();
            out.extend(mask.rest());
            assert_eq!(String::from_utf8(out).unwrap(), r"a CC:\Users\<user>\x C:\Users\<user>, C:\User C:\Users\Alicent C:", "{size}");
        }
    }

    #[test]
    fn a_writer_gives_lines_on_at_once() {
        let mut to = Masked(Vec::new(), Mask::of(r"C:\Users\Alice"));
        to.write_all(b"drive C").unwrap();
        assert_eq!(to.0, b"drive C");
        to.write_all(b"\nC:\\Users\\Alice\\x\n").unwrap();
        assert_eq!(to.0, b"drive C\nC:\\Users\\<user>\\x\n");
        to.0.clear();
        to.write_all(b"at Z:\\home\\alice\\x\n").unwrap();
        assert_eq!(to.0, b"at Z:\\home\\<user>\\x\n");
    }

    #[test]
    fn no_other_account_stands_in_a_path_either() {
        for (text, wanted) in [
            (r"C:\Users\Al Ice\a, C:\Users\Bob\b", r"C:\Users\<user>\a, C:\Users\<user>\b"),
            (r#"Z:\home\alice\.steam and "/home/alice" and '/home/al ice/x'"#, r#"Z:\home\<user>\.steam and "/home/<user>" and '/home/<user>/x'"#),
            (r#"{"at":"D:\\Users\\Bob Lee\\x"} \\?\C:\users\bob\x"#, r#"{"at":"D:\\Users\\<user>\\x"} \\?\C:\users\<user>\x"#),
            ("open C:\\Users\\Bob Lee: denied\nC:\\Users\\Zo\u{eb}\nnext", "open C:\\Users\\<user>: denied\nC:\\Users\\<user>\nnext"),
            (r"home=C:\Users\Al Ice size=3 from=C:\Users\Bob Lee size=4", r"home=C:\Users\<user> size=3 from=C:\Users\<user> size=4"),
            // What is no account's folder stays: the game's own, addresses, a folder nothing stands in.
            (r"data/users/list.bin https://home/page x/home/y C:\Users\ /home /homes/x", r"data/users/list.bin https://home/page x/home/y C:\Users\ /home /homes/x"),
        ] {
            let got = String::from_utf8(Mask::of(r"C:\Users\Al Ice").whole(text.as_bytes())).unwrap();
            assert_eq!(got, wanted);
            // (Once more: nothing is left to do.)
            assert_eq!(without_accounts(got.as_bytes()), got.as_bytes());
        }
    }
}
