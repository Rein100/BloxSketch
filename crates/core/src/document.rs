// Rust 2021 | crates/core/src/document.rs | arena scene graph with validated mutations | all targets
use std::collections::{BTreeMap, BTreeSet};

use crate::assets::{is_valid_asset_name, suggest_asset_name, Asset, ImageFormat, MAX_ASSETS};
use crate::command::{Command, Subtree};
use crate::error::ModelError;
use crate::node::{Node, NodeId, NodeKind};
use crate::validate::check_node;

pub const MAX_NODES: usize = 50_000;
/// Deepest allowed nesting; top-level screens have depth 0.
pub const MAX_DEPTH: usize = 48;
const MAX_BATCH_NESTING: usize = 8;

/// The whole project: screens (top-level frames), their node trees and image assets.
///
/// Fields are private so every mutation goes through [`Document::apply`], which validates it.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    name: String,
    nodes: BTreeMap<NodeId, Node>,
    roots: Vec<NodeId>,
    next_id: u64,
    assets: BTreeMap<String, Asset>,
}

impl Document {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            nodes: BTreeMap::new(),
            roots: Vec::new(),
            next_id: 1,
            assets: BTreeMap::new(),
        }
    }

    /// Rebuilds a document from stored parts and validates every invariant.
    pub fn from_parts(
        name: String,
        next_id: u64,
        roots: Vec<NodeId>,
        nodes: Vec<Node>,
        assets: BTreeMap<String, Asset>,
    ) -> Result<Document, ModelError> {
        if nodes.len() > MAX_NODES {
            return Err(ModelError::LimitExceeded("node count"));
        }
        let mut map = BTreeMap::new();
        for node in nodes {
            let id = node.id;
            if map.insert(id, node).is_some() {
                return Err(ModelError::DuplicateId(id));
            }
        }
        let doc = Document {
            name,
            nodes: map,
            roots,
            next_id,
            assets,
        };
        doc.validate()?;
        Ok(doc)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: impl Into<String>) {
        self.name = name.into();
    }

    /// The id the next allocation will return; stored in project files.
    pub fn next_id_value(&self) -> u64 {
        self.next_id
    }

    pub fn alloc_id(&mut self) -> NodeId {
        let id = NodeId(self.next_id);
        self.next_id += 1;
        id
    }

    /// Top-level screens in order.
    pub fn roots(&self) -> &[NodeId] {
        &self.roots
    }

    pub fn node(&self, id: NodeId) -> Option<&Node> {
        self.nodes.get(&id)
    }

    pub fn contains(&self, id: NodeId) -> bool {
        self.nodes.contains_key(&id)
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    pub fn assets(&self) -> &BTreeMap<String, Asset> {
        &self.assets
    }

    pub fn asset(&self, name: &str) -> Option<&Asset> {
        self.assets.get(name)
    }

    pub fn add_asset(&mut self, asset: Asset) -> Result<(), ModelError> {
        if self.assets.len() >= MAX_ASSETS {
            return Err(ModelError::LimitExceeded("asset count"));
        }
        if self.assets.contains_key(&asset.name) {
            return Err(ModelError::InvalidAsset(format!(
                "asset '{}' already exists",
                asset.name
            )));
        }
        self.assets.insert(asset.name.clone(), asset);
        Ok(())
    }

    /// Validates the image, picks a unique file name and stores it. Returns the stored name.
    /// Assets are not part of undo history; they stay until the project is closed.
    pub fn import_asset(&mut self, file_name: &str, bytes: Vec<u8>) -> Result<String, ModelError> {
        let format = ImageFormat::sniff(&bytes).ok_or_else(|| {
            ModelError::InvalidAsset("only PNG and JPEG images are supported".into())
        })?;
        let wanted = suggest_asset_name(file_name, format);
        let mut name = wanted.clone();
        if self.assets.contains_key(&name) {
            let (stem, extension) = wanted.rsplit_once('.').unwrap_or((wanted.as_str(), ""));
            let mut counter = 2_u32;
            loop {
                name = format!("{stem}-{counter}.{extension}");
                if !self.assets.contains_key(&name) {
                    break;
                }
                counter += 1;
            }
        }
        let asset = Asset::from_bytes(name.clone(), bytes)?;
        self.add_asset(asset)?;
        Ok(name)
    }

    pub fn set_roblox_asset_id(&mut self, name: &str, id: Option<u64>) -> Result<(), ModelError> {
        let asset = self
            .assets
            .get_mut(name)
            .ok_or_else(|| ModelError::NoSuchAsset(name.to_owned()))?;
        asset.roblox_asset_id = id;
        Ok(())
    }

    /// Number of ancestors above `id` (0 for screens).
    pub fn depth_of(&self, id: NodeId) -> Option<usize> {
        let mut depth = 0;
        let mut current = self.nodes.get(&id)?;
        while let Some(parent) = current.parent {
            current = self.nodes.get(&parent)?;
            depth += 1;
            if depth > MAX_DEPTH + 1 {
                return None;
            }
        }
        Some(depth)
    }

    /// The screen that contains `id` (or `id` itself when it is a screen).
    pub fn root_of(&self, id: NodeId) -> Option<NodeId> {
        let mut current = self.nodes.get(&id)?;
        let mut steps = 0;
        while let Some(parent) = current.parent {
            current = self.nodes.get(&parent)?;
            steps += 1;
            if steps > MAX_DEPTH + 1 {
                return None;
            }
        }
        Some(current.id)
    }

    pub fn is_descendant_of(&self, id: NodeId, ancestor: NodeId) -> bool {
        let mut current = self.nodes.get(&id);
        let mut steps = 0;
        while let Some(node) = current {
            if node.id == ancestor {
                return true;
            }
            steps += 1;
            if steps > MAX_DEPTH + 2 {
                return false;
            }
            current = node.parent.and_then(|p| self.nodes.get(&p));
        }
        false
    }

    /// Every node id in tree order (screens first-to-last, children back-to-front).
    pub fn preorder(&self) -> Vec<NodeId> {
        self.walk(self.roots.clone())
    }

    /// `id` and everything below it in tree order.
    pub fn descendants(&self, id: NodeId) -> Vec<NodeId> {
        self.walk(vec![id])
    }

    pub fn subtree(&self, id: NodeId) -> Option<Subtree> {
        if !self.nodes.contains_key(&id) {
            return None;
        }
        let nodes = self
            .walk(vec![id])
            .into_iter()
            .filter_map(|n| self.nodes.get(&n).cloned())
            .collect();
        Some(Subtree { nodes })
    }

    /// Clones `id` and its descendants under freshly allocated ids. The returned root has no parent yet.
    pub fn duplicate_subtree(&mut self, id: NodeId) -> Result<Subtree, ModelError> {
        let original = self.subtree(id).ok_or(ModelError::NoSuchNode(id))?;
        if self.nodes.len() + original.nodes.len() > MAX_NODES {
            return Err(ModelError::LimitExceeded("node count"));
        }
        let mut renamed = BTreeMap::new();
        for node in &original.nodes {
            let fresh = self.alloc_id();
            renamed.insert(node.id, fresh);
        }
        let nodes = original
            .nodes
            .into_iter()
            .map(|mut node| {
                let fresh = renamed[&node.id];
                node.parent = node.parent.and_then(|p| renamed.get(&p).copied());
                node.children = node.children.iter().map(|c| renamed[c]).collect();
                node.id = fresh;
                node
            })
            .collect();
        Ok(Subtree { nodes })
    }

    /// Inserts a single new node without touching any undo history. Used by importers and tests;
    /// interactive edits go through `Editor`.
    pub fn add_node(
        &mut self,
        parent: Option<NodeId>,
        index: Option<usize>,
        mut node: Node,
    ) -> Result<NodeId, ModelError> {
        let index = match (index, parent) {
            (Some(i), _) => i,
            (None, Some(p)) => self
                .nodes
                .get(&p)
                .ok_or(ModelError::NoSuchNode(p))?
                .children
                .len(),
            (None, None) => self.roots.len(),
        };
        let id = self.alloc_id();
        node.id = id;
        node.parent = None;
        node.children.clear();
        self.apply(&Command::Insert {
            parent,
            index,
            subtree: Subtree { nodes: vec![node] },
        })?;
        Ok(id)
    }

    /// Applies a command atomically and returns the command that reverses it.
    pub fn apply(&mut self, command: &Command) -> Result<Command, ModelError> {
        self.apply_nested(command, 0)
    }

    fn apply_nested(&mut self, command: &Command, nesting: usize) -> Result<Command, ModelError> {
        match command {
            Command::Insert {
                parent,
                index,
                subtree,
            } => self.apply_insert(*parent, *index, subtree),
            Command::Remove { id } => self.apply_remove(*id),
            Command::Reparent {
                id,
                new_parent,
                index,
            } => self.apply_reparent(*id, *new_parent, *index),
            Command::Set { id, change } => {
                let node = self.nodes.get_mut(id).ok_or(ModelError::NoSuchNode(*id))?;
                let undo = change.apply_to(node, &self.assets)?;
                Ok(Command::Set {
                    id: *id,
                    change: undo,
                })
            }
            Command::Batch(commands) => {
                if nesting >= MAX_BATCH_NESTING {
                    return Err(ModelError::LimitExceeded("batch nesting"));
                }
                let mut inverses: Vec<Command> = Vec::with_capacity(commands.len());
                for inner in commands {
                    match self.apply_nested(inner, nesting + 1) {
                        Ok(inverse) => inverses.push(inverse),
                        Err(error) => {
                            for inverse in inverses.iter().rev() {
                                let restored = self.apply_nested(inverse, nesting + 1);
                                debug_assert!(restored.is_ok(), "inverse commands must not fail");
                            }
                            return Err(error);
                        }
                    }
                }
                inverses.reverse();
                Ok(Command::Batch(inverses))
            }
        }
    }

    fn apply_insert(
        &mut self,
        parent: Option<NodeId>,
        index: usize,
        subtree: &Subtree,
    ) -> Result<Command, ModelError> {
        if self.nodes.len() + subtree.nodes.len() > MAX_NODES {
            return Err(ModelError::LimitExceeded("node count"));
        }
        let height = self.check_subtree(subtree)?;
        let root_id = subtree.nodes[0].id;
        match parent {
            Some(p) => {
                let parent_node = self.nodes.get(&p).ok_or(ModelError::NoSuchNode(p))?;
                if !parent_node.kind.is_container() {
                    return Err(ModelError::NotAContainer(p));
                }
                if index > parent_node.children.len() {
                    return Err(ModelError::BadIndex {
                        index,
                        len: parent_node.children.len(),
                    });
                }
                let depth = self
                    .depth_of(p)
                    .ok_or_else(|| ModelError::Corrupt("broken parent chain".into()))?
                    + 1
                    + height;
                if depth > MAX_DEPTH {
                    return Err(ModelError::LimitExceeded("tree depth"));
                }
            }
            None => {
                if !matches!(subtree.nodes[0].kind, NodeKind::Frame) {
                    return Err(ModelError::RootMustBeFrame(root_id));
                }
                if index > self.roots.len() {
                    return Err(ModelError::BadIndex {
                        index,
                        len: self.roots.len(),
                    });
                }
                if height > MAX_DEPTH {
                    return Err(ModelError::LimitExceeded("tree depth"));
                }
            }
        }

        for node in &subtree.nodes {
            let mut node = node.clone();
            if node.id == root_id {
                node.parent = parent;
            }
            self.nodes.insert(node.id, node);
        }
        match parent {
            Some(p) => {
                if let Some(parent_node) = self.nodes.get_mut(&p) {
                    parent_node.children.insert(index, root_id);
                }
            }
            None => self.roots.insert(index, root_id),
        }
        let highest = subtree.nodes.iter().map(|n| n.id.0).max().unwrap_or(0);
        self.next_id = self.next_id.max(highest + 1);
        Ok(Command::Remove { id: root_id })
    }

    fn apply_remove(&mut self, id: NodeId) -> Result<Command, ModelError> {
        let parent = self
            .nodes
            .get(&id)
            .ok_or(ModelError::NoSuchNode(id))?
            .parent;
        let index = self.index_in_parent(id, parent)?;
        let subtree = self.subtree(id).ok_or(ModelError::NoSuchNode(id))?;
        for node in &subtree.nodes {
            self.nodes.remove(&node.id);
        }
        match parent {
            Some(p) => {
                if let Some(parent_node) = self.nodes.get_mut(&p) {
                    parent_node.children.remove(index);
                }
            }
            None => {
                self.roots.remove(index);
            }
        }
        Ok(Command::Insert {
            parent,
            index,
            subtree,
        })
    }

    fn apply_reparent(
        &mut self,
        id: NodeId,
        new_parent: Option<NodeId>,
        index: usize,
    ) -> Result<Command, ModelError> {
        let node = self.nodes.get(&id).ok_or(ModelError::NoSuchNode(id))?;
        let old_parent = node.parent;
        let is_frame = matches!(node.kind, NodeKind::Frame);

        match new_parent {
            Some(p) => {
                if p == id || self.is_descendant_of(p, id) {
                    return Err(ModelError::Cycle(id));
                }
                let parent_node = self.nodes.get(&p).ok_or(ModelError::NoSuchNode(p))?;
                if !parent_node.kind.is_container() {
                    return Err(ModelError::NotAContainer(p));
                }
            }
            None => {
                if !is_frame {
                    return Err(ModelError::RootMustBeFrame(id));
                }
            }
        }

        let old_index = self.index_in_parent(id, old_parent)?;
        let list_len = match new_parent {
            Some(p) => self.nodes.get(&p).map_or(0, |n| n.children.len()),
            None => self.roots.len(),
        };
        let len_after_removal = if old_parent == new_parent {
            list_len.saturating_sub(1)
        } else {
            list_len
        };
        if index > len_after_removal {
            return Err(ModelError::BadIndex {
                index,
                len: len_after_removal,
            });
        }
        let base_depth = match new_parent {
            Some(p) => {
                self.depth_of(p)
                    .ok_or_else(|| ModelError::Corrupt("broken parent chain".into()))?
                    + 1
            }
            None => 0,
        };
        if base_depth + self.height_below(id) > MAX_DEPTH {
            return Err(ModelError::LimitExceeded("tree depth"));
        }

        match old_parent {
            Some(p) => {
                if let Some(parent_node) = self.nodes.get_mut(&p) {
                    parent_node.children.remove(old_index);
                }
            }
            None => {
                self.roots.remove(old_index);
            }
        }
        match new_parent {
            Some(p) => {
                if let Some(parent_node) = self.nodes.get_mut(&p) {
                    parent_node.children.insert(index, id);
                }
            }
            None => self.roots.insert(index, id),
        }
        if let Some(moved) = self.nodes.get_mut(&id) {
            moved.parent = new_parent;
        }
        Ok(Command::Reparent {
            id,
            new_parent: old_parent,
            index: old_index,
        })
    }

    fn index_in_parent(&self, id: NodeId, parent: Option<NodeId>) -> Result<usize, ModelError> {
        let position = match parent {
            Some(p) => self
                .nodes
                .get(&p)
                .and_then(|n| n.children.iter().position(|c| *c == id)),
            None => self.roots.iter().position(|r| *r == id),
        };
        position
            .ok_or_else(|| ModelError::Corrupt(format!("node {id} is not listed by its parent")))
    }

    fn height_below(&self, id: NodeId) -> usize {
        let mut best = 0;
        let mut visited = 0;
        let mut stack = vec![(id, 0_usize)];
        while let Some((current, depth)) = stack.pop() {
            visited += 1;
            if visited > self.nodes.len() + 1 {
                break;
            }
            best = best.max(depth);
            if let Some(node) = self.nodes.get(&current) {
                stack.extend(node.children.iter().map(|c| (*c, depth + 1)));
            }
        }
        best
    }

    fn walk(&self, mut stack: Vec<NodeId>) -> Vec<NodeId> {
        stack.reverse();
        let mut out = Vec::new();
        while let Some(id) = stack.pop() {
            if out.len() > self.nodes.len() {
                break;
            }
            if let Some(node) = self.nodes.get(&id) {
                out.push(id);
                stack.extend(node.children.iter().rev().copied());
            }
        }
        out
    }

    /// Checks that a subtree is self-contained and well formed; returns its height (0 = single node).
    fn check_subtree(&self, subtree: &Subtree) -> Result<usize, ModelError> {
        let nodes = &subtree.nodes;
        if nodes.is_empty() {
            return Err(ModelError::Corrupt("empty subtree".into()));
        }
        let mut index: BTreeMap<NodeId, &Node> = BTreeMap::new();
        for node in nodes {
            if node.id == NodeId::UNASSIGNED {
                return Err(ModelError::InvalidValue("node has no id yet".into()));
            }
            if self.nodes.contains_key(&node.id) || index.insert(node.id, node).is_some() {
                return Err(ModelError::DuplicateId(node.id));
            }
        }
        for node in nodes {
            check_node(node, &self.assets)?;
        }

        let mut seen = BTreeSet::new();
        let mut height = 0;
        let mut stack = vec![(nodes[0].id, 0_usize)];
        while let Some((id, depth)) = stack.pop() {
            if !seen.insert(id) {
                return Err(ModelError::Corrupt("node reachable twice".into()));
            }
            let node = index.get(&id).ok_or(ModelError::NoSuchNode(id))?;
            height = height.max(depth);
            for child in &node.children {
                let child_node = index.get(child).ok_or(ModelError::NoSuchNode(*child))?;
                if child_node.parent != Some(id) {
                    return Err(ModelError::Corrupt(format!(
                        "node {child} does not point back to {id}"
                    )));
                }
                stack.push((*child, depth + 1));
            }
        }
        if seen.len() != nodes.len() {
            return Err(ModelError::Corrupt("unreachable nodes in subtree".into()));
        }
        Ok(height)
    }

    /// Verifies every document invariant; used after loading and in tests.
    pub fn validate(&self) -> Result<(), ModelError> {
        if self.nodes.len() > MAX_NODES {
            return Err(ModelError::LimitExceeded("node count"));
        }
        if self.assets.len() > MAX_ASSETS {
            return Err(ModelError::LimitExceeded("asset count"));
        }
        for (name, asset) in &self.assets {
            if *name != asset.name || !is_valid_asset_name(name) {
                return Err(ModelError::InvalidAsset(format!(
                    "bad asset entry '{name}'"
                )));
            }
        }

        let mut seen_roots = BTreeSet::new();
        for root in &self.roots {
            let node = self.nodes.get(root).ok_or(ModelError::NoSuchNode(*root))?;
            if node.parent.is_some() {
                return Err(ModelError::Corrupt(format!("screen {root} has a parent")));
            }
            if !matches!(node.kind, NodeKind::Frame) {
                return Err(ModelError::RootMustBeFrame(*root));
            }
            if !seen_roots.insert(*root) {
                return Err(ModelError::Corrupt(format!("screen {root} listed twice")));
            }
        }

        let mut parentless = 0_usize;
        let mut edges = 0_usize;
        for (id, node) in &self.nodes {
            if node.id != *id {
                return Err(ModelError::Corrupt(format!(
                    "node {id} stored under another id"
                )));
            }
            if id.0 == 0 || id.0 >= self.next_id {
                return Err(ModelError::Corrupt(format!(
                    "node id {id} is outside the allocated range"
                )));
            }
            check_node(node, &self.assets)?;
            let mut siblings = BTreeSet::new();
            for child in &node.children {
                let child_node = self
                    .nodes
                    .get(child)
                    .ok_or(ModelError::NoSuchNode(*child))?;
                if child_node.parent != Some(*id) {
                    return Err(ModelError::Corrupt(format!(
                        "node {child} does not point back to {id}"
                    )));
                }
                if !siblings.insert(*child) {
                    return Err(ModelError::Corrupt(format!(
                        "node {child} listed twice under {id}"
                    )));
                }
                edges += 1;
            }
            match node.parent {
                Some(p) => {
                    if !self.nodes.contains_key(&p) {
                        return Err(ModelError::NoSuchNode(p));
                    }
                }
                None => parentless += 1,
            }
        }
        // Every non-screen node is listed by exactly one parent, and every parentless node is a screen.
        if parentless != self.roots.len() || edges + self.roots.len() != self.nodes.len() {
            return Err(ModelError::Corrupt(
                "parent and child lists disagree".into(),
            ));
        }

        let mut visited = 0_usize;
        let mut stack: Vec<(NodeId, usize)> = self.roots.iter().map(|r| (*r, 0)).collect();
        while let Some((id, depth)) = stack.pop() {
            if depth > MAX_DEPTH {
                return Err(ModelError::LimitExceeded("tree depth"));
            }
            visited += 1;
            if visited > self.nodes.len() {
                return Err(ModelError::Corrupt("cycle in the node tree".into()));
            }
            if let Some(node) = self.nodes.get(&id) {
                stack.extend(node.children.iter().map(|c| (*c, depth + 1)));
            }
        }
        if visited != self.nodes.len() {
            return Err(ModelError::Corrupt(
                "nodes unreachable from any screen".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::PropChange;
    use crate::geometry::Rect;

    fn frame(name: &str) -> Node {
        Node::frame(name, Rect::new(0.0, 0.0, 100.0, 100.0))
    }

    fn rectangle(name: &str) -> Node {
        Node::rectangle(name, Rect::new(0.0, 0.0, 10.0, 10.0))
    }

    /// Root > [A (frame), B (rectangle)]
    fn small_doc() -> (Document, NodeId, NodeId, NodeId) {
        let mut doc = Document::new("test");
        let root = doc.add_node(None, None, frame("Root")).unwrap();
        let a = doc.add_node(Some(root), None, frame("A")).unwrap();
        let b = doc.add_node(Some(root), None, rectangle("B")).unwrap();
        (doc, root, a, b)
    }

    #[test]
    fn insert_links_parent_and_child() {
        let (doc, root, a, b) = small_doc();
        assert_eq!(doc.roots(), &[root]);
        assert_eq!(doc.node(root).unwrap().children, vec![a, b]);
        assert_eq!(doc.node(a).unwrap().parent, Some(root));
        assert_eq!(doc.root_of(b), Some(root));
        assert_eq!(doc.depth_of(b), Some(1));
        assert!(doc.validate().is_ok());
    }

    #[test]
    fn only_frames_may_be_screens_and_only_frames_hold_children() {
        let (mut doc, _root, _a, b) = small_doc();
        assert!(matches!(
            doc.add_node(None, None, rectangle("Loose")),
            Err(ModelError::RootMustBeFrame(_))
        ));
        assert!(matches!(
            doc.add_node(Some(b), None, rectangle("Nested")),
            Err(ModelError::NotAContainer(_))
        ));
    }

    #[test]
    fn index_must_be_in_range() {
        let (mut doc, root, ..) = small_doc();
        assert!(matches!(
            doc.add_node(Some(root), Some(9), rectangle("X")),
            Err(ModelError::BadIndex { index: 9, len: 2 })
        ));
    }

    #[test]
    fn remove_returns_an_inverse_that_restores_everything() {
        let (mut doc, root, a, _b) = small_doc();
        let nested = doc.add_node(Some(a), None, rectangle("Nested")).unwrap();
        let before = doc.clone();

        let inverse = doc.apply(&Command::Remove { id: a }).unwrap();
        assert!(!doc.contains(a) && !doc.contains(nested));
        assert_eq!(doc.node(root).unwrap().children.len(), 1);
        assert!(doc.validate().is_ok());

        doc.apply(&inverse).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn reparent_rejects_cycles_and_inverts() {
        let (mut doc, root, a, b) = small_doc();
        let inner = doc.add_node(Some(a), None, frame("Inner")).unwrap();
        assert!(matches!(
            doc.apply(&Command::Reparent {
                id: a,
                new_parent: Some(inner),
                index: 0
            }),
            Err(ModelError::Cycle(_))
        ));
        assert!(matches!(
            doc.apply(&Command::Reparent {
                id: a,
                new_parent: Some(a),
                index: 0
            }),
            Err(ModelError::Cycle(_))
        ));

        let before = doc.clone();
        let inverse = doc
            .apply(&Command::Reparent {
                id: b,
                new_parent: Some(inner),
                index: 0,
            })
            .unwrap();
        assert_eq!(doc.node(b).unwrap().parent, Some(inner));
        assert_eq!(doc.node(root).unwrap().children, vec![a]);
        doc.apply(&inverse).unwrap();
        assert_eq!(doc, before);
    }

    #[test]
    fn reparent_within_the_same_parent_reorders() {
        let (mut doc, root, a, b) = small_doc();
        let inverse = doc
            .apply(&Command::Reparent {
                id: a,
                new_parent: Some(root),
                index: 1,
            })
            .unwrap();
        assert_eq!(doc.node(root).unwrap().children, vec![b, a]);
        doc.apply(&inverse).unwrap();
        assert_eq!(doc.node(root).unwrap().children, vec![a, b]);
    }

    #[test]
    fn frames_can_become_screens_and_back() {
        let (mut doc, root, a, _b) = small_doc();
        let inverse = doc
            .apply(&Command::Reparent {
                id: a,
                new_parent: None,
                index: 1,
            })
            .unwrap();
        assert_eq!(doc.roots(), &[root, a]);
        assert!(doc.validate().is_ok());
        doc.apply(&inverse).unwrap();
        assert_eq!(doc.roots(), &[root]);
    }

    #[test]
    fn nesting_depth_is_limited() {
        let mut doc = Document::new("deep");
        let mut parent = doc.add_node(None, None, frame("L0")).unwrap();
        for level in 1..=MAX_DEPTH {
            parent = doc
                .add_node(Some(parent), None, frame(&format!("L{level}")))
                .unwrap();
        }
        assert_eq!(
            doc.add_node(Some(parent), None, frame("too deep")),
            Err(ModelError::LimitExceeded("tree depth"))
        );
    }

    #[test]
    fn duplicate_ids_are_rejected() {
        let (mut doc, root, a, _b) = small_doc();
        let mut clone = frame("Clash");
        clone.id = a;
        let command = Command::Insert {
            parent: Some(root),
            index: 0,
            subtree: Subtree { nodes: vec![clone] },
        };
        assert_eq!(doc.apply(&command), Err(ModelError::DuplicateId(a)));
    }

    #[test]
    fn bad_values_never_reach_the_document() {
        let (mut doc, _root, a, _b) = small_doc();
        let before = doc.clone();
        for change in [
            PropChange::Rect(Rect::new(f32::NAN, 0.0, 1.0, 1.0)),
            PropChange::Rect(Rect::new(0.0, 0.0, -5.0, 1.0)),
            PropChange::Opacity(1.5),
            PropChange::CornerRadius(f32::INFINITY),
            PropChange::Name("x".repeat(500)),
        ] {
            assert!(doc.apply(&Command::Set { id: a, change }).is_err());
        }
        assert_eq!(doc, before);
    }

    #[test]
    fn batches_are_all_or_nothing() {
        let (mut doc, _root, a, _b) = small_doc();
        let before = doc.clone();
        let batch = Command::Batch(vec![
            Command::Set {
                id: a,
                change: PropChange::Name("renamed".into()),
            },
            Command::Set {
                id: a,
                change: PropChange::Opacity(2.0),
            },
        ]);
        assert!(doc.apply(&batch).is_err());
        assert_eq!(doc, before);
    }

    #[test]
    fn duplicate_subtree_uses_fresh_ids_and_keeps_structure() {
        let (mut doc, root, a, _b) = small_doc();
        let inner = doc.add_node(Some(a), None, rectangle("Inner")).unwrap();
        let copy = doc.duplicate_subtree(a).unwrap();
        assert_eq!(copy.nodes.len(), 2);
        assert!(copy.nodes.iter().all(|n| n.id != a && n.id != inner));
        assert_eq!(copy.nodes[0].parent, None);
        assert_eq!(copy.nodes[0].children, vec![copy.nodes[1].id]);
        assert_eq!(copy.nodes[1].parent, Some(copy.nodes[0].id));

        doc.apply(&Command::Insert {
            parent: Some(root),
            index: 1,
            subtree: copy,
        })
        .unwrap();
        assert!(doc.validate().is_ok());
        assert_eq!(doc.node_count(), 6);
    }

    #[test]
    fn from_parts_detects_tampering() {
        let (doc, root, a, b) = small_doc();
        let nodes: Vec<Node> = doc
            .preorder()
            .iter()
            .filter_map(|id| doc.node(*id).cloned())
            .collect();
        let assets = BTreeMap::new();
        let rebuild = |nodes: Vec<Node>, roots: Vec<NodeId>| {
            Document::from_parts(
                "t".into(),
                doc.next_id_value(),
                roots,
                nodes,
                assets.clone(),
            )
        };
        assert!(rebuild(nodes.clone(), vec![root]).is_ok());

        let mut wrong_parent = nodes.clone();
        wrong_parent.iter_mut().find(|n| n.id == b).unwrap().parent = Some(a);
        assert!(rebuild(wrong_parent, vec![root]).is_err());

        let mut orphan = nodes.clone();
        orphan
            .iter_mut()
            .find(|n| n.id == root)
            .unwrap()
            .children
            .retain(|c| *c != a);
        assert!(rebuild(orphan, vec![root]).is_err());

        let mut duplicate_child = nodes.clone();
        duplicate_child
            .iter_mut()
            .find(|n| n.id == root)
            .unwrap()
            .children
            .push(a);
        assert!(rebuild(duplicate_child, vec![root]).is_err());

        assert!(rebuild(nodes.clone(), vec![root, root]).is_err());
        assert!(rebuild(nodes.clone(), vec![]).is_err());
        assert!(Document::from_parts("t".into(), 2, vec![root], nodes, assets.clone()).is_err());
    }

    #[test]
    fn from_parts_detects_cycles() {
        let (doc, root, a, _b) = small_doc();
        let mut nodes: Vec<Node> = doc
            .preorder()
            .iter()
            .filter_map(|id| doc.node(*id).cloned())
            .collect();
        // a becomes its own child
        nodes
            .iter_mut()
            .find(|n| n.id == a)
            .unwrap()
            .children
            .push(a);
        assert!(Document::from_parts(
            "t".into(),
            doc.next_id_value(),
            vec![root],
            nodes,
            BTreeMap::new()
        )
        .is_err());
    }

    #[test]
    fn importing_the_same_file_twice_gets_unique_names() {
        let mut doc = Document::new("assets");
        let png = crate::assets::test_images::PNG_1X1.to_vec();
        let first = doc.import_asset("C:\\x\\Logo.PNG", png.clone()).unwrap();
        let second = doc.import_asset("logo.png", png.clone()).unwrap();
        assert_eq!(first, "Logo.png");
        assert_eq!(second, "logo.png");
        let third = doc.import_asset("Logo.png", png).unwrap();
        assert_eq!(third, "Logo-2.png");
        assert!(doc.import_asset("x.png", b"nope".to_vec()).is_err());
        doc.set_roblox_asset_id("Logo.png", Some(42)).unwrap();
        assert_eq!(
            doc.asset("Logo.png").unwrap().roblox_url().as_deref(),
            Some("rbxassetid://42")
        );
    }
}
