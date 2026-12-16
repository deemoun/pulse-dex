// SPDX-License-Identifier: GPL-3.0-only
use crate::{Error, Result};
use std::{collections::VecDeque, ops::Range};

struct Edit {
    start: usize,
    removed: String,
    inserted: String,
}
impl Edit {
    fn size(&self) -> usize {
        self.removed.len() + self.inserted.len() + std::mem::size_of::<Self>()
    }
}

/// Single-document text history. Offsets are UTF-8 byte boundaries. Changes
/// stay in memory until the application explicitly saves the text.
pub struct SmaliBuffer {
    text: String,
    history: VecDeque<Edit>,
    position: usize,
    saved: Option<usize>,
    bytes: usize,
    limit: usize,
}
impl SmaliBuffer {
    /// The limit covers retained edits and their text, excluding the current document.
    pub fn new(text: String, history_bytes: usize) -> Self {
        Self {
            text,
            history: VecDeque::new(),
            position: 0,
            saved: Some(0),
            bytes: 0,
            limit: history_bytes,
        }
    }
    /// Latest editor contents.
    pub fn text(&self) -> &str {
        &self.text
    }
    /// Remember the current revision after a successful save.
    pub fn mark_saved(&mut self) {
        self.saved = Some(self.position);
    }
    /// Whether the history cursor differs from the last saved revision.
    pub fn is_dirty(&self) -> bool {
        self.saved != Some(self.position)
    }
    /// Replace a range as one undo step. A change larger than the history
    /// budget still applies and clears history. Invalid ranges leave it intact.
    pub fn replace(&mut self, range: Range<usize>, text: &str) -> Result<()> {
        let old = self
            .text
            .get(range.clone())
            .ok_or(Error::InvalidInput("Invalid UTF-8 edit range"))?;
        if old == text {
            return Ok(());
        }
        let edit = Edit {
            start: range.start,
            removed: old.into(),
            inserted: text.into(),
        };
        self.text.replace_range(range, text);
        if self.saved.is_some_and(|p| p > self.position) {
            self.saved = None;
        }
        for dropped in self.history.drain(self.position..) {
            self.bytes -= dropped.size();
        }
        self.bytes += edit.size();
        self.history.push_back(edit);
        self.position += 1;
        while self.bytes > self.limit {
            self.bytes -= self.history.pop_front().unwrap().size();
            self.position -= 1;
            self.saved = self.saved.and_then(|p| p.checked_sub(1));
        }
        Ok(())
    }
    /// Undo one step and return the new selection, or None at the history boundary.
    pub fn undo(&mut self) -> Option<Range<usize>> {
        self.position = self.position.checked_sub(1)?;
        let e = &self.history[self.position];
        self.text
            .replace_range(e.start..e.start + e.inserted.len(), &e.removed);
        Some(e.start..e.start + e.removed.len())
    }
    /// Redo one step and return the new selection.
    pub fn redo(&mut self) -> Option<Range<usize>> {
        let e = self.history.get(self.position)?;
        self.text
            .replace_range(e.start..e.start + e.removed.len(), &e.inserted);
        self.position += 1;
        Some(e.start..e.start + e.inserted.len())
    }
}
