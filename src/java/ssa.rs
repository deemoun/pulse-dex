// SPDX-License-Identifier: GPL-3.0-only
//! Instruction-granularity SSA for the Java-like renderer. Each assignment
//! has one identity. A join gets a stable phi per differing register, even
//! when a loop backedge arrives after the first traversal.
use super::{
    Line, Registers,
    flow::Node::{self, *},
    simplify::inferred,
};
use std::collections::{HashMap, VecDeque};

type Row = (usize, Node);
type Id = usize;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Kind {
    Pending,
    Unknown,
    Reference,
    Boolean,
    Number,
}
fn kind(t: &str) -> Kind {
    match t {
        "boolean" => Kind::Boolean,
        "int" | "float" | "double" | "short" | "byte" | "long" | "char" => Kind::Number,
        "void" => Kind::Unknown,
        _ => Kind::Reference,
    }
}
fn merge(a: Kind, b: Kind) -> Kind {
    if a == Kind::Pending {
        b
    } else if b == Kind::Pending || a == b {
        a
    } else {
        Kind::Unknown
    }
}
#[derive(Default)]
struct Graph {
    // Version visible before each instruction. None means unreachable.
    inputs: Vec<Option<Vec<Id>>>,
    slots: HashMap<String, usize>,
    kinds: Vec<Kind>,
    users: Vec<Vec<Id>>,
    phis: HashMap<(usize, usize), Id>,
}
impl Graph {
    fn version(&mut self, t: Kind) -> Id {
        self.kinds.push(t);
        self.users.push(vec![]);
        self.kinds.len() - 1
    }
    fn join(&mut self, at: usize, values: &[Id]) -> bool {
        if self.inputs[at].is_none() {
            self.inputs[at] = Some(values.to_vec());
            return true;
        }
        let mut changed = false;
        for (slot, &incoming) in values.iter().enumerate() {
            let current = self.inputs[at].as_ref().unwrap()[slot];
            if current == incoming {
                continue;
            }
            let phi = if let Some(id) = self.phis.get(&(at, slot)) {
                *id
            } else {
                let id = self.version(Kind::Pending);
                self.phis.insert((at, slot), id);
                self.users[current].push(id);
                self.inputs[at].as_mut().unwrap()[slot] = id;
                changed = true;
                id
            };
            self.users[incoming].push(phi);
        }
        changed
    }
    fn solve(&mut self) {
        let mut work: VecDeque<_> = (0..self.kinds.len()).collect();
        while let Some(id) = work.pop_front() {
            for &user in &self.users[id] {
                let t = merge(self.kinds[user], self.kinds[id]);
                if t != self.kinds[user] {
                    self.kinds[user] = t;
                    work.push_back(user)
                }
            }
        }
    }
    fn read(&self, i: usize, name: &str) -> Option<Kind> {
        let slot = *self.slots.get(name)?;
        Some(self.kinds[self.inputs[i].as_ref()?[slot]])
    }
}
fn variable(name: &str, regs: &Registers) -> bool {
    name.strip_prefix('v')
        .is_some_and(|n| n.parse::<u16>().is_ok())
        || regs.names.values().any(|n| n == name)
}
fn analyze(rows: &[Row], regs: &Registers, ops: &[Line]) -> Option<Graph> {
    let n = rows.len();
    if n == 0 || n > 4096 {
        return None;
    }
    let mut g = Graph {
        inputs: vec![None; n],
        ..Graph::default()
    };
    let mut labels = HashMap::new();
    let mut defs = vec![None; n];
    let mut copies = Vec::new();
    let source: HashMap<_, _> = ops.iter().copied().collect();
    for (i, (line, node)) in rows.iter().enumerate() {
        match node {
            Label(l) => {
                if labels.insert(l.as_str(), i).is_some() {
                    return None;
                }
            }
            Code(s) => {
                let mut tokens = s.split_whitespace();
                let dst = tokens.next()?;
                let op = tokens.next().unwrap_or("");
                if !matches!(
                    op,
                    "=" | "+="
                        | "-="
                        | "*="
                        | "/="
                        | "%="
                        | "&="
                        | "|="
                        | "^="
                        | "<<="
                        | ">>="
                        | ">>>="
                ) || !variable(dst, regs)
                {
                    continue;
                }
                let raw = *source.get(line)?;
                let t = if raw.starts_with("move-object ") || raw.starts_with("move-object/") {
                    Kind::Reference
                } else if raw.starts_with("move ")
                    || raw.starts_with("move/")
                    || raw.starts_with("move-wide")
                {
                    let src = regs.get(raw.split_once(',')?.1.trim());
                    copies.push((i, src.clone()));
                    let slot = g.slots.len();
                    g.slots.entry(src).or_insert(slot);
                    Kind::Pending
                } else if raw.starts_with("aget-object") {
                    Kind::Reference
                } else if raw.starts_with("aget-boolean") {
                    Kind::Boolean
                } else {
                    inferred(raw).as_deref().map_or(Kind::Unknown, kind)
                };
                let slot = g.slots.len();
                let slot = *g.slots.entry(dst.into()).or_insert(slot);
                defs[i] = Some((slot, g.version(t)));
            }
            Raw(s) if s.starts_with("move-exception ") => {
                let dst = regs.get(s.strip_prefix("move-exception ")?);
                let slot = g.slots.len();
                let slot = *g.slots.entry(dst).or_insert(slot);
                defs[i] = Some((slot, g.version(Kind::Reference)));
            }
            Raw(s) if !s.starts_with(".catch") && !s.starts_with("monitor-") => return None,
            _ => {}
        }
    }
    for name in regs.types.keys().chain(regs.names.get("p0")) {
        let slot = g.slots.len();
        g.slots.entry(name.clone()).or_insert(slot);
    }
    let width = g.slots.len();
    if width == 0 || width * n > 262144 {
        return None;
    }
    let mut entry = vec![0; width];
    for (name, slot) in g.slots.clone() {
        let t = regs.types.get(&name).map_or_else(
            || {
                if name == "self" || name == "this" {
                    Kind::Reference
                } else {
                    Kind::Unknown
                }
            },
            |t| kind(t),
        );
        entry[slot] = g.version(t);
    }
    let mut edges = vec![Vec::new(); n];
    let mut budget = 1_048_576usize;
    for (i, (_, node)) in rows.iter().enumerate() {
        let next = match node {
            Jump(t) | Branch { target: t, .. } => {
                edges[i].push((*labels.get(t.as_str())?, false));
                !matches!(node, Jump(_))
            }
            Dispatch(s) => {
                for line in s.lines() {
                    if let Some((_, dest)) = line.split_once(": goto ") {
                        edges[i].push((*labels.get(dest.strip_suffix(';')?)?, false));
                    }
                }
                true
            }
            Raw(s) if s.starts_with(".catch") => {
                let (_, rest) = s.split_once('{')?;
                let (range, target) = rest.split_once('}')?;
                let (a, b) = range.split_once("..")?;
                let lookup = |s: &str| labels.get(s.trim().strip_prefix(':')?).copied();
                let (a, b, h) = (lookup(a)?, lookup(b)?, lookup(target)?);
                budget = budget.checked_sub(b.checked_sub(a)? * width)?;
                for e in edges.get_mut(a..b)? {
                    e.push((h, true))
                }
                true
            }
            Code(s) => !(s == "return;" || s.starts_with("return ") || s.starts_with("throw ")),
            _ => true,
        };
        if next && i + 1 < n {
            edges[i].push((i + 1, false))
        }
    }
    g.join(0, &entry);
    let mut queue = VecDeque::from([0]);
    while let Some(i) = queue.pop_front() {
        budget = budget.checked_sub(width * edges[i].len())?;
        let before = g.inputs[i].clone()?;
        let mut after = before.clone();
        if let Some((slot, id)) = defs[i] {
            after[slot] = id
        }
        for &(to, exceptional) in &edges[i] {
            if g.join(to, if exceptional { &before } else { &after }) {
                queue.push_back(to)
            }
        }
    }
    for (i, src) in copies {
        if let Some(values) = &g.inputs[i] {
            g.users[values[g.slots[&src]]].push(defs[i]?.1)
        }
    }
    g.solve();
    Some(g)
}
pub(super) fn recover(rows: &mut [Row], regs: &Registers, ops: &[Line]) {
    if !rows.iter().any(|(_, n)| matches!(n, Branch { .. })) {
        return;
    }
    let Some(g) = analyze(rows, regs, ops) else {
        return;
    };
    for (i, (_, node)) in rows.iter_mut().enumerate() {
        let Branch { test, inverse, .. } = node else {
            continue;
        };
        let Some((name, op)) = test
            .rsplit_once(' ')
            .filter(|(_, rhs)| *rhs == "0")
            .and_then(|(s, _)| s.split_once(' '))
        else {
            continue;
        };
        if !matches!(op, "==" | "!=") {
            continue;
        }
        match g.read(i, name) {
            Some(Kind::Reference) => {
                *inverse = format!("{name} {} null", if op == "==" { "!=" } else { "==" });
                *test = format!("{name} {op} null");
            }
            Some(Kind::Boolean) => {
                let (yes, no) = (name.to_owned(), format!("!{name}"));
                (*test, *inverse) = if op == "==" { (no, yes) } else { (yes, no) };
            }
            _ => {}
        }
    }
}
