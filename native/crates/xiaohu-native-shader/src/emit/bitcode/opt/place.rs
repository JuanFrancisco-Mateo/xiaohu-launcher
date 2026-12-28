//! Values that several branches of a compute program work out again are worked out once
//! (for Radeon cards: [`crate::emit::radeon::JOINS`]).
//!
//! `CS_ScreenProbes_ActivateRays` ([`ACTIVATE_RAYS`]) looks a point up in a tree of cells, and
//! each way through the tree makes the same cell number and the same tests of its bounds anew. A
//! Radeon has 256 vector registers for a lane and this program needs more: AMD's compiler keeps
//! the rest in memory, which is what its time then goes to.
//!
//! An instruction whose value does not depend on where it runs, and that cannot trap, is first
//! moved up into the block that makes the last of its operands. Equal ones stand in one block
//! then, or one above the other, and [`REUSE`] makes them one. Then each is moved down into the
//! lowest block above all its readers, never into a loop it was not in. Every reader gets the
//! value it got before: nothing but the place changes.
//!
//! The idea, the two numbers a program has to reach and the list of what calls may read are
//! others' work (CREDITS.md); after C. Click, "Global code motion / global value numbering".

use super::*;
use crate::emit::radeon::ACTIVATE_RAYS;

/// Of a program's instructions at least so many, and at least so many in a hundred, must become
/// one with another, or the program is left as it was: smaller ones fit the registers, and values
/// kept for longer only cost them more.
const LEAST_MERGED: usize = 3000;
const LEAST_SHARE: usize = 20;

impl Module {
    /// Moves the values and merges the equal ones; whether the program was changed. The one
    /// program known to need it has it whatever it gains (shorter float operations leave less to
    /// merge), another only from [`LEAST_MERGED`] and [`LEAST_SHARE`] on.
    pub(crate) fn place_shared_values(&mut self, hash: u64) -> bool {
        let (merged, share) = if hash == ACTIVATE_RAYS { (1, 0) } else { (LEAST_MERGED, LEAST_SHARE) };
        self.place_shared_values_from(merged, share)
    }

    fn place_shared_values_from(&mut self, least_merged: usize, least_share: usize) -> bool {
        if self.blocks.len() < 2 {
            return false;
        }
        let effects = self.effects();
        self.drop_dead_insts(&effects);
        let count = |m: &Self| m.blocks.iter().map(|b| b.body.len()).sum::<usize>();
        let before = count(self);
        if before < least_merged {
            return false;
        }
        // (moves and merges only: the tree of blocks stays as it is throughout)
        let tree = self.dominator_tree();
        let Some(loops) = loops_of(&tree) else { return false };
        let saved = (self.insts.clone(), self.blocks.clone());
        if self.move_up(&effects, &tree, &loops) && self.merge(REUSE | FIXED, &effects) {
            self.drop_dead_insts(&effects);
            let gone = before.saturating_sub(count(self));
            if gone >= least_merged && gone * 100 >= before * least_share {
                self.move_down(&effects, &tree, &loops);
                return true;
            }
        }
        (self.insts, self.blocks) = saved;
        false
    }

    /// Whether instruction `i` gives the same value wherever it runs and cannot trap there. Not a
    /// division of integers (a branch may keep its divisor from zero), nor a float made an integer
    /// (not defined out of range). A shift by the width or more has no defined result, but nobody
    /// reads it on a way that did not make it before.
    fn placeable(&self, effects: &[Effect], i: u32) -> bool {
        if self.class(effects, i) != Effect::Pure {
            return false;
        }
        match &self.insts[i as usize].op {
            Op::Bin(b, ..) => !matches!(b, Bin::UDiv | Bin::SDiv | Bin::URem),
            Op::Cast(c, _) => !matches!(c, Cast::FpToUi | Cast::FpToSi),
            Op::Cmp(..) | Op::Select(..) | Op::Extract(..) => true,
            Op::Call(f, args) => self.funcs[*f as usize]
                .name
                .strip_prefix("dx.op.")
                .is_some_and(|name| self.is_own_math(name, args)),
            _ => false,
        }
    }

    /// Whether the call is arithmetic of the lane's own that cannot trap on any bits: it reads no view, no memory, no input and no other
    /// lane. (Of `unary`, 6 to 30: behind them come the derivatives. Of `binary`, the maxima and minima.)
    fn is_own_math(&self, name: &str, args: &[V]) -> bool {
        let base = name.split('.').next().unwrap_or(name);
        let code = || args.first().and_then(|&a| self.int_value(a));
        match base {
            "unary" => matches!(code(), Some(6..=30)),
            "binary" => matches!(code(), Some(35..=40)),
            "unaryBits" | "tertiary" | "quaternary" | "isSpecialFloat" | "legacyF16ToF32" | "legacyF32ToF16" | "bitcastI16toF16"
            | "bitcastF16toI16" | "makeDouble" | "splitDouble" | "dot2AddHalf" | "dot2" | "dot3" | "dot4" => true,
            _ => false,
        }
    }

    /// Whether the call reads its operands in the lane that runs it and in no other. A call not
    /// named here may read them in lanes that never come to its block (a read of a named lane or
    /// of the quad, a sample that takes derivatives): those operands stay where every lane makes
    /// them.
    fn reads_own_lane(&self, f: u32, args: &[V]) -> bool {
        let Some(name) = self.funcs[f as usize].name.strip_prefix("dx.op.") else {
            return false;
        };
        if self.is_own_math(name, args) {
            return true;
        }
        let base = name.split('.').next().unwrap_or(name);
        matches!(
            base,
            "bufferLoad"
                | "bufferStore"
                | "rawBufferLoad"
                | "rawBufferStore"
                | "textureLoad"
                | "textureStore"
                | "textureGather"
                | "textureGatherCmp"
                | "sampleLevel"
                | "sampleGrad"
                | "sampleCmpLevelZero"
                | "sampleCmpLevel"
                | "getDimensions"
                | "cbufferLoadLegacy"
                | "createHandle"
                | "createHandleFromHeap"
                | "createHandleFromBinding"
                | "annotateHandle"
                | "atomicBinOp"
                | "atomicCompareExchange"
                | "waveReadLaneFirst"
                | "waveActiveOp"
                | "waveActiveBit"
                | "waveActiveAllEqual"
                | "waveActiveBallot"
                | "waveAllTrue"
                | "waveAnyTrue"
                | "waveAllOp"
                | "wavePrefixOp"
                | "allocateRayQuery"
                | "barrier"
        ) || base.starts_with("rayQuery_")
    }

    /// Per instruction the block it stands in (`usize::MAX`: none).
    fn homes(&self, tree: &Tree) -> Vec<usize> {
        let mut home = vec![usize::MAX; self.insts.len()];
        for &b in &tree.order {
            for &i in self.blocks[b].phis.iter().chain(&self.blocks[b].body) {
                home[i as usize] = b;
            }
        }
        home
    }

    fn move_up(&mut self, effects: &[Effect], tree: &Tree, loops: &[u64]) -> bool {
        let mut home = self.homes(tree);
        let mut changed = false;
        for &b in tree.order.iter().skip(1) {
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut keep = Vec::with_capacity(body.len());
            for i in body {
                let mut to = None::<usize>;
                let mut known = self.placeable(effects, i);
                if known {
                    for_each_operand(&self.insts[i as usize].op, |v| {
                        let V::Inst(d) = v else { return };
                        let made = home[d as usize];
                        if made == usize::MAX {
                            known = false;
                        } else if to.is_none_or(|t: usize| tree.depth[made] > tree.depth[t]) {
                            to = Some(made);
                        }
                    });
                }
                match to {
                    Some(to) if known && to != b && loops[to] & !loops[b] == 0 => {
                        home[i as usize] = to;
                        // behind its operands and what came up before it
                        self.blocks[to].body.push(i);
                        changed = true;
                    }
                    _ => keep.push(i),
                }
            }
            self.blocks[b].body = keep;
        }
        changed
    }

    fn move_down(&mut self, effects: &[Effect], tree: &Tree, loops: &[u64]) {
        let mut home = self.homes(tree);
        // Per instruction: those that read it, the blocks that read it at their end (a branch, or
        // a join in a block behind), and whether a call may read it in another lane.
        let mut readers: Vec<Vec<u32>> = vec![Vec::new(); self.insts.len()];
        let mut ends: Vec<Vec<usize>> = vec![Vec::new(); self.insts.len()];
        let mut stays = vec![false; self.insts.len()];
        for &b in &tree.order {
            for &p in &self.blocks[b].phis {
                if let Op::Phi(incoming) = &self.insts[p as usize].op {
                    for &(v, from) in incoming {
                        if let V::Inst(d) = v {
                            ends[d as usize].push(from);
                        }
                    }
                }
            }
            for &i in &self.blocks[b].body {
                let op = &self.insts[i as usize].op;
                let elsewhere = matches!(op, Op::Call(f, args) if !self.reads_own_lane(*f, args));
                for_each_operand(op, |v| {
                    if let V::Inst(d) = v {
                        readers[d as usize].push(i);
                        stays[d as usize] |= elsewhere;
                    }
                });
            }
            if let Some(Term::CondBr(V::Inst(c), ..)) = self.blocks[b].term {
                ends[c as usize].push(b);
            }
        }
        // From the bottom up and from each block's end: a reader has its place before what it
        // reads looks for one.
        for &b in tree.order.iter().rev() {
            let body = std::mem::take(&mut self.blocks[b].body);
            let mut keep = Vec::with_capacity(body.len());
            for &i in body.iter().rev() {
                let mut low = None::<usize>;
                let mut known = !stays[i as usize] && self.placeable(effects, i);
                if known {
                    let read_in = readers[i as usize].iter().map(|&r| home[r as usize]);
                    for u in ends[i as usize].iter().copied().chain(read_in) {
                        if u == usize::MAX || tree.idom[u] == usize::MAX {
                            known = false;
                            break;
                        }
                        low = Some(low.map_or(u, |l| common(tree, l, u)));
                    }
                }
                let Some(low) = low.filter(|_| known) else {
                    keep.push(i);
                    continue;
                };
                // From there up to where it stands: the lowest block in the fewest loops.
                let (mut best, mut at) = (low, low);
                while at != b {
                    let above = tree.idom[at];
                    if above == at {
                        // (it does not stand above its readers: left alone)
                        best = b;
                        break;
                    }
                    at = above;
                    if loops[at].count_ones() < loops[best].count_ones() {
                        best = at;
                    }
                }
                if best == b || loops[best] & !loops[b] != 0 {
                    keep.push(i);
                } else {
                    home[i as usize] = best;
                    // That block is done: first in it, ahead of its readers and of those of its
                    // readers that came down before.
                    self.blocks[best].body.insert(0, i);
                }
            }
            keep.reverse();
            self.blocks[b].body = keep;
        }
    }
}

/// The lowest block above both.
fn common(tree: &Tree, mut a: usize, mut b: usize) -> usize {
    while a != b {
        if tree.depth[a] >= tree.depth[b] {
            a = tree.idom[a];
        } else {
            b = tree.idom[b];
        }
    }
    a
}

/// Per block the loops it is in, a bit for each; `None` with more than 64 of them.
fn loops_of(tree: &Tree) -> Option<Vec<u64>> {
    let mut loops = vec![0u64; tree.preds.len()];
    let mut count = 0u32;
    for &head in &tree.order {
        let mut stack: Vec<usize> =
            tree.preds[head].iter().copied().filter(|&p| dominates(&tree.idom, head, p)).collect();
        if stack.is_empty() {
            continue;
        }
        if count == u64::BITS {
            return None;
        }
        let bit = 1u64 << count;
        count += 1;
        loops[head] |= bit;
        while let Some(b) = stack.pop() {
            if loops[b] & bit == 0 {
                loops[b] |= bit;
                stack.extend(&tree.preds[b]);
            }
        }
    }
    Some(loops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::emit::shader::Shader;

    /// The store of `v` at place `a`, in block `b`.
    fn store(s: &mut Shader, b: usize, a: V, v: V) {
        let (i32t, void) = (s.t.i32, s.t.void);
        let view = s.root_uav_handle(0);
        let (undef, mask, align) = (s.m.undef(i32t), s.m.i8(1), s.m.i32(4));
        let args = [view, a, undef, v, undef, undef, undef, mask, align];
        s.op(b, "rawBufferStore.i32", Attr::NoUnwind, void, 140, &args);
    }

    /// Both sides of a branch make the same `2 * steps` steps of arithmetic from the thread's
    /// number and store the result; with `divide` the second side divides it by the number.
    fn two_sides(steps: u32, divide: bool) -> (Shader, [usize; 4]) {
        let mut s = Shader::new(false);
        let i32t = s.t.i32;
        let entry = s.entry;
        let [left, right, end] = [(); 3].map(|()| s.m.new_block());
        let a = s.op(entry, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let one = s.m.i32(1);
        let bit = s.m.bin(entry, Bin::And, a, one);
        let odd = s.m.cmp(entry, pred::EQ, bit, one);
        s.m.terminate(entry, Term::CondBr(odd, left, right));
        for (side, b) in [left, right].into_iter().enumerate() {
            let mut v = a;
            for k in 0..steps {
                let k = s.m.i32(k + 3);
                let x = s.m.bin(b, Bin::Mul, v, k);
                v = s.m.bin(b, Bin::Xor, x, a);
            }
            if divide && side == 1 {
                v = s.m.bin(b, Bin::UDiv, v, a);
            }
            store(&mut s, b, a, v);
            s.m.terminate(b, Term::Br(end));
        }
        s.m.terminate(end, Term::Ret);
        (s, [entry, left, right, end])
    }

    /// The arithmetic in each block.
    fn sizes(m: &Module, blocks: [usize; 4]) -> [usize; 4] {
        blocks.map(|b| {
            m.blocks[b].body.iter().filter(|&&i| matches!(m.insts[i as usize].op, Op::Bin(..))).count()
        })
    }

    #[test]
    fn what_both_sides_make_is_made_once_above_them() {
        let (mut s, blocks) = two_sides(8, false);
        assert_eq!(sizes(&s.m, blocks), [1, 16, 16, 0]);
        assert!(s.m.place_shared_values_from(8, 20));
        assert_eq!(sizes(&s.m, blocks), [17, 0, 0, 0]);
    }

    /// It may be the branch that keeps the divisor from zero.
    #[test]
    fn a_division_stays_behind_its_branch() {
        let (mut s, blocks) = two_sides(8, true);
        assert!(s.m.place_shared_values_from(8, 20));
        assert_eq!(sizes(&s.m, blocks), [17, 0, 1, 0]);
    }

    #[test]
    fn a_program_that_gains_too_little_is_left_as_it_was() {
        for (merged, share) in [(25, 0), (8, 90), (LEAST_MERGED, LEAST_SHARE)] {
            let (mut s, blocks) = two_sides(8, false);
            assert!(!s.m.place_shared_values_from(merged, share), "{merged} {share}");
            assert_eq!(sizes(&s.m, blocks), [1, 16, 16, 0]);
        }
    }

    /// A value only one side reads goes down to that side, and stays before the loop there.
    #[test]
    fn a_value_goes_down_to_its_readers_but_not_into_a_loop() {
        let mut s = Shader::new(false);
        let i32t = s.t.i32;
        let entry = s.entry;
        let [before, body, end] = [(); 3].map(|()| s.m.new_block());
        let a = s.op(entry, "flattenedThreadIdInGroup.i32", Attr::ReadNone, i32t, 96, &[]);
        let three = s.m.i32(3);
        let v = s.m.bin(entry, Bin::Mul, a, three);
        let some = s.m.cmp(entry, pred::EQ, a, three);
        s.m.terminate(entry, Term::CondBr(some, before, end));
        s.m.terminate(before, Term::Br(body));
        store(&mut s, body, a, v);
        s.m.terminate(body, Term::CondBr(some, body, end));
        s.m.terminate(end, Term::Ret);
        let effects = s.m.effects();
        let tree = s.m.dominator_tree();
        let loops = loops_of(&tree).expect("one loop");
        s.m.move_down(&effects, &tree, &loops);
        assert_eq!(sizes(&s.m, [entry, before, body, end]), [0, 1, 0, 0]);
    }
}
