//! A test that AMD's compiler is reported to take the wrong side of on an RX 7000, taken out ([`crate::emit::radeon::folds_search`]).
//!
//! The program looks through some records if there are any, has -1 where it found none, and goes on only with one that was found. There it asks once more
//! whether there were any to look through. Whoever found one knows that: the second question has one answer.
//!
//! From the hurricane tree's `amd_branches.rs` (GPL-3.0-or-later), whose fault LeagueRaINi and VGLALALA found and whose form is hodenbaer's. The way round the
//! search stays: without it a handle made inside the search's loop could be shared with what comes behind it.

use super::*;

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

impl Module {
    /// `v == k` or `v != k`: `v`, and whether it is the first of the two.
    fn asks_for(&self, test: V, k: u32) -> Option<(V, bool)> {
        let V::Inst(i) = test else { return None };
        let Op::Cmp(op, a, b) = self.insts[i as usize].op else { return None };
        if !matches!(op, pred::EQ | pred::NE) {
            return None;
        }
        let k = Some((32, u64::from(k)));
        let other = match (self.int_k(a) == k, self.int_k(b) == k) {
            (true, _) => b,
            (_, true) => a,
            _ => return None,
        };
        Some((other, op == pred::EQ))
    }

    /// Gives the first such second question its answer, and says whether there was one.
    pub(crate) fn fold_search_again(&mut self) -> bool {
        if self.blocks.is_empty() {
            return false;
        }
        let tree = self.dominator_tree();
        let Some((again, known, t, f)) = tree.order.iter().find_map(|&join| self.search_again(&tree, join)) else { return false };
        let known = self.bool(known);
        self.blocks[again].term = Some(Term::CondBr(known, t, f));
        true
    }

    /// Where `join` is the block that asks whether a record was found: the block with the second question, its answer, and where it goes.
    fn search_again(&self, tree: &Tree, join: usize) -> Option<(usize, bool, usize, usize)> {
        let Some(Term::CondBr(test, yes, no)) = self.blocks[join].term else { return None };
        let (V::Inst(phi), equal) = self.asks_for(test, u32::MAX)? else { return None };
        let found = if equal { no } else { yes };
        if yes == no || found == 0 || tree.preds[found][..] != [join] || !self.blocks[join].phis.contains(&phi) {
            return None;
        }
        let Op::Phi(incoming) = &self.insts[phi as usize].op else { return None };
        let missing = |v: V| self.int_k(v) == Some((32, u64::from(u32::MAX)));
        let ways = &tree.preds[join];
        let whole = incoming.len() == ways.len()
            && incoming.iter().all(|(_, from)| ways.contains(from))
            && ways.iter().all(|way| incoming.iter().any(|(_, from)| from == way));
        if !whole || !incoming.iter().any(|&(v, _)| missing(v)) {
            return None;
        }
        // Every way in that may bring a record comes from behind the side of the first question where there were some.
        let mut arm = incoming.iter().filter(|&&(v, _)| !missing(v)).map(|&(_, from)| from).reduce(|a, b| common(tree, a, b))?;
        while arm != 0 {
            if let [first] = tree.preds[arm][..]
                && dominates(&tree.idom, first, join)
                && !dominates(&tree.idom, arm, join)
                && let Some(Term::CondBr(c, t, f)) = self.blocks[first].term
                && t != f
                && let Some((V::Inst(_), empty)) = self.asks_for(c, 0)
                && arm == (if empty { f } else { t })
            {
                let second = tree.order.iter().find_map(|&b| match self.blocks[b].term {
                    Some(Term::CondBr(test, t, f)) if test == c && t != f && dominates(&tree.idom, found, b) => Some((b, !empty, t, f)),
                    _ => None,
                });
                if second.is_some() {
                    return second;
                }
            }
            arm = tree.idom[arm];
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two searches of the program, cut down: none to look through leads round the search with -1, and behind "found" the same is asked again (`twice`; else
    /// something else is). The blocks: round the search, where they meet, found, nothing to do, work.
    fn searches(twice: bool) -> (Module, [usize; 5]) {
        let mut m = Module::default();
        let i32t = m.int(32);
        let ty = m.func_ty(i32t, vec![i32t, i32t]);
        m.ptr(ty);
        let thread = m.function("dx.op.threadId.i32", ty, Some(Attr::ReadNone), false);
        let [entry, round, search, join, body, idle, work, exit] = [(); 8].map(|_| m.new_block());
        let (op, zero, one, seven, none) = (m.i32(93), m.i32(0), m.i32(1), m.i32(7), m.i32(u32::MAX));
        let count = m.call(entry, thread, vec![op, zero]);
        let empty = m.cmp(entry, pred::EQ, count, zero);
        m.terminate(entry, Term::CondBr(empty, round, search));
        m.terminate(round, Term::Br(join));
        let found = m.bin(search, Bin::Add, count, one);
        m.terminate(search, Term::Br(join));
        let record = m.phi(join, i32t);
        m.set_phi(record, vec![(none, round), (found, search)]);
        let some = m.cmp(join, pred::NE, none, record);
        m.terminate(join, Term::CondBr(some, body, exit));
        let again = if twice { empty } else { m.cmp(body, pred::EQ, count, seven) };
        m.terminate(body, Term::CondBr(again, idle, work));
        m.terminate(idle, Term::Br(exit));
        m.terminate(work, Term::Br(exit));
        m.terminate(exit, Term::Ret);
        (m, [round, join, body, idle, work])
    }

    #[test]
    fn what_was_found_was_looked_for() {
        let (mut m, [round, join, body, idle, work]) = searches(true);
        assert!(m.fold_search_again());
        let Some(Term::CondBr(known, t, f)) = m.blocks[body].term else { panic!("a branch") };
        assert_eq!((m.int_k(known), t, f), (Some((1, 0)), idle, work), "there were some, so it goes to the work");
        assert!(matches!(m.blocks[round].term, Some(Term::Br(to)) if to == join), "the way round the search stays");
        assert!(!m.fold_search_again(), "there is no other");
    }

    #[test]
    fn another_question_stays() {
        let (mut m, _) = searches(false);
        assert!(!m.fold_search_again());
    }

    /// Where the way round the search may bring a record as well, finding one says nothing of the first question.
    #[test]
    fn a_record_from_elsewhere_keeps_the_question() {
        let (mut m, [round, join, ..]) = searches(true);
        let (extra, zero, one) = (m.new_block(), m.i32(0), m.i32(1));
        let phi = m.blocks[join].phis[0];
        let Op::Phi(incoming) = &mut m.insts[phi as usize].op else { panic!("a join") };
        incoming.push((one, extra));
        let gate = m.cmp(round, pred::EQ, zero, one);
        m.blocks[round].term = Some(Term::CondBr(gate, join, extra));
        m.terminate(extra, Term::Br(join));
        assert!(!m.fold_search_again());
    }
}
