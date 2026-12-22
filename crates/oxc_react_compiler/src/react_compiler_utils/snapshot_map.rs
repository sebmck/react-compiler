//! Map keyed by dense ids whose clones share their entries.
//!
//! The dataflow passes keep one state per basic block and clone, merge and compare
//! those states along every CFG edge. With a plain hash map each of these costs as
//! much as the whole state, so a pass takes blocks × identifiers. Here a clone is a
//! reference count, a write copies only the path to its entry, and merging or
//! comparing two maps skips every subtree they still share, so the cost follows what
//! changed between the two states.

use std::marker::PhantomData;
use std::rc::Rc;

use oxc_index::Idx;

const BITS: u32 = 4;
const WIDTH: usize = 1 << BITS;

/// A radix tree over the bits of the key. All leaves are at the same depth.
pub struct SnapshotMap<K, V> {
    root: Option<Node<V>>,
    /// Number of branch levels above the leaves.
    height: u32,
    key: PhantomData<K>,
}

enum Node<V> {
    Branch(Rc<[Option<Node<V>>; WIDTH]>),
    Leaf(Rc<[Option<V>; WIDTH]>),
}

impl<V> Clone for Node<V> {
    fn clone(&self) -> Self {
        match self {
            Self::Branch(children) => Self::Branch(Rc::clone(children)),
            Self::Leaf(values) => Self::Leaf(Rc::clone(values)),
        }
    }
}

impl<K, V> Clone for SnapshotMap<K, V> {
    fn clone(&self) -> Self {
        Self { root: self.root.clone(), height: self.height, key: PhantomData }
    }
}

impl<K, V> Default for SnapshotMap<K, V> {
    fn default() -> Self {
        Self { root: None, height: 0, key: PhantomData }
    }
}

impl<K: Idx, V> SnapshotMap<K, V> {
    pub fn get(&self, key: K) -> Option<&V> {
        let index = key.index();
        if index >> (BITS * self.height) >= WIDTH {
            return None;
        }
        let mut node = self.root.as_ref()?;
        let mut shift = BITS * self.height;
        loop {
            match node {
                Node::Branch(children) => {
                    node = children[(index >> shift) % WIDTH].as_ref()?;
                    shift -= BITS;
                }
                Node::Leaf(values) => return values[index % WIDTH].as_ref(),
            }
        }
    }

    pub fn contains_key(&self, key: K) -> bool {
        self.get(key).is_some()
    }

    pub fn for_each(&self, mut visit: impl FnMut(K, &V)) {
        if let Some(root) = &self.root {
            root.for_each_new(None, 0, &mut |index, value| visit(K::from_usize(index), value));
        }
    }

    /// Visit every entry outside the subtrees shared with `previous`. Going through
    /// the states of a function this way sees each distinct entry without walking all
    /// of every state.
    pub fn for_each_new(&self, previous: &Self, mut visit: impl FnMut(K, &V)) {
        let height = self.height.max(previous.height);
        if let Some(root) = self.root_at(height) {
            root.for_each_new(previous.root_at(height).as_ref(), 0, &mut |index, value| {
                visit(K::from_usize(index), value);
            });
        }
    }

    /// The root of an equal tree with `height` branch levels.
    fn root_at(&self, height: u32) -> Option<Node<V>> {
        let mut root = self.root.clone()?;
        for _ in self.height..height {
            let mut children = [const { None }; WIDTH];
            children[0] = Some(root);
            root = Node::Branch(Rc::new(children));
        }
        Some(root)
    }
}

impl<K: Idx, V: Clone> SnapshotMap<K, V> {
    pub fn insert(&mut self, key: K, value: V) {
        *self.slot(key) = Some(value);
    }

    pub fn remove(&mut self, key: K) -> Option<V> {
        if self.contains_key(key) { self.slot(key).take() } else { None }
    }

    pub fn get_mut(&mut self, key: K) -> Option<&mut V> {
        if self.contains_key(key) { self.slot(key).as_mut() } else { None }
    }

    pub fn get_or_insert_with(&mut self, key: K, value: impl FnOnce() -> V) -> &mut V {
        self.slot(key).get_or_insert_with(value)
    }

    /// The entry of `key`, in nodes that no other map shares.
    fn slot(&mut self, key: K) -> &mut Option<V> {
        let index = key.index();
        let mut height = self.height;
        while index >> (BITS * height) >= WIDTH {
            height += 1;
        }
        if height != self.height {
            self.root = self.root_at(height);
            self.height = height;
        }

        let mut slot = &mut self.root;
        for level in (1..=height).rev() {
            let node = slot.get_or_insert_with(|| Node::Branch(Rc::new([const { None }; WIDTH])));
            let Node::Branch(children) = node else { unreachable!("leaves are at level 0") };
            slot = &mut Rc::make_mut(children)[(index >> (BITS * level)) % WIDTH];
        }
        let node = slot.get_or_insert_with(|| Node::Leaf(Rc::new([const { None }; WIDTH])));
        let Node::Leaf(values) = node else { unreachable!("branches are above level 0") };
        &mut Rc::make_mut(values)[index % WIDTH]
    }

    /// Replace the values for which `update` returns a new one.
    pub fn update(&mut self, mut update: impl FnMut(K, &V) -> Option<V>) {
        if let Some(root) = &self.root
            && let Some(updated) =
                root.updated(0, &mut |index, value| update(K::from_usize(index), value))
        {
            self.root = Some(updated);
        }
    }

    /// Add the entries of `other`. For a key in both maps, `merge` returns the merged
    /// value, or `None` when it equals the value in `self`; merging a value with itself
    /// must not change it. Returns whether `self` changed.
    pub fn merge(&mut self, other: &Self, mut merge: impl FnMut(&V, &V) -> Option<V>) -> bool {
        let height = self.height.max(other.height);
        let Some(other_root) = other.root_at(height) else { return false };
        let merged = match self.root_at(height) {
            Some(root) => root.merged(&other_root, &mut merge),
            None => Some(other_root),
        };
        let changed = merged.is_some();
        if changed {
            self.root = merged;
            self.height = height;
        }
        changed
    }
}

impl<K: Idx, V: Clone + PartialEq> SnapshotMap<K, V> {
    /// Replace all entries with those of `next` and return whether any of them changed.
    /// Subtrees with equal entries are kept, so everything that shares them still does.
    pub fn replace(&mut self, next: &Self) -> bool {
        let height = self.height.max(next.height);
        let next_root = next.root_at(height);
        let changed = match (&next_root, self.root_at(height)) {
            (Some(next), Some(root)) => match next.reusing(&root) {
                Some(replaced) => {
                    self.root = Some(replaced);
                    self.height = height;
                    return true;
                }
                None => false,
            },
            (Some(node), None) => !node.is_empty(),
            (None, Some(node)) => !node.is_empty(),
            (None, None) => false,
        };
        if changed {
            self.root = next_root;
            self.height = height;
        }
        changed
    }

    /// Keep only the entries that are equal in `other`.
    pub fn intersect(&mut self, other: &Self) {
        let height = self.height.max(other.height);
        self.root = match (self.root_at(height), other.root_at(height)) {
            (Some(root), Some(other)) => root.intersected(&other),
            _ => None,
        };
        self.height = height;
    }
}

impl<K: Idx, V: PartialEq> PartialEq for SnapshotMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        let height = self.height.max(other.height);
        Node::equal(self.root_at(height).as_ref(), other.root_at(height).as_ref())
    }
}

impl<K: Idx, V: Eq> Eq for SnapshotMap<K, V> {}

impl<V> Node<V> {
    fn is_shared_with(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Branch(children), Self::Branch(others)) => Rc::ptr_eq(children, others),
            (Self::Leaf(values), Self::Leaf(others)) => Rc::ptr_eq(values, others),
            _ => unreachable!("nodes at the same level have the same kind"),
        }
    }

    fn child(&self, index: usize) -> Option<&Self> {
        match self {
            Self::Branch(children) => children[index].as_ref(),
            Self::Leaf(_) => None,
        }
    }

    fn for_each_new(
        &self,
        previous: Option<&Self>,
        prefix: usize,
        visit: &mut impl FnMut(usize, &V),
    ) {
        if previous.is_some_and(|previous| self.is_shared_with(previous)) {
            return;
        }
        match self {
            Self::Branch(children) => {
                for (index, child) in children.iter().enumerate() {
                    if let Some(child) = child {
                        let previous = previous.and_then(|previous| previous.child(index));
                        child.for_each_new(previous, prefix * WIDTH + index, visit);
                    }
                }
            }
            Self::Leaf(values) => {
                for (index, value) in values.iter().enumerate() {
                    if let Some(value) = value {
                        visit(prefix * WIDTH + index, value);
                    }
                }
            }
        }
    }

    fn is_empty(&self) -> bool {
        match self {
            Self::Branch(children) => children.iter().flatten().all(Self::is_empty),
            Self::Leaf(values) => values.iter().all(Option::is_none),
        }
    }
}

impl<V: PartialEq> Node<V> {
    fn equal(this: Option<&Self>, other: Option<&Self>) -> bool {
        match (this, other) {
            (Some(this), Some(other)) if this.is_shared_with(other) => true,
            (Some(Self::Branch(children)), Some(Self::Branch(others))) => children
                .iter()
                .zip(others.iter())
                .all(|(child, other)| Self::equal(child.as_ref(), other.as_ref())),
            (Some(Self::Leaf(values)), Some(Self::Leaf(others))) => values == others,
            (Some(_), Some(_)) => unreachable!("nodes at the same level have the same kind"),
            // Removing entries can leave empty nodes behind.
            (Some(node), None) | (None, Some(node)) => node.is_empty(),
            (None, None) => true,
        }
    }
}

/// Copy `entries` once `replace` returns the first new entry.
fn replace_entries<T: Clone>(
    entries: &Rc<[Option<T>; WIDTH]>,
    mut replace: impl FnMut(usize, Option<&T>) -> Option<Option<T>>,
) -> Option<Rc<[Option<T>; WIDTH]>> {
    let mut replaced: Option<[Option<T>; WIDTH]> = None;
    for (index, entry) in entries.iter().enumerate() {
        if let Some(entry) = replace(index, entry.as_ref()) {
            replaced.get_or_insert_with(|| (**entries).clone())[index] = entry;
        }
    }
    replaced.map(Rc::new)
}

impl<V: Clone> Node<V> {
    fn updated(
        &self,
        prefix: usize,
        update: &mut impl FnMut(usize, &V) -> Option<V>,
    ) -> Option<Self> {
        match self {
            Self::Branch(children) => replace_entries(children, |index, child| {
                child?.updated(prefix * WIDTH + index, update).map(Some)
            })
            .map(Self::Branch),
            Self::Leaf(values) => replace_entries(values, |index, value| {
                update(prefix * WIDTH + index, value?).map(Some)
            })
            .map(Self::Leaf),
        }
    }

    fn merged(&self, other: &Self, merge: &mut impl FnMut(&V, &V) -> Option<V>) -> Option<Self> {
        if self.is_shared_with(other) {
            return None;
        }
        match (self, other) {
            (Self::Branch(children), Self::Branch(others)) => {
                replace_entries(children, |index, child| {
                    let other = others[index].as_ref()?;
                    child
                        .map_or_else(|| Some(other.clone()), |child| child.merged(other, merge))
                        .map(Some)
                })
                .map(Self::Branch)
            }
            (Self::Leaf(values), Self::Leaf(others)) => replace_entries(values, |index, value| {
                let other = others[index].as_ref()?;
                value.map_or_else(|| Some(other.clone()), |value| merge(value, other)).map(Some)
            })
            .map(Self::Leaf),
            _ => unreachable!("nodes at the same level have the same kind"),
        }
    }
}

impl<V: Clone + PartialEq> Node<V> {
    /// This node with every subtree that is equal in `previous` taken from there, or
    /// `None` when all of it is equal.
    fn reusing(&self, previous: &Self) -> Option<Self> {
        if self.is_shared_with(previous) {
            return None;
        }
        match (self, previous) {
            (Self::Branch(children), Self::Branch(previous)) => {
                let mut is_equal = true;
                let reused =
                    replace_entries(children, |index, child| match (child, &previous[index]) {
                        (Some(child), Some(previous)) => {
                            let replaced = child.reusing(previous);
                            is_equal &= replaced.is_none();
                            Some(Some(replaced.unwrap_or_else(|| previous.clone())))
                        }
                        (Some(node), None) | (None, Some(node)) => {
                            is_equal &= node.is_empty();
                            None
                        }
                        (None, None) => None,
                    });
                (!is_equal).then(|| reused.map_or_else(|| self.clone(), Self::Branch))
            }
            (Self::Leaf(values), Self::Leaf(previous)) => {
                (values != previous).then(|| self.clone())
            }
            _ => unreachable!("nodes at the same level have the same kind"),
        }
    }

    fn intersected(&self, other: &Self) -> Option<Self> {
        if self.is_shared_with(other) {
            return Some(self.clone());
        }
        let intersected = match (self, other) {
            (Self::Branch(children), Self::Branch(others)) => {
                replace_entries(children, |index, child| {
                    let child = child?;
                    match &others[index] {
                        Some(other) if child.is_shared_with(other) => None,
                        Some(other) => Some(child.intersected(other)),
                        None => Some(None),
                    }
                })
                .map(Self::Branch)
            }
            (Self::Leaf(values), Self::Leaf(others)) => replace_entries(values, |index, value| {
                (value? != others[index].as_ref()?).then_some(None)
            })
            .map(Self::Leaf),
            _ => unreachable!("nodes at the same level have the same kind"),
        };
        Some(intersected.unwrap_or_else(|| self.clone()))
    }
}
