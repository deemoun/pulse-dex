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
    lowering: Lowering,
    // Version visible before each instruction. None means unreachable.
    inputs: Vec<Option<Vec<Id>>>,
    slots: HashMap<String, usize>,
    kinds: Vec<Kind>,
    users: Vec<Vec<Id>>,
    returns: Vec<(usize, i32)>,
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
                let t = if raw.starts_with("move-object ")
                    || raw.starts_with("move-object/")
                    || raw.starts_with("move ")
                    || raw.starts_with("move/")
                    || raw.starts_with("move-wide")
                {
                    let src = regs.get(raw.split_once(',')?.1.trim());
                    copies.push((i, src.clone()));
                    let slot = g.slots.len();
                    g.slots.entry(src).or_insert(slot);
                    if raw.starts_with("move-object") {
                        Kind::Reference
                    } else {
                        Kind::Pending
                    }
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
    let mut budget = 1_048_576usize;
    let method = super::ir::Method::lower(rows, &labels, &mut budget, width)?;
    g.join(0, &entry);
    let mut queue = VecDeque::from([0usize]);
    let mut queued = vec![false; method.blocks.len()];
    while let Some(id) = queue.pop_front() {
        queued[id] = false;
        let block = &method.blocks[id];
        budget = budget.checked_sub(width * (block.rows.len() + block.exits.len()))?;
        let mut state = g.inputs[block.rows.start].clone()?;
        for i in block.rows.clone() {
            if i != block.rows.start {
                g.inputs[i] = Some(state.clone());
            }
            if let Some((slot, value)) = defs[i] {
                state[slot] = value
            }
        }
        for edge in &block.exits {
            let at = method.blocks[edge.target].rows.start;
            let next = if edge.exceptional {
                g.inputs[block.rows.end - 1].clone()?
            } else {
                state.clone()
            };
            if g.join(at, &next) && !queued[edge.target] {
                queue.push_back(edge.target);
                queued[edge.target] = true
            }
        }
    }
    for (i, src) in copies {
        if let Some(values) = &g.inputs[i] {
            g.users[values[g.slots[&src]]].push(defs[i]?.1)
        }
    }
    g.solve();
    if regs.readable {
        g.infer(regs, rows, &entry, &defs, &source);
    }
    if regs.readable && regs.integer_result {
        g.constants(rows, &defs, &source, &method);
    }
    Some(g)
}
pub(super) fn recover(rows: &mut [Row], regs: &Registers, ops: &[Line]) -> Lowering {
    if !rows.iter().any(|(_, n)| {
        matches!(n, Branch { .. } | Jump(_) | Dispatch(_))
            || matches!(n,Raw(s) if s.starts_with(".catch"))
    }) {
        return Lowering::default();
    }
    let Some(g) = analyze(rows, regs, ops) else {
        return Lowering::default();
    };
    for &(i, v) in &g.returns {
        if !regs.boolean || matches!(v, 0 | 1) {
            rows[i].1 = Code(format!("return {v};"));
        }
    }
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
    if regs.readable {
        propagate(rows, &g, ops);
        predicates(rows, &g)
    }
    g.lowering
}

// Values flow only through versioned moves and phi inputs. Unknown writes,
// parameters and disagreeing paths invalidate the fact for all consumers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fact {
    Bottom,
    Int(i32),
    Unknown,
}
impl Graph {
    fn constants(
        &mut self,
        rows: &[Row],
        defs: &[Option<(usize, Id)>],
        source: &HashMap<usize, &str>,
        method: &super::ir::Method,
    ) {
        let mut facts = vec![Fact::Unknown; self.kinds.len()];
        let mut origins = vec![None; facts.len()];
        for &id in self.phis.values() {
            facts[id] = Fact::Bottom
        }
        let mut any = false;
        for (i, def) in defs.iter().enumerate() {
            let Some((_, id)) = *def else { continue };
            origins[id] = Some(method.owner[i]);
            let Some(op) = source.get(&rows[i].0) else {
                continue;
            };
            if op.starts_with("move ") || op.starts_with("move/") {
                facts[id] = Fact::Bottom
            } else if (op.starts_with("const ")
                || op.starts_with("const/4 ")
                || op.starts_with("const/16 "))
                && let Code(s) = &rows[i].1
                && let Some((_, v)) = s.strip_suffix(';').and_then(|s| s.split_once(" = "))
                && let Ok(v) = v.parse::<i32>()
            {
                facts[id] = Fact::Int(v);
                any = true
            }
        }
        if !any {
            return;
        }
        let mut work: VecDeque<_> = (0..facts.len())
            .filter(|&i| facts[i] != Fact::Bottom)
            .collect();
        while let Some(id) = work.pop_front() {
            for &user in &self.users[id] {
                let next = match facts[user] {
                    Fact::Bottom => facts[id],
                    v if v == facts[id] => continue,
                    _ => Fact::Unknown,
                };
                if next != facts[user] {
                    facts[user] = next;
                    work.push_back(user)
                }
            }
        }
        for (i, (_, node)) in rows.iter().enumerate() {
            let Code(s) = node else { continue };
            let Some(key) = s.strip_prefix("return ").and_then(|v| v.strip_suffix(';')) else {
                continue;
            };
            let Some(&slot) = self.slots.get(key) else {
                continue;
            };
            let Some(input) = &self.inputs[i] else {
                continue;
            };
            let id = input[slot];
            if origins[id] != Some(method.owner[i])
                && let Fact::Int(v) = facts[id]
            {
                self.returns.push((i, v));
            }
        }
    }
}

// Inline a boolean producer only when this SSA version has no other
// consumers, including phi operands on either successor. Never move the
// evaluation across another instruction or into a different basic block.

// Index expressions by SSA identity, not by the spelling of the register.
// A phi has no defining expression here. Reaching it stops expansion.
fn trees(rows: &mut [Row], g: &Graph, ops: &[Line]) {
    use super::expr::Expr;
    let mut facts = HashMap::<Id, (Expr, usize)>::new();
    let mut budget = 65536usize;
    for i in 0..rows.len().saturating_sub(1) {
        let Code(s) = &rows[i].1 else { continue };
        let Some((dst, rhs)) = s.strip_suffix(';').and_then(|s| s.split_once(" = ")) else {
            continue;
        };
        let Some(&slot) = g.slots.get(dst) else {
            continue;
        };
        let (Some(before), Some(after)) = (&g.inputs[i], &g.inputs[i + 1]) else {
            continue;
        };
        let id = after[slot];
        if id == before[slot] || g.phis.contains_key(&(i + 1, slot)) || !super::simplify::local(dst)
        {
            continue;
        }
        let Ok(k) = ops.binary_search_by_key(&rows[i].0, |x| x.0) else {
            continue;
        };
        let op = ops[k].1.split_whitespace().next().unwrap_or("");
        if !super::expr::pure(op) || op.starts_with("move-object") {
            continue;
        }
        let mut consumed = vec![];
        let mut leaf = |word: &str| -> Option<Expr> {
            let Some(&r) = g.slots.get(word) else {
                return super::expr::number(word).map(Expr::Int);
            };
            let v = before[r];
            if let Some((tree, start)) = facts.get(&v)
                && budget >= rows.len()
                && g.users[v].is_empty()
            {
                budget -= rows.len();
                let origin = g.inputs[*start].as_ref()?;
                if tree.stable(&|name| {
                    g.slots
                        .get(name)
                        .is_some_and(|&idx| origin[idx] == before[idx])
                }) && !rows.iter().enumerate().any(|(j, (_, n))| {
                    j != i
                        && g.inputs[j].as_ref().is_some_and(|s| s[r] == v)
                        && super::simplify::references(n, word)
                }) {
                    consumed.push(*start);
                    return Some(tree.clone());
                }
            }
            Some(Expr::Name(word.into()))
        };
        let tree = if op.starts_with("const") || op.starts_with("move") {
            leaf(rhs)
        } else if let Some((left, rest)) = rhs.split_once(' ')
            && let Some((operator, right)) = rest.split_once(' ')
            && matches!(
                operator,
                "+" | "-" | "*" | "<<" | ">>" | ">>>" | "&" | "|" | "^"
            )
        {
            leaf(left)
                .zip(leaf(right))
                .map(|(x, y)| Expr::Binary(operator.into(), Box::new(x), Box::new(y)))
        } else {
            None
        };
        let Some(tree) = tree else { continue };
        if tree.safe_cost() > 14 || tree.mentions(dst) {
            continue;
        }
        if !consumed.is_empty() {
            let formatted = format!("{dst} = {};", tree.print());
            if formatted.len() > 148 {
                continue;
            }
            for j in consumed {
                rows[j].1 = Skip
            }
            rows[i].1 = Code(formatted);
        }
        facts.insert(id, (tree, i));
    }
}
// A single-use expression may cross a diamond only when every operand
// still denotes the same SSA version. Never move a throwing operation.
fn propagate(rows: &mut [Row], g: &Graph, ops: &[Line]) {
    if rows.iter().any(|(_, n)| matches!(n, Raw(_) | Dispatch(_)))
        || ops
            .iter()
            .any(|(_, s)| s.contains("wide") || s.contains("-long") || s.contains("-double"))
    {
        return;
    }
    trees(rows, g, ops);
    let mut budget = 65536usize;
    for i in (0..rows.len().saturating_sub(1)).rev() {
        let Code(def) = &rows[i].1 else { continue };
        let Some((dst, rhs)) = def.strip_suffix(';').and_then(|s| s.split_once(" = ")) else {
            continue;
        };
        if !super::simplify::local(dst) || rhs.len() > 100 || super::simplify::mentions(rhs, dst) {
            continue;
        }
        let Ok(k) = ops.binary_search_by_key(&rows[i].0, |p| p.0) else {
            continue;
        };
        let op = ops[k].1.split_whitespace().next().unwrap_or("");
        if !super::expr::pure(op)
            || op.starts_with("const")
            || rhs.contains(['.', '[', '"', '/', '%', '\''])
        {
            continue;
        }
        let (Some(before), Some(after), Some(&slot)) =
            (&g.inputs[i], &g.inputs[i + 1], g.slots.get(dst))
        else {
            continue;
        };
        let id = after[slot];
        if before[slot] == id || !g.users[id].is_empty() || g.phis.contains_key(&(i + 1, slot)) {
            continue;
        }
        if budget < rows.len() {
            break;
        }
        budget -= rows.len();
        let mut uses = rows.iter().enumerate().filter(|(j, (_, n))| {
            *j != i
                && g.inputs[*j].as_ref().is_some_and(|v| v[slot] == id)
                && super::simplify::references(n, dst)
        });
        let Some((j, _)) = uses.next() else { continue };
        if j <= i || uses.next().is_some() {
            continue;
        }
        let inputs = g.inputs[j].as_ref().unwrap();
        if !rhs
            .split(|c: char| !c.is_alphanumeric() && c != '_' && c != '$')
            .filter(|s| !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()))
            .all(|w| g.slots.get(w).is_some_and(|&r| before[r] == inputs[r]))
        {
            continue;
        }
        let value = if op.starts_with("move") && !rhs.contains(' ') {
            rhs.to_owned()
        } else {
            format!("({rhs})")
        };
        let aliases = std::collections::BTreeMap::from([(dst.to_owned(), value)]);
        let replacement = match &rows[j].1 {
            Branch {
                test,
                inverse,
                target,
            } => {
                let a = super::values::rename(test, &aliases);
                let b = super::values::rename(inverse, &aliases);
                if a == *test || b == *inverse {
                    continue;
                }
                Branch {
                    test: a,
                    inverse: b,
                    target: target.clone(),
                }
            }
            Code(s)
                if s.ends_with(&format!("({dst});"))
                    && ops
                        .binary_search_by_key(&rows[j].0, |p| p.0)
                        .is_ok_and(|idx| {
                            let call = ops[idx].1;
                            call.starts_with("invoke-")
                                && call.contains("(I)")
                                && !call.contains("-><init>")
                                && !call.contains("StringBuilder;")
                        }) =>
            {
                let Some(prefix) = s.strip_suffix(&format!("({dst});")) else {
                    continue;
                };
                if super::simplify::mentions(prefix, dst)
                    || prefix.contains(['"', '(', '['])
                    || prefix.contains(" = ")
                        && !prefix
                            .split_once(" = ")
                            .is_some_and(|(lhs, _)| super::simplify::local(lhs))
                {
                    continue;
                }
                Code(format!("{prefix}({rhs});"))
            }
            Code(s) if s == &format!("return {dst};") => Code(format!("return {rhs};")),
            _ => continue,
        };
        rows[j].1 = replacement;
        rows[i].1 = Skip;
    }
}
fn predicates(rows: &mut [Row], g: &Graph) {
    if rows.iter().any(|(_, n)| matches!(n, Raw(_) | Dispatch(_))) {
        return;
    }
    let mut budget = 32768usize;
    for i in 1..rows.len() {
        let (Code(def), Branch { test, inverse, .. }) = (&rows[i - 1].1, &rows[i].1) else {
            continue;
        };
        let Some((key, rhs)) = def.strip_suffix(';').and_then(|s| s.split_once(" = ")) else {
            continue;
        };
        if !super::simplify::local(key)
            || rhs.len() > 180
            || rhs.contains(".hasNext(")
            || !rhs.ends_with(')')
            || rhs.contains(" = ")
            || rhs.contains("/*")
            || g.read(i, key) != Some(Kind::Boolean)
        {
            continue;
        }
        let negated = test.strip_prefix('!') == Some(key);
        if !(negated && inverse == key || test == key && inverse.strip_prefix('!') == Some(key)) {
            continue;
        }
        let slot = g.slots[key];
        let id = g.inputs[i].as_ref().unwrap()[slot];
        if !g.users[id].is_empty() {
            continue;
        }
        if budget < rows.len() {
            break;
        }
        budget -= rows.len();
        if rows.iter().enumerate().any(|(j, (_, n))| {
            j != i
                && g.inputs[j].as_ref().is_some_and(|s| s[slot] == id)
                && super::simplify::references(n, key)
        }) {
            continue;
        }
        let yes = rhs.to_owned();
        let no = format!("!{rhs}");
        let Branch { test, inverse, .. } = &mut rows[i].1 else {
            unreachable!()
        };
        (*test, *inverse) = if negated { (no, yes) } else { (yes, no) };
        rows[i - 1].1 = Skip;
    }
}

// Exact descriptor lattice. A disagreement is sticky, including a path
// carrying an untyped value. Pending backedges take part in the fixed point.
#[derive(Clone, PartialEq)]
enum Exact {
    Pending,
    Known(String),
    Conflict,
}
#[derive(Default)]
pub(super) struct Lowering {
    pub hints: std::collections::BTreeMap<usize, String>,
    joined: std::collections::BTreeMap<String, String>,
}
impl Graph {
    fn infer(
        &mut self,
        regs: &Registers,
        rows: &[Row],
        entry: &[Id],
        defs: &[Option<(usize, Id)>],
        source: &HashMap<usize, &str>,
    ) {
        if self.phis.is_empty() {
            return;
        }
        let mut types = vec![Exact::Conflict; self.kinds.len()];
        for &phi in self.phis.values() {
            types[phi] = Exact::Pending
        }
        for (name, slot) in &self.slots {
            if let Some(t) = regs.types.get(name) {
                types[entry[*slot]] = Exact::Known(t.clone())
            }
        }
        for (i, def) in defs.iter().enumerate() {
            let Some((_, id)) = *def else { continue };
            let Some(raw) = source.get(&rows[i].0) else {
                continue;
            };
            let op = raw
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .split('/')
                .next()
                .unwrap_or_default();
            if matches!(op, "move" | "move-object" | "move-wide") {
                types[id] = Exact::Pending;
            } else if let Some(t) = inferred(raw) {
                types[id] = Exact::Known(t)
            }
        }
        let mut q: VecDeque<_> = (0..types.len())
            .filter(|&i| types[i] != Exact::Pending)
            .collect();
        while let Some(i) = q.pop_front() {
            for &j in &self.users[i] {
                if types[j] == Exact::Conflict || types[j] == types[i] {
                    continue;
                }
                types[j] = if types[j] == Exact::Pending {
                    types[i].clone()
                } else {
                    Exact::Conflict
                };
                q.push_back(j)
            }
        }
        let mut agreed = vec![Exact::Pending; self.slots.len()];
        for ((_, slot), &phi) in &self.phis {
            agree(&mut agreed[*slot], &types[phi]);
        }
        for (i, def) in defs.iter().enumerate() {
            let Some((slot, id)) = *def else { continue };
            if let Exact::Known(t) = &types[id]
                && source
                    .get(&rows[i].0)
                    .is_some_and(|op| op.starts_with("move"))
            {
                self.lowering.hints.insert(rows[i].0, t.clone());
            }
            if agreed[slot] != Exact::Pending {
                agree(&mut agreed[slot], &types[id]);
            }
        }
        for (name, &slot) in &self.slots {
            if let Exact::Known(t) = &agreed[slot]
                && super::simplify::local(name)
                && !regs.names.values().any(|n| n == name)
            {
                self.lowering.joined.insert(name.clone(), t.clone());
            }
        }
    }
}
fn agree(current: &mut Exact, incoming: &Exact) {
    if *current == Exact::Pending {
        *current = incoming.clone()
    } else if current != incoming {
        *current = Exact::Conflict
    }
}

impl Lowering {
    // The DEX destination is already shared by the phi predecessors.
    // Coalesce the copies into a single declaration outside the branch.
    pub fn finish(self, rows: &mut Vec<Row>, regs: &Registers) {
        if self.joined.is_empty()
            || rows.iter().any(|(_, n)| {
                matches!(
                    n,
                    Raw(_) | Handler(_) | Dispatch(_) | Jump(_) | Branch { .. } | Label(_)
                )
            })
        {
            return;
        }
        let mut aliases = std::collections::BTreeMap::new();
        let mut declarations = vec![];
        for (key, t) in self.joined.into_iter().take(24) {
            let mut writes = 0;
            let mut read = false;
            let mut valid = true;
            for (_, n) in rows.iter() {
                if !super::simplify::references(n, &key) {
                    continue;
                }
                if let Code(s) = n
                    && let Some((lhs, rhs)) = s.split_once(" = ")
                {
                    if lhs == key {
                        writes += 1;
                        read |= super::simplify::mentions(rhs, &key);
                        continue;
                    }
                    if lhs.ends_with(&format!(" {key}")) {
                        valid = false;
                        break;
                    }
                }
                if writes == 0 {
                    valid = false;
                    break;
                }
                read = true;
            }
            if writes < 2 || !valid || !read {
                continue;
            }
            let name = format!(
                "{}{}",
                match t.as_str() {
                    "boolean" => "flag",
                    "java.lang.String" => "text",
                    "int" => "number",
                    _ => "value",
                },
                &key[1..]
            );
            if regs.names.values().any(|v| v == &name)
                || rows
                    .iter()
                    .any(|(_, n)| super::simplify::references(n, &name))
            {
                continue;
            }
            declarations.push((rows[0].0, Code(format!("{t} {name};"))));
            aliases.insert(key, name);
        }
        if aliases.is_empty() {
            return;
        }
        for (_, n) in rows.iter_mut() {
            if let Code(s) | Open(s) | Close(s) = n {
                *s = super::values::rename(s, &aliases)
            }
        }
        rows.splice(0..0, declarations);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ssa_tree_folds_constants_across_a_join() {
        let regs = Registers {
            readable: true,
            ..Default::default()
        };
        let ops = [
            (1, "const/4 v1, 1"),
            (4, "add-int/lit8 v0, v1, 2"),
            (5, "mul-int/lit8 v2, v0, 4"),
        ];
        let mut rows = vec![
            (1, Code("v1 = 1;".into())),
            (
                2,
                Branch {
                    test: "flag".into(),
                    inverse: "!flag".into(),
                    target: "join".into(),
                },
            ),
            (3, Code("T.work();".into())),
            (3, Label("join".into())),
            (4, Code("v0 = v1 + 2;".into())),
            (5, Code("v2 = v0 * 4;".into())),
            (6, Code("return v2;".into())),
        ];
        let g = analyze(&rows, &regs, &ops).unwrap();
        propagate(&mut rows, &g, &ops);
        assert!(matches!(&rows[6].1,Code(s) if s=="return 12;"));
        assert!(matches!(&rows[2].1,Code(s) if s=="T.work();"));
    }
    #[test]
    fn operand_versions_must_agree_across_both_paths() {
        let regs = Registers {
            readable: true,
            ..Default::default()
        };
        let ops = [
            (1, "sget v1, Ldemo/T;->input:I"),
            (2, "add-int/lit8 v0, v1, 2"),
            (4, "const/4 v1, 3"),
        ];
        for changed in [false, true] {
            let mut rows = vec![
                (1, Code("v1 = T.input;".into())),
                (2, Code("v0 = v1 + 2;".into())),
                (
                    3,
                    Branch {
                        test: "flag".into(),
                        inverse: "!flag".into(),
                        target: "join".into(),
                    },
                ),
                (
                    4,
                    Code(if changed { "v1 = 3;" } else { "T.work();" }.into()),
                ),
                (5, Label("join".into())),
                (6, Code("return v0;".into())),
            ];
            let g = analyze(&rows, &regs, &ops).unwrap();
            propagate(&mut rows, &g, &ops);
            assert_eq!(matches!(rows[1].1, Skip), !changed);
            assert_eq!(
                matches!(&rows[5].1,Code(s) if s=="return v1 + 2;"),
                !changed
            );
        }
    }
    #[test]
    fn phi_values_agree_or_become_unknown() {
        let regs = Registers {
            readable: true,
            integer_result: true,
            ..Default::default()
        };
        let ops = vec![(2, "const/4 v0, 3"), (5, "const/4 v0, 3")];
        let mut rows = vec![
            (
                1,
                Branch {
                    test: "flag".into(),
                    inverse: "!flag".into(),
                    target: "b".into(),
                },
            ),
            (2, Code("v0 = 3;".into())),
            (3, Jump("join".into())),
            (4, Label("b".into())),
            (5, Code("v0 = 3;".into())),
            (6, Label("join".into())),
            (7, Code("return v0;".into())),
        ];
        let g = analyze(&rows, &regs, &ops).unwrap();
        assert_eq!(g.returns, [(6, 3)]);
        rows[4].1 = Code("v0 = 4;".into());
        assert!(analyze(&rows, &regs, &ops).unwrap().returns.is_empty());
    }
    #[test]
    fn exception_observes_old_version() {
        let regs = Registers {
            readable: true,
            integer_result: true,
            ..Default::default()
        };
        let ops = vec![
            (1, "const/4 v0, 2"),
            (3, "invoke-static {}, Ldemo/T;->work()I"),
        ];
        let rows = vec![
            (1, Code("v0 = 2;".into())),
            (2, Label("a".into())),
            (3, Code("v0 = T.work();".into())),
            (4, Label("b".into())),
            (5, Code("return v0;".into())),
            (6, Label("handler".into())),
            (7, Code("return v0;".into())),
            (8, Raw(".catchall { :a .. :b } :handler".into())),
        ];
        assert_eq!(analyze(&rows, &regs, &ops).unwrap().returns, [(6, 2)]);
    }
}
