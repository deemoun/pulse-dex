// SPDX-License-Identifier: GPL-3.0-only
//! Basic-block IR. Indices refer to source rows, so lowering never loses
//! the original Smali anchor. Exceptional successors see pre-write state.
use super::flow::Node::{self, *};
use std::{collections::HashMap, ops::Range};

pub(super) struct Block {
    pub rows: Range<usize>,
    pub exits: Vec<Edge>,
}
#[derive(Clone, Copy)]
pub(super) struct Edge {
    pub target: usize,
    pub exceptional: bool,
}
pub(super) struct Method {
    pub blocks: Vec<Block>,
    pub owner: Vec<usize>,
}
impl Method {
    pub fn lower(
        rows: &[(usize, Node)],
        labels: &HashMap<&str, usize>,
        budget: &mut usize,
        width: usize,
    ) -> Option<Self> {
        let n = rows.len();
        if n == 0 {
            return None;
        }
        let mut leaders = vec![false; n];
        leaders[0] = true;
        let mut edges = vec![Vec::new(); n];
        for (i, (_, node)) in rows.iter().enumerate() {
            let next = match node {
                Jump(t) | Branch { target: t, .. } => {
                    edges[i].push(Edge {
                        target: *labels.get(t.as_str())?,
                        exceptional: false,
                    });
                    !matches!(node, Jump(_))
                }
                Dispatch(s) => {
                    for line in s.lines() {
                        if let Some((_, dest)) = line.split_once(": goto ") {
                            edges[i].push(Edge {
                                target: *labels.get(dest.strip_suffix(';')?)?,
                                exceptional: false,
                            });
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
                    *budget = budget.checked_sub(b.checked_sub(a)? * width)?;
                    for e in edges.get_mut(a..b)? {
                        e.push(Edge {
                            target: h,
                            exceptional: true,
                        })
                    }
                    true
                }
                Code(s) => !(s == "return;" || s.starts_with("return ") || s.starts_with("throw ")),
                _ => true,
            };
            if next && i + 1 < n {
                edges[i].push(Edge {
                    target: i + 1,
                    exceptional: false,
                })
            }
        }
        for (i, exits) in edges.iter().enumerate() {
            if exits.len() == 1 && exits[0].target == i + 1 && !exits[0].exceptional {
                continue;
            }
            if i + 1 < n {
                leaders[i + 1] = true
            }
            for edge in exits {
                leaders[edge.target] = true
            }
        }
        let mut owner = vec![0; n];
        let mut blocks = vec![];
        let mut start = 0;
        for i in 0..n {
            owner[i] = blocks.len();
            if i + 1 == n || leaders[i + 1] {
                blocks.push(Block {
                    rows: start..i + 1,
                    exits: std::mem::take(&mut edges[i]),
                });
                start = i + 1;
            }
        }
        for b in &mut blocks {
            for e in &mut b.exits {
                e.target = owner[e.target]
            }
        }
        Some(Self { blocks, owner })
    }
}
