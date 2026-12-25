// Rust 2021 | crates/core/src/editor.rs | undo/redo history and layout-aware editing on top of Document | all targets
use std::collections::BTreeSet;
use std::fmt;

use crate::command::{Command, PropChange, Subtree};
use crate::document::Document;
use crate::error::ModelError;
use crate::geometry::{Rect, EPS};
use crate::layout::{self, TextMeasurer};
use crate::node::{Node, NodeId, SizeMode};
use crate::validate::MAX_NAME_LEN;

pub const MAX_HISTORY: usize = 200;
/// Reflow is repeated until stable (wrapped text needs the final width); this bounds the loop.
const MAX_REFLOW_PASSES: usize = 4;
/// Gap left between a screen and its duplicate on the canvas, in design pixels.
const SCREEN_GAP: f32 = 80.0;

struct Entry {
    undo: Command,
    redo: Command,
}

/// History entries are `Batch`es; merging them keeps one level of batching like a normal edit.
fn flatten_into(out: &mut Vec<Command>, command: Command) {
    match command {
        Command::Batch(items) => out.extend(items),
        other => out.push(other),
    }
}

/// Owns a `Document` and records every edit as one undo step. After each edit the affected screens
/// are re-laid out, and those layout changes belong to the same undo step.
pub struct Editor {
    doc: Document,
    undo_stack: Vec<Entry>,
    redo_stack: Vec<Entry>,
    measurer: Option<Box<dyn TextMeasurer>>,
    /// Length of the undo stack when `begin_transaction` was called.
    transaction_start: Option<usize>,
}

impl fmt::Debug for Editor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Editor")
            .field("nodes", &self.doc.node_count())
            .field("undo_steps", &self.undo_stack.len())
            .field("redo_steps", &self.redo_stack.len())
            .finish()
    }
}

impl Editor {
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            measurer: None,
            transaction_start: None,
        }
    }

    pub fn document(&self) -> &Document {
        &self.doc
    }

    pub fn into_document(self) -> Document {
        self.doc
    }

    /// Without a measurer, text with `Hug` sizing keeps its stored size.
    pub fn set_text_measurer(&mut self, measurer: Option<Box<dyn TextMeasurer>>) {
        self.measurer = measurer;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Applies `command`, re-lays out the affected screens and records one undo step.
    /// On error the document and the history are unchanged.
    pub fn exec(&mut self, command: Command) -> Result<(), ModelError> {
        let targets = self.collect_targets(&command);
        let mut roots = self.roots_for(&targets);
        let inverse = self.doc.apply(&command)?;
        roots.extend(self.roots_for(&targets));

        let mut forward = vec![command];
        let mut backward = vec![inverse];
        if let Err(error) = self.reflow_roots(&roots, &mut forward, &mut backward) {
            backward.reverse();
            for inverse in backward {
                let restored = self.doc.apply(&inverse);
                debug_assert!(restored.is_ok(), "inverse commands must not fail");
            }
            return Err(error);
        }

        backward.reverse();
        self.redo_stack.clear();
        self.undo_stack.push(Entry {
            undo: Command::Batch(backward),
            redo: Command::Batch(forward),
        });
        if self.transaction_start.is_none() {
            self.trim_history();
        }
        Ok(())
    }

    fn trim_history(&mut self) {
        while self.undo_stack.len() > MAX_HISTORY {
            self.undo_stack.remove(0);
        }
    }

    pub fn in_transaction(&self) -> bool {
        self.transaction_start.is_some()
    }

    /// Everything executed until `commit_transaction` becomes one undo step (a drag is one step, not
    /// one per finger movement). History is not trimmed while a transaction is open. Calling it
    /// again while one is open does nothing.
    pub fn begin_transaction(&mut self) {
        if self.transaction_start.is_none() {
            self.transaction_start = Some(self.undo_stack.len());
        }
    }

    /// Joins the edits since `begin_transaction` into one undo step (none if there were none).
    pub fn commit_transaction(&mut self) {
        let Some(start) = self.transaction_start.take() else {
            return;
        };
        let start = start.min(self.undo_stack.len());
        if self.undo_stack.len() - start >= 2 {
            let steps: Vec<Entry> = self.undo_stack.drain(start..).collect();
            let mut redo = Vec::new();
            let mut undo_parts = Vec::with_capacity(steps.len());
            for step in steps {
                flatten_into(&mut redo, step.redo);
                undo_parts.push(step.undo);
            }
            let mut undo = Vec::new();
            for part in undo_parts.into_iter().rev() {
                flatten_into(&mut undo, part);
            }
            self.undo_stack.push(Entry {
                undo: Command::Batch(undo),
                redo: Command::Batch(redo),
            });
        }
        self.trim_history();
    }

    /// Takes back every edit since `begin_transaction` and leaves no history behind. If an inverse
    /// fails (it should not) the transaction is closed and the remaining steps stay as normal history.
    pub fn rollback_transaction(&mut self) -> Result<(), ModelError> {
        let Some(start) = self.transaction_start.take() else {
            return Ok(());
        };
        while self.undo_stack.len() > start {
            let Some(entry) = self.undo_stack.pop() else {
                break;
            };
            if let Err(error) = self.doc.apply(&entry.undo) {
                self.undo_stack.push(entry);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Returns `false` when there is nothing to undo (or a transaction is open).
    pub fn undo(&mut self) -> Result<bool, ModelError> {
        if self.transaction_start.is_some() {
            return Ok(false);
        }
        let Some(entry) = self.undo_stack.pop() else {
            return Ok(false);
        };
        if let Err(error) = self.doc.apply(&entry.undo) {
            self.undo_stack.push(entry);
            return Err(error);
        }
        self.redo_stack.push(entry);
        Ok(true)
    }

    /// Returns `false` when there is nothing to redo (or a transaction is open).
    pub fn redo(&mut self) -> Result<bool, ModelError> {
        if self.transaction_start.is_some() {
            return Ok(false);
        }
        let Some(entry) = self.redo_stack.pop() else {
            return Ok(false);
        };
        if let Err(error) = self.doc.apply(&entry.redo) {
            self.redo_stack.push(entry);
            return Err(error);
        }
        self.undo_stack.push(entry);
        Ok(true)
    }

    /// Adds a node at the end of `parent`'s children (or at the end of the screen list) unless `index` is given.
    pub fn add_node(
        &mut self,
        parent: Option<NodeId>,
        index: Option<usize>,
        mut node: Node,
    ) -> Result<NodeId, ModelError> {
        let index = match (index, parent) {
            (Some(i), _) => i,
            (None, Some(p)) => self
                .doc
                .node(p)
                .ok_or(ModelError::NoSuchNode(p))?
                .children
                .len(),
            (None, None) => self.doc.roots().len(),
        };
        let id = self.doc.alloc_id();
        node.id = id;
        node.parent = None;
        node.children.clear();
        self.exec(Command::Insert {
            parent,
            index,
            subtree: Subtree { nodes: vec![node] },
        })?;
        Ok(id)
    }

    pub fn remove_node(&mut self, id: NodeId) -> Result<(), ModelError> {
        self.exec(Command::Remove { id })
    }

    pub fn set(&mut self, id: NodeId, change: PropChange) -> Result<(), ModelError> {
        self.exec(Command::Set { id, change })
    }

    /// `index` is the position in the new parent's list after the node has been taken out.
    pub fn move_node(
        &mut self,
        id: NodeId,
        new_parent: Option<NodeId>,
        index: usize,
    ) -> Result<(), ModelError> {
        self.exec(Command::Reparent {
            id,
            new_parent,
            index,
        })
    }

    /// Sets a new rectangle and lets the node's children follow their constraints or auto layout.
    /// An axis that was `Hug` or `Fill` and changes size becomes `Fixed`, like in Figma.
    /// (`set(id, PropChange::Rect(..))` is the raw variant that leaves the children alone.)
    pub fn resize_node(&mut self, id: NodeId, rect: Rect) -> Result<(), ModelError> {
        if !rect.is_valid() {
            return Err(ModelError::InvalidValue(
                "rectangle must be finite, within range and have non-negative size".into(),
            ));
        }
        let node = self.doc.node(id).ok_or(ModelError::NoSuchNode(id))?;
        let old = node.rect;
        let old_sizing = node.sizing;

        let mut sizing = old_sizing;
        if (rect.w - old.w).abs() > EPS && sizing.horizontal != SizeMode::Fixed {
            sizing.horizontal = SizeMode::Fixed;
        }
        if (rect.h - old.h).abs() > EPS && sizing.vertical != SizeMode::Fixed {
            sizing.vertical = SizeMode::Fixed;
        }

        let mut commands = Vec::new();
        if sizing != old_sizing {
            commands.push(Command::Set {
                id,
                change: PropChange::Sizing(sizing),
            });
        }
        commands.push(Command::Set {
            id,
            change: PropChange::Rect(rect),
        });
        for change in layout::plan_resize(&self.doc, id, rect.size(), self.measurer.as_deref()) {
            commands.push(Command::Set {
                id: change.id,
                change: PropChange::Rect(change.rect),
            });
        }
        self.exec(Command::Batch(commands))
    }

    /// Copies a node with all descendants right after the original. Screens are shifted to the right.
    pub fn duplicate_node(&mut self, id: NodeId) -> Result<NodeId, ModelError> {
        let parent = self.doc.node(id).ok_or(ModelError::NoSuchNode(id))?.parent;
        let siblings: &[NodeId] = match parent {
            Some(p) => self.doc.node(p).map_or(&[], |n| n.children.as_slice()),
            None => self.doc.roots(),
        };
        let index = siblings.iter().position(|s| *s == id).map_or(0, |i| i + 1);

        let mut subtree = self.doc.duplicate_subtree(id)?;
        let new_id = subtree.nodes[0].id;
        let copy = &mut subtree.nodes[0];
        let base: String = copy.name.chars().take(MAX_NAME_LEN - 5).collect();
        copy.name = format!("{base} copy");
        if parent.is_none() {
            copy.rect.x += copy.rect.w + SCREEN_GAP;
        }
        self.exec(Command::Insert {
            parent,
            index,
            subtree,
        })?;
        Ok(new_id)
    }

    /// Stores an image in the project (not part of undo history). Returns the stored file name.
    pub fn import_asset(&mut self, file_name: &str, bytes: Vec<u8>) -> Result<String, ModelError> {
        self.doc.import_asset(file_name, bytes)
    }

    pub fn set_roblox_asset_id(&mut self, name: &str, id: Option<u64>) -> Result<(), ModelError> {
        self.doc.set_roblox_asset_id(name, id)
    }

    pub fn set_project_name(&mut self, name: &str) {
        self.doc.set_name(name);
    }

    fn collect_targets(&self, command: &Command) -> Vec<NodeId> {
        let mut out = Vec::new();
        self.collect_targets_into(command, &mut out);
        out
    }

    fn collect_targets_into(&self, command: &Command, out: &mut Vec<NodeId>) {
        match command {
            Command::Insert {
                parent, subtree, ..
            } => {
                out.extend(*parent);
                out.extend(subtree.nodes.first().map(|n| n.id));
            }
            Command::Remove { id } => {
                out.push(*id);
                out.extend(self.doc.node(*id).and_then(|n| n.parent));
            }
            Command::Reparent { id, new_parent, .. } => {
                out.push(*id);
                out.extend(self.doc.node(*id).and_then(|n| n.parent));
                out.extend(*new_parent);
            }
            Command::Set { id, .. } => out.push(*id),
            Command::Batch(commands) => {
                for inner in commands {
                    self.collect_targets_into(inner, out);
                }
            }
        }
    }

    fn roots_for(&self, targets: &[NodeId]) -> BTreeSet<NodeId> {
        targets
            .iter()
            .filter_map(|id| self.doc.root_of(*id))
            .collect()
    }

    fn reflow_roots(
        &mut self,
        roots: &BTreeSet<NodeId>,
        forward: &mut Vec<Command>,
        backward: &mut Vec<Command>,
    ) -> Result<(), ModelError> {
        for &root in roots {
            for _ in 0..MAX_REFLOW_PASSES {
                let changes = layout::reflow(&self.doc, root, self.measurer.as_deref());
                if changes.is_empty() {
                    break;
                }
                for change in changes {
                    let command = Command::Set {
                        id: change.id,
                        change: PropChange::Rect(change.rect),
                    };
                    let inverse = self.doc.apply(&command)?;
                    forward.push(command);
                    backward.push(inverse);
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::node::{
        AutoLayout, Constraints, CrossAlign, Direction, HConstraint, MainAlign, Padding, Sizing,
        VConstraint,
    };

    fn plain_doc() -> (Editor, NodeId, NodeId) {
        let mut doc = Document::new("t");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0)),
            )
            .unwrap();
        let child = doc
            .add_node(
                Some(screen),
                None,
                Node::rectangle("C", Rect::new(70.0, 70.0, 20.0, 20.0))
                    .with_constraints(Constraints::new(HConstraint::Right, VConstraint::Bottom)),
            )
            .unwrap();
        (Editor::new(doc), screen, child)
    }

    #[test]
    fn resize_undo_redo_round_trip_is_exact() {
        let (mut ed, screen, child) = plain_doc();
        let before = ed.document().clone();
        ed.resize_node(screen, Rect::new(0.0, 0.0, 200.0, 150.0))
            .unwrap();
        assert_eq!(
            ed.document().node(child).unwrap().rect,
            Rect::new(170.0, 120.0, 20.0, 20.0)
        );
        let after = ed.document().clone();

        assert!(ed.undo().unwrap());
        assert_eq!(*ed.document(), before);
        assert!(ed.redo().unwrap());
        assert_eq!(*ed.document(), after);
        assert!(!ed.redo().unwrap());
    }

    #[test]
    fn a_new_edit_clears_the_redo_stack() {
        let (mut ed, screen, _child) = plain_doc();
        ed.set(screen, PropChange::Name("One".into())).unwrap();
        ed.undo().unwrap();
        assert!(ed.can_redo());
        ed.set(screen, PropChange::Name("Two".into())).unwrap();
        assert!(!ed.can_redo());
    }

    #[test]
    fn failed_edits_change_nothing() {
        let (mut ed, screen, _child) = plain_doc();
        let before = ed.document().clone();
        assert!(ed.set(screen, PropChange::Opacity(9.0)).is_err());
        assert!(ed.remove_node(NodeId(999)).is_err());
        assert!(ed
            .resize_node(screen, Rect::new(0.0, 0.0, f32::NAN, 1.0))
            .is_err());
        assert_eq!(*ed.document(), before);
        assert!(!ed.can_undo());
    }

    #[test]
    fn resizing_a_hug_axis_makes_it_fixed() {
        let mut doc = Document::new("t");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 100.0, 100.0))
                    .with_sizing(Sizing::new(SizeMode::Hug, SizeMode::Hug))
                    .with_auto_layout(AutoLayout::default()),
            )
            .unwrap();
        let mut ed = Editor::new(doc);
        ed.resize_node(screen, Rect::new(0.0, 0.0, 240.0, 100.0))
            .unwrap();
        let node = ed.document().node(screen).unwrap();
        assert_eq!(node.sizing, Sizing::new(SizeMode::Fixed, SizeMode::Hug));
        assert_eq!(node.rect.w, 240.0);
    }

    #[test]
    fn inserting_into_an_auto_layout_frame_positions_the_child_in_the_same_undo_step() {
        let mut doc = Document::new("t");
        let screen = doc
            .add_node(
                None,
                None,
                Node::frame("S", Rect::new(0.0, 0.0, 200.0, 200.0)).with_auto_layout(AutoLayout {
                    direction: Direction::Vertical,
                    spacing: 10.0,
                    padding: Padding::all(20.0),
                    main_align: MainAlign::Start,
                    cross_align: CrossAlign::Start,
                }),
            )
            .unwrap();
        let mut ed = Editor::new(doc);
        let before = ed.document().clone();

        let a = ed
            .add_node(
                Some(screen),
                None,
                Node::rectangle("A", Rect::new(0.0, 0.0, 50.0, 30.0)),
            )
            .unwrap();
        let b = ed
            .add_node(
                Some(screen),
                None,
                Node::rectangle("B", Rect::new(0.0, 0.0, 50.0, 30.0)),
            )
            .unwrap();
        assert_eq!(
            ed.document().node(a).unwrap().rect,
            Rect::new(20.0, 20.0, 50.0, 30.0)
        );
        assert_eq!(
            ed.document().node(b).unwrap().rect,
            Rect::new(20.0, 60.0, 50.0, 30.0)
        );

        ed.undo().unwrap();
        assert!(!ed.document().contains(b));
        ed.undo().unwrap();
        // ids are never reused, so only the id counter differs from the original document
        let (now, then) = (ed.document(), &before);
        assert_eq!(now.roots(), then.roots());
        assert_eq!(now.node(screen), then.node(screen));
        assert_eq!(now.node_count(), then.node_count());
        assert!(now.next_id_value() > then.next_id_value());
    }

    #[test]
    fn history_is_capped() {
        let (mut ed, screen, _child) = plain_doc();
        for i in 0..(MAX_HISTORY + 25) {
            ed.set(screen, PropChange::Name(format!("n{i}"))).unwrap();
        }
        let mut undone = 0;
        while ed.undo().unwrap() {
            undone += 1;
        }
        assert_eq!(undone, MAX_HISTORY);
    }

    #[test]
    fn duplicating_a_screen_offsets_it_and_undo_removes_the_copy() {
        let (mut ed, screen, _child) = plain_doc();
        let copy = ed.duplicate_node(screen).unwrap();
        let doc = ed.document();
        assert_eq!(doc.roots(), &[screen, copy]);
        let node = doc.node(copy).unwrap();
        assert_eq!(node.name, "S copy");
        assert_eq!(node.rect.x, 180.0);
        assert_eq!(node.children.len(), 1);
        assert_ne!(node.children[0], doc.node(screen).unwrap().children[0]);

        ed.undo().unwrap();
        assert_eq!(ed.document().roots(), &[screen]);
        assert_eq!(ed.document().node_count(), 2);
    }

    #[test]
    fn moving_a_node_between_frames_is_undoable() {
        let (mut ed, screen, child) = plain_doc();
        let other = ed
            .add_node(
                Some(screen),
                None,
                Node::frame("Other", Rect::new(0.0, 0.0, 50.0, 50.0)),
            )
            .unwrap();
        let before = ed.document().clone();
        ed.move_node(child, Some(other), 0).unwrap();
        assert_eq!(ed.document().node(child).unwrap().parent, Some(other));
        ed.undo().unwrap();
        assert_eq!(*ed.document(), before);
    }
}
