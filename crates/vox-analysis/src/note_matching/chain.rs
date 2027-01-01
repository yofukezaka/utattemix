//! 候補から、順番を変えない組み合わせのうち最も良いものを選ぶ。
//!
//! 最も良いのは、得の合計が大きい、組の数が多い、始まりの差の合計が小さい、自分の音符の早いほうを
//! 結ぶ、お手本の音符の早いほうを結ぶ、の順に決まる組み合わせ。 費用の合計の最小は、得の合計の最大と
//! 同じである。 この順は、後ろに同じ組を足しても変わらないので、末尾の組ごとに最も良い鎖だけを残せる。

use std::cmp::Ordering;

use super::candidates::Candidate;

/// 鎖の節。 番号は、末尾の組の候補の番号と同じ。
struct Node {
    parent: Option<usize>,
    gain: i64,
    groups: usize,
    start_difference_ns: i64,
}

struct Chains<'a> {
    candidates: &'a [Candidate],
    nodes: Vec<Node>,
}

impl Chains<'_> {
    /// `Greater` なら、`a` を末尾とする鎖のほうが良い。
    fn compare(&self, a: usize, b: usize) -> Ordering {
        let (left, right) = (&self.nodes[a], &self.nodes[b]);
        left.gain
            .cmp(&right.gain)
            .then(left.groups.cmp(&right.groups))
            .then(right.start_difference_ns.cmp(&left.start_difference_ns))
            .then_with(|| self.compare_tails(a, b))
    }

    /// 組の数が同じ 2 つの鎖を、共通の節より後の組で比べる。
    fn compare_tails(&self, a: usize, b: usize) -> Ordering {
        let mut left = Vec::new();
        let mut right = Vec::new();
        let (mut x, mut y) = (Some(a), Some(b));
        while x != y {
            let (Some(i), Some(j)) = (x, y) else { break };
            left.push(&self.candidates[i]);
            right.push(&self.candidates[j]);
            x = self.nodes[i].parent;
            y = self.nodes[j].parent;
        }
        left.reverse();
        right.reverse();
        let own = |tail: &[&Candidate], other: &[&Candidate]| {
            earlier_first(
                tail.iter().flat_map(|c| c.own.indices()),
                other.iter().flat_map(|c| c.own.indices()),
            )
        };
        let reference = |tail: &[&Candidate], other: &[&Candidate]| {
            earlier_first(
                tail.iter().flat_map(|c| c.reference.indices()),
                other.iter().flat_map(|c| c.reference.indices()),
            )
        };
        own(&left, &right)
            .then_with(|| reference(&left, &right))
            .then_with(|| {
                // 同じ音符を違う分け方で組にしたときは、最初に違う組の音符が少ないほう。
                let lengths = |c: &&Candidate| (c.own.len, c.reference.len);
                right.iter().map(lengths).cmp(left.iter().map(lengths))
            })
    }

    /// 2 つのうち良いほう。
    fn better(&self, current: Option<usize>, node: usize) -> usize {
        match current {
            Some(current) if self.compare(current, node).is_ge() => current,
            _ => node,
        }
    }
}

/// 番号の列を前から比べる。 最初に違う番号が小さいほう、片方が尽きたら続くほうが `Greater`。
fn earlier_first(
    mut a: impl Iterator<Item = usize>,
    mut b: impl Iterator<Item = usize>,
) -> Ordering {
    loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => {}
            (Some(x), Some(y)) => return y.cmp(&x),
            (x, y) => return x.is_some().cmp(&y.is_some()),
        }
    }
}

/// 最も良い組み合わせを、前から順に返す。
///
/// `candidates` は自分の音符の最初の番号の順に並んでいること。 番号は own_len と reference_len より
/// 小さいこと。
pub(super) fn best_chain(
    candidates: &[Candidate],
    own_len: usize,
    reference_len: usize,
) -> Vec<Candidate> {
    let mut chains = Chains {
        candidates,
        nodes: Vec::with_capacity(candidates.len()),
    };
    // tree は「お手本の番号がここより前で終わる、いちばん良い鎖」を引く Fenwick tree。
    let mut tree: Vec<Option<usize>> = vec![None; reference_len + 1];
    // 自分の音符の終わりの番号ごとの、まだ tree に入れていない節。
    let mut waiting: Vec<Vec<usize>> = vec![Vec::new(); own_len + 1];
    let mut inserted_end = 0;

    for (index, candidate) in candidates.iter().enumerate() {
        while inserted_end <= candidate.own.start {
            for &node in &waiting[inserted_end] {
                let mut position = candidates[node].reference.end();
                while position <= reference_len {
                    tree[position] = Some(chains.better(tree[position], node));
                    position += position.isolate_lowest_one();
                }
            }
            inserted_end += 1;
        }

        let mut parent = None;
        let mut position = candidate.reference.start;
        while position > 0 {
            if let Some(node) = tree[position] {
                parent = Some(chains.better(parent, node));
            }
            position &= position - 1;
        }

        let (gain, groups, start_difference_ns) = parent.map_or((0, 0, 0), |parent| {
            let node = &chains.nodes[parent];
            (node.gain, node.groups, node.start_difference_ns)
        });
        chains.nodes.push(Node {
            parent,
            gain: gain + candidate.gain,
            groups: groups + 1,
            start_difference_ns: start_difference_ns + candidate.start_difference_ns,
        });
        waiting[candidate.own.end()].push(index);
    }

    let mut next = (0..chains.nodes.len()).max_by(|&a, &b| chains.compare(a, b));
    let mut best = Vec::new();
    while let Some(index) = next {
        best.push(candidates[index]);
        next = chains.nodes[index].parent;
    }
    best.reverse();
    best
}
