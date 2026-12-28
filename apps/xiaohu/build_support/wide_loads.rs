//! A compiled replacement again, with its raw buffer reads in the form an NVIDIA card runs fastest
//! (`wide-loads/`, loaded with `XIAOHU_WIDE_LOADS`). Two things change and nothing else:
//!
//! - A raw read-only view taken from the view heap (`CreateHandleFromHeap`) comes out of a table that
//!   begins where the heap begins (`t0, space4`, without an end), by the same index.
//! - A read of two to four words of constants names the alignment its address has, 8 or 16 bytes, for
//!   the 4 dxc names whatever the address is.
//!
//! Measured on an RTX 4070 (driver 621.47, 256 words a thread, an address the compiler cannot see
//! through): a view of the heap takes 0.53 ms whatever the read names, one of a table 0.51 ms at 4 and
//! 0.13 ms at 16; where the bytes are in the nearest cache, 0.43 against 0.15 and 0.10 ms. The
//! alignment alone gains nothing, for it counts only at a view of a table.
//!
//! The alignment is a promise: an address that breaks it is rounded down without a word, and a read of
//! sixteen bytes is bounded as a whole, so its words past the view's end are not nought. So it is
//! named only where both hold for every input:
//!
//! - the address is a multiple of it by the arithmetic it is made with ([`low_bits`]), and
//! - the view's index is the slot of the title's memory where the list word says so, else the word
//!   ([`constants_views`]). With an address that takes no shift of the view (`t253`, never a multiple
//!   of 16 here) that is how a replacement reads constants, whose view has no end in the title's
//!   memory and whole rows elsewhere. A structured or raw view of the title's is read with its shift.
//!
//! The work is done on the listing (`dxc -dumpbin`), which dxcompiler.dll assembles and dxil.dll
//! validates and signs.

use std::collections::{HashMap, HashSet, VecDeque};

/// The index of the view of the title's memory (`HEAP_VIEW_SLOT`, `view_heap_layout.hlsli`) and of the
/// null view (`NULL_SLOT`), for both sizes of the view heap.
const MEMORY_SLOTS: [&str; 2] = ["606783", "1703935"];
const NULL_SLOTS: [&str; 2] = ["999999", "2097151"];

const RAW: &str = "%dx.types.ResourceProperties { i32 11, i32 0 }";
const FROM_HEAP: &str = "call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 ";
const FROM_TABLE: &str = "call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind { i32 0, i32 -1, i32 4, i8 0 }, i32 ";
const ANNOTATE: &str = "call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle ";
const RAW_LOADS: [&str; 2] = [
    "call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle ",
    "call %dx.types.ResRet.f32 @dx.op.rawBufferLoad.f32(i32 139, %dx.types.Handle ",
];

/// What was changed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Changed {
    pub views: usize,
    pub loads: usize,
}

/// `listing` in the form above; `None` where it takes no raw view from the heap.
pub fn widen(listing: &str) -> Result<Option<(String, Changed)>, String> {
    let mut lines: Vec<String> = listing
        .lines()
        .map(|l| {
            let code = if l.starts_with("  ") { l.split("  ; ").next().unwrap_or(l).trim_end() } else { l };
            code.to_owned()
        })
        .collect();
    let views = views_from_table(&mut lines);
    if views == 0 {
        return Ok(None);
    }
    declare(&mut lines)?;
    let loads = name_alignments(&mut lines);
    let mut text = lines.join("\n");
    text.push('\n');
    Ok(Some((text, Changed { views, loads })))
}

/// `  %x = op` as `(%x, op)`.
fn definition(line: &str) -> Option<(&str, &str)> {
    line.strip_prefix("  ").filter(|l| l.starts_with('%')).and_then(|l| l.split_once(" = "))
}

/// The handle and the properties an `annotateHandle` names.
fn annotated(op: &str) -> Option<(&str, &str)> {
    op.strip_prefix(ANNOTATE)?.strip_suffix(')')?.split_once(", ")
}

/// Takes the raw read-only views of the heap from the table. How many.
fn views_from_table(lines: &mut Vec<String>) -> usize {
    // Which kinds of view each handle is annotated as: raw read-only, another.
    let mut kinds: HashMap<String, (bool, bool)> = HashMap::new();
    for (_, op) in lines.iter().filter_map(|l| definition(l)) {
        if let Some((handle, properties)) = annotated(op) {
            let k = kinds.entry(handle.to_owned()).or_default();
            if properties == RAW { k.0 = true } else { k.1 = true }
        }
    }
    let mut taken = 0;
    // Handles another kind of view shares: a second one stands beside it for the raw views.
    let mut second: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::with_capacity(lines.len() + 8);
    for line in lines.drain(..) {
        let from_heap = definition(&line).and_then(|(name, op)| {
            let (index, rest) = op.strip_prefix(FROM_HEAP)?.split_once(", ")?;
            let non_uniform = rest.strip_prefix("i1 false, i1 ")?.strip_suffix(')')?;
            Some((name.to_owned(), format!("{FROM_TABLE}{index}, i1 {non_uniform})")))
        });
        let Some((name, table)) = from_heap else {
            out.push(line);
            continue;
        };
        match kinds.get(&name) {
            Some((true, false)) => out.push(format!("  {name} = {table}")),
            Some((true, true)) => {
                out.push(line);
                out.push(format!("  {} = {table}", beside(&name)));
                second.insert(name);
            }
            _ => {
                out.push(line);
                continue;
            }
        }
        taken += 1;
    }
    if !second.is_empty() {
        for line in &mut out {
            let moved = definition(line).and_then(|(name, op)| {
                let (handle, properties) = annotated(op)?;
                (properties == RAW && second.contains(handle))
                    .then(|| format!("  {name} = {ANNOTATE}{}, {properties})", beside(handle)))
            });
            if let Some(moved) = moved {
                *line = moved;
            }
        }
    }
    *lines = out;
    taken
}

/// The name of the handle beside `%n`: named, so that no numbered value moves.
fn beside(handle: &str) -> String {
    format!("%wl.{}", &handle[1..])
}

/// Declares the table: the types, the operation and the resource record of `t0.. space4`.
fn declare(lines: &mut Vec<String>) -> Result<(), String> {
    const HANDLE_TYPE: &str = "%dx.types.Handle = ";
    const ANNOTATE_DECL: &str = "declare %dx.types.Handle @dx.op.annotateHandle(";
    let find = |lines: &[String], start: &str| lines.iter().position(|l| l.starts_with(start));
    let at = find(lines, HANDLE_TYPE).ok_or("no handle type in the listing")?;
    if find(lines, "%dx.types.ResBind = ").is_none() {
        lines.insert(at + 1, "%dx.types.ResBind = type { i32, i32, i32, i8 }".to_owned());
    }
    if find(lines, "%struct.ByteAddressBuffer = ").is_none() {
        lines.insert(at + 1, "%struct.ByteAddressBuffer = type { i32 }".to_owned());
    }
    if find(lines, "declare %dx.types.Handle @dx.op.createHandleFromBinding(").is_none() {
        let i = find(lines, ANNOTATE_DECL).ok_or("annotateHandle is not declared in the listing")?;
        let made = lines[i].replace(
            "annotateHandle(i32, %dx.types.Handle, %dx.types.ResourceProperties)",
            "createHandleFromBinding(i32, %dx.types.ResBind, i32, i1)",
        );
        if made == lines[i] {
            return Err("annotateHandle is declared in another form".to_owned());
        }
        lines.insert(i, String::new());
        lines.insert(i, made);
    }
    if !lines.iter().any(|l| l.contains(FROM_HEAP)) {
        lines.retain(|l| !l.starts_with("declare %dx.types.Handle @dx.op.createHandleFromHeap("));
    }
    // `!dx.resources = !{!r}`, `!r = !{srvs, uavs, cbvs, samplers}`, `srvs` null or a node of records.
    let node = |l: &str| -> Option<u32> { l.strip_prefix('!')?.split_once(" = ")?.0.parse().ok() };
    let next = lines.iter().filter_map(|l| node(l)).max().ok_or("no metadata in the listing")? + 1;
    let place = |lines: &[String], name: &str| find(lines, &format!("{name} = ")).ok_or(format!("no metadata {name}"));
    let resources = find(lines, "!dx.resources = !{").ok_or("a program without resources by register")?;
    let all = lines[resources]["!dx.resources = !{".len()..].trim_end_matches('}').to_owned();
    let all = place(lines, &all)?;
    let (head, body) = lines[all].split_once("!{").ok_or("a resource node of another form")?;
    let (srvs, rest) = body.split_once(", ").ok_or("a resource node of another form")?;
    let (head, srvs, rest) = (head.to_owned(), srvs.to_owned(), rest.to_owned());
    let mut list_of_one = None;
    let count = if srvs == "null" {
        lines[all] = format!("{head}!{{!{}, {rest}", next + 1);
        list_of_one = Some(format!("!{} = !{{!{next}}}", next + 1));
        0
    } else {
        let i = place(lines, &srvs)?;
        let list = lines[i].strip_suffix('}').ok_or("a list of views of another form")?.to_owned();
        let count = list.matches('!').count() - 2;
        lines[i] = format!("{list}, !{next}}}");
        count
    };
    lines.push(format!(
        "!{next} = !{{i32 {count}, [0 x %struct.ByteAddressBuffer]* undef, !\"\", i32 4, i32 0, i32 -1, i32 11, i32 0, null}}"
    ));
    lines.extend(list_of_one);
    Ok(())
}

/// How a value's low bits follow from its operands'.
enum Rule<'a> {
    /// No more than the least of them: a sum, a difference, a choice, a least or greatest.
    Least(Vec<&'a str>),
    And(&'a str, &'a str),
    Product(&'a str, &'a str),
    ProductSum(&'a str, &'a str, &'a str),
    Left(&'a str, &'a str),
    Right(&'a str, &'a str),
}

/// The last word of each argument of `text`, `a, b, c`.
fn arguments(text: &str) -> Vec<&str> {
    text.split(", ").map(|a| a.rsplit(' ').next().unwrap_or(a)).collect()
}

/// The values a `phi i32` joins.
fn joined(op: &str) -> Option<Vec<&str>> {
    let list = op.strip_prefix("phi i32 ")?;
    Some(list.split("[ ").skip(1).filter_map(|p| p.split_once(", ").map(|(v, _)| v)).collect())
}

/// The two values a `select` of `i32` chooses from.
fn chosen(op: &str) -> Option<(&str, &str)> {
    let mut parts = op.strip_prefix("select i1 ")?.split(", i32 ");
    parts.next()?;
    Some((parts.next()?, parts.next()?))
}

/// The groupshared word a `load i32` reads.
fn shared_word(op: &str) -> Option<&str> {
    let place = op.strip_prefix("load i32, i32 addrspace(3)* ")?;
    Some(place.rsplit_once(", align ")?.0)
}

/// A call of `@dx.op.<name>.i32` that gives an `i32`: the name and the arguments.
fn operation(op: &str) -> Option<(&str, Vec<&str>)> {
    let (name, rest) = op.strip_prefix("call i32 @dx.op.")?.split_once(".i32(")?;
    Some((name, arguments(rest.rsplit_once(')')?.0)))
}

/// What a program's values are made of.
struct Values<'a> {
    of: HashMap<&'a str, &'a str>,
    /// The values stored to each groupshared word that nothing but plain loads and stores of that
    /// very word touch, by the word's place as the listing writes it.
    shared: HashMap<&'a str, Vec<&'a str>>,
}

impl<'a> Values<'a> {
    fn new(lines: &'a [String]) -> Self {
        let of: HashMap<&str, &str> = lines.iter().filter_map(|l| definition(l)).collect();
        let mut shared: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut spoiled: HashSet<&str> = HashSet::new();
        for line in lines.iter().filter(|l| l.starts_with("  ") && l.contains("addrspace(3)*")) {
            let word = |place: &str| !place.starts_with('%');
            let stored = line.strip_prefix("  store i32 ").and_then(|s| {
                let (value, place) = s.split_once(", i32 addrspace(3)* ")?;
                Some((value, place.rsplit_once(", align ")?.0))
            });
            if let Some((value, place)) = stored.filter(|(_, place)| word(place)) {
                shared.entry(place).or_default().push(value);
            } else if !definition(line).and_then(|(_, op)| shared_word(op)).is_some_and(word) {
                // A computed place, an exchange, a cast: any word of the arrays it names.
                spoiled.extend(globals(line));
            }
        }
        shared.retain(|place, _| globals(place).iter().all(|g| !spoiled.contains(g)));
        Self { of, shared }
    }

    fn rule(&self, op: &'a str) -> Option<Rule<'a>> {
        if let Some((a, b)) = chosen(op) {
            return Some(Rule::Least(vec![a, b]));
        }
        if let Some(values) = joined(op) {
            return Some(Rule::Least(values));
        }
        if let Some(word) = shared_word(op) {
            return self.shared.get(word).map(|v| Rule::Least(v.clone()));
        }
        if let Some((name, a)) = operation(op) {
            return match (name, a.as_slice()) {
                // IMax, IMin, UMax, UMin
                ("binary", &["37" | "38" | "39" | "40", a, b]) => Some(Rule::Least(vec![a, b])),
                // IMad, UMad
                ("tertiary", &["48" | "49", a, b, c]) => Some(Rule::ProductSum(a, b, c)),
                ("waveReadLaneFirst" | "waveReadLaneAt" | "quadReadLaneAt" | "quadOp", &[_, a, ..]) => {
                    Some(Rule::Least(vec![a]))
                }
                _ => None,
            };
        }
        let (name, rest) = op.split_once(' ')?;
        let rest = rest.trim_start_matches("nuw ").trim_start_matches("nsw ").trim_start_matches("exact ");
        let (a, b) = rest.strip_prefix("i32 ")?.split_once(", ")?;
        Some(match name {
            "add" | "sub" | "or" | "xor" => Rule::Least(vec![a, b]),
            "and" => Rule::And(a, b),
            "mul" => Rule::Product(a, b),
            "shl" => Rule::Left(a, b),
            "lshr" | "ashr" => Rule::Right(a, b),
            _ => return None,
        })
    }

    /// How many low bits of each value are certainly nought (32: all): the greatest numbers that agree
    /// with every value's rule at once, so that a loop's own values are no obstacle.
    fn low_bits(&self) -> HashMap<&'a str, u32> {
        let rules: HashMap<&str, Rule<'_>> =
            self.of.iter().filter_map(|(&v, &op)| Some((v, self.rule(op)?))).collect();
        let mut users: HashMap<&str, Vec<&str>> = HashMap::new();
        for (&v, rule) in &rules {
            let operands: Vec<&str> = match rule {
                Rule::Least(all) => all.clone(),
                Rule::And(a, b) | Rule::Product(a, b) | Rule::Left(a, b) | Rule::Right(a, b) => vec![*a, *b],
                Rule::ProductSum(a, b, c) => vec![*a, *b, *c],
            };
            for o in operands {
                users.entry(o).or_default().push(v);
            }
        }
        let mut bits: HashMap<&str, u32> = rules.keys().map(|&v| (v, 32)).collect();
        let mut work: VecDeque<&str> = rules.keys().copied().collect();
        while let Some(v) = work.pop_front() {
            let of = |x: &str| bits_of(&bits, x);
            let now = match &rules[v] {
                Rule::Least(all) => all.iter().map(|x| of(x)).min().unwrap_or(0),
                Rule::And(a, b) => of(a).max(of(b)),
                Rule::Product(a, b) => (of(a) + of(b)).min(32),
                Rule::ProductSum(a, b, c) => (of(a) + of(b)).min(32).min(of(c)),
                Rule::Left(a, b) => match number(b) {
                    Some(k) if k < 32 => (of(a) + k).min(32),
                    Some(_) => 0,
                    None => of(a),
                },
                Rule::Right(a, _) if of(a) == 32 => 32,
                Rule::Right(a, b) => number(b).filter(|&k| k < 32).map_or(0, |k| of(a).saturating_sub(k)),
            };
            if now < bits[v] {
                bits.insert(v, now);
                work.extend(users.get(v).into_iter().flatten().copied());
            }
        }
        bits
    }

    /// Whether `index` is, on every way it is made, the slot of the title's memory where the list word
    /// says so and else the word: the view of a table's constants.
    fn constants_view(&self, index: &'a str) -> bool {
        let slot = |v: &str| MEMORY_SLOTS.contains(&v) || NULL_SLOTS.contains(&v);
        let mut seen: HashSet<&str> = HashSet::new();
        let mut work = vec![index];
        while let Some(v) = work.pop() {
            if slot(v) || !seen.insert(v) {
                continue;
            }
            let Some(&op) = self.of.get(v) else { return false };
            if let Some((a, b)) = chosen(op) {
                if !MEMORY_SLOTS.contains(&a) && !MEMORY_SLOTS.contains(&b) {
                    work.extend([a, b]);
                }
            } else if let Some(values) = joined(op) {
                work.extend(values);
            } else if let Some(word) = shared_word(op) {
                let Some(stored) = self.shared.get(word) else { return false };
                work.extend(stored);
            } else {
                match operation(op) {
                    Some(("binary", a)) if a[0] == "40" && a.len() == 3 && NULL_SLOTS.contains(&a[2]) => work.push(a[1]),
                    Some(("waveReadLaneFirst", a)) if a.len() == 2 => work.push(a[1]),
                    _ => return false,
                }
            }
        }
        true
    }
}

/// The global variables a line names.
fn globals(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices('@') {
        let name = &text[at..];
        let end = if name[1..].starts_with('"') {
            name[2..].find('"').map_or(name.len(), |e| e + 3)
        } else {
            name.find([' ', ',', ')', '(']).unwrap_or(name.len())
        };
        if !name.starts_with("@dx.") {
            found.push(&name[..end]);
        }
    }
    found
}

/// A constant operand's value.
fn number(v: &str) -> Option<u32> {
    v.parse::<i64>().ok().map(|n| n as u32)
}

/// [`Values::low_bits`] of an operand: a constant's own, none of a value without a rule.
fn bits_of(bits: &HashMap<&str, u32>, v: &str) -> u32 {
    if v.starts_with('%') { bits.get(v).copied().unwrap_or(0) } else { number(v).map_or(0, u32::trailing_zeros) }
}

/// Names the alignment of every read of constants whose address is proved to have it. How many.
fn name_alignments(lines: &mut [String]) -> usize {
    let mut changes: Vec<(usize, String)> = Vec::new();
    {
        let values = Values::new(lines);
        let bits = values.low_bits();
        let mut known: HashMap<&str, bool> = HashMap::new();
        for (at, line) in lines.iter().enumerate() {
            let Some((name, op)) = definition(line) else { continue };
            let Some((call, rest)) = RAW_LOADS.iter().find_map(|&c| Some((c, op.strip_prefix(c)?))) else { continue };
            // `%handle, i32 address, i32 undef, i8 mask, i32 4)`
            let Some(rest) = rest.strip_suffix(", i32 4)") else { continue };
            let parts: Vec<&str> = rest.split(", ").collect();
            let &[handle, address, second, mask] = parts.as_slice() else { continue };
            let (Some(address), Some(mask)) = (address.strip_prefix("i32 "), mask.strip_prefix("i8 ")) else { continue };
            let row = match (mask, bits_of(&bits, address)) {
                ("7" | "15", 4..) => Some(("15", 16)),
                ("3" | "7" | "15", 3..) => Some((mask, 8)),
                _ => None,
            };
            let Some((mask, alignment)) = row else { continue };
            let constants = *known.entry(handle).or_insert_with(|| {
                values.of.get(handle).copied().and_then(annotated).is_some_and(|(view, properties)| {
                    let index = values.of.get(view).copied().and_then(|op| op.strip_prefix(FROM_TABLE)?.split_once(", "));
                    properties == RAW && index.is_some_and(|(index, _)| values.constants_view(index))
                })
            });
            if constants {
                changes.push((at, format!("  {name} = {call}{handle}, i32 {address}, {second}, i8 {mask}, i32 {alignment})")));
            }
        }
    }
    let count = changes.len();
    for (at, line) in changes {
        lines[at] = line;
    }
    count
}

#[cfg(test)]
mod tests {
    use super::{Changed, widen};

    /// A program that reads constants, a structured view with its shift, and a texture by one index.
    const PROGRAM: &str = r#"%dx.types.Handle = type { i8* }
%dx.types.ResourceProperties = type { i32, i32 }

@shared = external addrspace(3) global [2 x i32], align 4

define void @main() {
  %1 = and i32 %0, 268435455
  %2 = shl nuw i32 %1, 4  ; a comment
  %3 = icmp slt i32 %0, 0
  %4 = select i1 %3, i32 606783, i32 %0
  %5 = call i32 @dx.op.binary.i32(i32 40, i32 %4, i32 999999)
  %6 = select i1 %3, i32 %2, i32 0
  %7 = call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 %5, i1 false, i1 false)
  %8 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %7, %dx.types.ResourceProperties { i32 11, i32 0 })
  %9 = add i32 %6, 32
  %10 = call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle %8, i32 %9, i32 undef, i8 7, i32 4)
  %11 = add i32 %6, 24
  %12 = call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle %8, i32 %11, i32 undef, i8 3, i32 4)
  %13 = add i32 %6, %99
  %14 = call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle %8, i32 %13, i32 undef, i8 15, i32 4)
  %15 = call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 %0, i1 false, i1 true)
  %16 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %15, %dx.types.ResourceProperties { i32 11, i32 0 })
  %17 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %15, %dx.types.ResourceProperties { i32 2, i32 1033 })
  %18 = call %dx.types.ResRet.i32 @dx.op.rawBufferLoad.i32(i32 139, %dx.types.Handle %16, i32 %2, i32 undef, i8 15, i32 4)
  ret void
}

declare %dx.types.Handle @dx.op.createHandleFromHeap(i32, i32, i1, i1) #0
declare %dx.types.Handle @dx.op.annotateHandle(i32, %dx.types.Handle, %dx.types.ResourceProperties) #0

!dx.resources = !{!4}
!4 = !{null, null, !8, null}
!8 = !{!9}
!9 = !{i32 0, %UserData* undef, !"", i32 0, i32 0, i32 1, i32 32, null}
"#;

    #[test]
    fn constants_name_their_alignment_and_nothing_else_does() {
        let (text, changed) = widen(PROGRAM).unwrap().unwrap();
        assert_eq!(changed, Changed { views: 2, loads: 2 });
        let has = |s: &str| assert!(text.contains(s), "{s}\nin\n{text}");
        has("  %7 = call %dx.types.Handle @dx.op.createHandleFromBinding(i32 217, %dx.types.ResBind { i32 0, i32 -1, i32 4, i8 0 }, i32 %5, i1 false)\n");
        has("Handle %8, i32 %9, i32 undef, i8 15, i32 16)");
        has("Handle %8, i32 %11, i32 undef, i8 3, i32 8)");
        // An address with something unknown in it, and a view that need not be constants.
        has("Handle %8, i32 %13, i32 undef, i8 15, i32 4)");
        has("Handle %16, i32 %2, i32 undef, i8 15, i32 4)");
        // The texture keeps its handle, the raw view has one of its own beside it.
        has("  %15 = call %dx.types.Handle @dx.op.createHandleFromHeap(i32 218, i32 %0, i1 false, i1 true)\n  %wl.15 = ");
        has("%16 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %wl.15, ");
        has("%17 = call %dx.types.Handle @dx.op.annotateHandle(i32 216, %dx.types.Handle %15, ");
        has("!4 = !{!11, null, !8, null}");
        has("!11 = !{!10}");
        has("!10 = !{i32 0, [0 x %struct.ByteAddressBuffer]* undef, !\"\", i32 4, i32 0, i32 -1, i32 11, i32 0, null}");
    }

    #[test]
    fn addresses_kept_in_groupshared_words_are_proved_by_every_store() {
        let kept = PROGRAM.replace(
            "  %9 = add i32 %6, 32\n",
            "  store i32 %6, i32 addrspace(3)* getelementptr inbounds ([2 x i32], [2 x i32] addrspace(3)* @shared, i32 0, i32 1), align 4\n  \
             %9 = load i32, i32 addrspace(3)* getelementptr inbounds ([2 x i32], [2 x i32] addrspace(3)* @shared, i32 0, i32 1), align 4\n",
        );
        assert_eq!(widen(&kept).unwrap().unwrap().1.loads, 2);
        // One store by a computed place can be to any word.
        let spoiled = kept.replace(
            "  ret void\n",
            "  %19 = getelementptr [2 x i32], [2 x i32] addrspace(3)* @shared, i32 0, i32 %0\n  store i32 %0, i32 addrspace(3)* %19, align 4\n  ret void\n",
        );
        assert_eq!(widen(&spoiled).unwrap().unwrap().1.loads, 1);
    }

    #[test]
    fn a_program_without_raw_views_of_the_heap_is_left_alone() {
        assert_eq!(widen("%dx.types.Handle = type { i8* }\n"), Ok(None));
    }
}
