/*
* This code is based on a source file from the
* dcompiler/dace repository on GitHub.
*
* Original file: [https://github.com/dcompiler/dace/blob/main/stack_alg_sim/src/olken.rs]
*
* If you want to use it, please follow the Apache 2.0 License they used.
*
* olken: Efficient methods for calculating the success function of fixed-space replacement policies
*/
#![allow(dead_code)]

use fxhash::FxHashMap;
use std::{hash::Hash, ptr::NonNull};

#[derive(PartialEq, Eq, Hash, Copy, Clone)]
struct SyncNonNull(NonNull<SplayNode>);

unsafe impl Send for SyncNonNull {}
unsafe impl Sync for SyncNonNull {}

struct SplayNode {
    parent: Option<SyncNonNull>,
    children: [Option<SyncNonNull>; 2],
    count: usize,
}

impl SplayNode {
    fn empty() -> Self {
        Self {
            parent: None,
            children: [None, None],
            count: 1,
        }
    }
    #[inline(always)]
    unsafe fn left_count(node: SyncNonNull) -> usize {
        node.0.as_ref().children[0]
            .map(|x| x.0.as_ref().count)
            .unwrap_or(0)
    }
    #[inline(always)]
    unsafe fn right_count(node: SyncNonNull) -> usize {
        node.0.as_ref().children[1]
            .map(|x| x.0.as_ref().count)
            .unwrap_or(0)
    }
    #[inline(always)]
    unsafe fn maintain(mut node: SyncNonNull) {
        node.0.as_mut().count = 1 + Self::left_count(node) + Self::right_count(node);
    }
    #[inline(always)]
    unsafe fn get_child(node: SyncNonNull, dir: usize) -> Option<SyncNonNull> {
        node.0.as_ref().children[dir]
    }
    #[inline(always)]
    unsafe fn set_child(mut node: SyncNonNull, dir: usize, child: Option<SyncNonNull>) {
        node.0.as_mut().children[dir] = child;
    }
    #[inline(always)]
    unsafe fn is_right_child(node: SyncNonNull) -> bool {
        node.0
            .as_ref()
            .parent
            .unwrap_unchecked()
            .0
            .as_ref()
            .children[1]
            == Some(node)
    }

    #[inline(always)]
    unsafe fn is_left_child(node: SyncNonNull) -> bool {
        node.0
            .as_ref()
            .parent
            .unwrap_unchecked()
            .0
            .as_ref()
            .children[0]
            == Some(node)
    }

    unsafe fn rotate(mut node: SyncNonNull) {
        debug_assert!(node.0.as_ref().parent.is_some());

        let mut parent = node.0.as_ref().parent.unwrap_unchecked();
        let is_right = Self::is_right_child(node);

        // update grandparent
        // there is no need to maintain node, the count is not changed
        if let Some(grandparent) = parent.0.as_ref().parent {
            Self::set_child(
                grandparent,
                Self::is_right_child(parent) as usize,
                Some(node),
            );
        }
        node.0.as_mut().parent = parent.0.as_ref().parent;

        // hand over child
        let target_child = Self::get_child(node, (!is_right) as usize);
        Self::set_child(parent, is_right as usize, target_child);
        if let Some(mut child) = target_child {
            child.0.as_mut().parent = Some(parent);
        }
        Self::maintain(parent);

        // adopt parent
        Self::set_child(node, (!is_right) as usize, Some(parent));
        parent.0.as_mut().parent = Some(node);
        Self::maintain(node);
    }

    unsafe fn splay(node: SyncNonNull) {
        while let Some(parent) = node.0.as_ref().parent {
            if parent.0.as_ref().parent.is_some() {
                if Self::is_right_child(node) == Self::is_right_child(parent) {
                    Self::rotate(parent);
                } else {
                    Self::rotate(node);
                }
            }
            Self::rotate(node);
        }
    }

    unsafe fn find_leftmost(mut node: SyncNonNull) -> SyncNonNull {
        while let Some(child) = Self::get_child(node, 0) {
            node = child;
        }
        node
    }

    unsafe fn find_rightmost(mut node: SyncNonNull) -> SyncNonNull {
        while let Some(child) = Self::get_child(node, 1) {
            node = child;
        }
        node
    }

    unsafe fn remove_root(node: SyncNonNull) -> Option<SyncNonNull> {
        let left = Self::get_child(node, 0);
        let right = Self::get_child(node, 1);
        if let Some(mut right) = right {
            // separate right
            right.0.as_mut().parent = None;
            let leftmost = Self::find_leftmost(right);
            Self::splay(leftmost);
            Self::set_child(leftmost, 0, left);
            if let Some(mut left) = left {
                left.0.as_mut().parent = Some(leftmost);
            }
            Self::maintain(leftmost);
            Some(leftmost)
        } else {
            // separate left
            if let Some(mut left) = left {
                left.0.as_mut().parent = None;
            }
            left
        }
    }

    unsafe fn insert_front(node: SyncNonNull, root: Option<SyncNonNull>) -> SyncNonNull {
        Self::set_child(node, 1, root);
        Self::maintain(node);
        if let Some(mut root) = root {
            root.0.as_mut().parent = Some(node);
        }
        node
    }
}

pub struct LRUSplay<A> {
    root: Option<SyncNonNull>,
    handles: FxHashMap<A, SyncNonNull>,
    back_handles: FxHashMap<SyncNonNull, A>,
}

impl<A> Default for LRUSplay<A>
where
    A: Eq + Hash + Clone,
{
    fn default() -> Self {
        Self::new()
    }
}

impl<A> LRUSplay<A>
where
    A: Eq + Hash + Clone,
{
    pub fn new() -> Self {
        Self {
            root: None,
            handles: FxHashMap::default(),
            back_handles: FxHashMap::default(),
        }
    }
    pub fn access(&mut self, key: A) -> Option<usize> {
        unsafe {
            if let Some(node) = self.handles.get(&key) {
                SplayNode::splay(*node);
                let distance = SplayNode::left_count(*node);
                let new_root = SplayNode::remove_root(*node);
                let mut node = *node;
                node.0.as_mut().count = 1;
                node.0.as_mut().children = [None, None];
                self.root = Some(SplayNode::insert_front(node, new_root));
                /* distance range: 0 ~ Inf */
                Some(distance)
            } else {
                let node = SyncNonNull(NonNull::new_unchecked(Box::leak(Box::new(
                    SplayNode::empty(),
                ))));
                self.handles.insert(key.clone(), node);
                self.back_handles.insert(node, key.clone());
                self.root = Some(SplayNode::insert_front(node, self.root));
                None
            }
        }
    }

    pub fn check(&self, key: A) -> Option<usize> {
        unsafe {
            if let Some(node) = self.handles.get(&key) {
                SplayNode::splay(*node);
                Some(SplayNode::left_count(*node))
            } else {
                None
            }
        }
    }

    pub fn drop_the_oldest(&mut self) {
        unsafe {
            if let Some(key) = self.least_recently_used() {
                let node = self.handles.remove(&key).unwrap();
                SplayNode::splay(node);
                self.root = SplayNode::remove_root(node);
                self.back_handles.remove(&node);
                let _ = Box::from_raw(node.0.as_ptr());
            }
        }
    }

    pub fn contain(&self, key: A) -> bool {
        self.handles.contains_key(&key)
    }

    pub fn least_recently_used(&self) -> Option<A> {
        self.root?;

        let mut node = self.root.unwrap();
        unsafe {
            while let Some(right_node) = SplayNode::get_child(node, 1) {
                node = right_node;
            }
        }

        if let Some(v) = self.back_handles.get(&node) {
            Some(v.clone())
        } else {
            panic!("Invalid access");
        }
    }

    pub fn most_recently_used(&self) -> Option<A> {
        self.root?;

        let mut node = self.root.unwrap();
        unsafe {
            while let Some(left_node) = SplayNode::get_child(node, 0) {
                node = left_node;
            }
        }

        if let Some(v) = self.back_handles.get(&node) {
            Some(v.clone())
        } else {
            panic!("Invalid access");
        }
    }

    pub fn predecessor(&self, step: usize) -> Option<A> {
        assert!(step < self.len());
        if let Some(addr) = self.most_recently_used() {
            let mut node = *self.handles.get(&addr).unwrap();
            let result = |node: SyncNonNull| unsafe {
                let mut node = node;
                let right_node = SplayNode::get_child(node, 1);
                if let Some(mut right_node) = right_node {
                    while let Some(left_node) = SplayNode::get_child(right_node, 0) {
                        right_node = left_node;
                    }

                    right_node
                } else {
                    let mut parent_node = node.0.as_ref().parent;
                    while parent_node.is_some()
                        && parent_node.unwrap().0.as_ref().children[1] == Some(node)
                    {
                        node = parent_node.unwrap();
                        parent_node = parent_node.unwrap().0.as_ref().parent;
                    }

                    parent_node.unwrap_or(node)
                }
            };

            for _ in 0..step {
                node = result(node);
            }

            if let Some(v) = self.back_handles.get(&node) {
                Some(v.clone())
            } else {
                panic!("Invalid access");
            }
        } else {
            None
        }
    }

    pub fn len(&self) -> usize {
        self.handles.len()
    }
}

impl<A> Drop for LRUSplay<A> {
    fn drop(&mut self) {
        for (_, node) in self.handles.drain() {
            unsafe {
                let _ = Box::from_raw(node.0.as_ptr());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cyclic() {
        let mut analyzer = LRUSplay::<String>::new();
        let mut dists = Vec::new();
        // let st = "abc abc";
        for c in "abc abc".chars().filter(|c| !c.is_whitespace()) {
            dists.push(analyzer.access(c.to_string()));
        }

        assert_eq!(dists, [None, None, None, Some(2), Some(2), Some(2)]);
    }

    #[test]
    fn cyclic_slice() {
        let mut analyzer = LRUSplay::<&str>::new();
        let mut dists = Vec::new();
        let st = "abcabc";
        for i in 0..st.len() {
            let value = analyzer.access(&st[i..i + 1]);
            dists.push(value);
        }

        assert_eq!(dists, [None, None, None, Some(2), Some(2), Some(2)]);
    }

    #[test]
    fn cyclic_large() {
        let limit = 64;

        let mut analyzer = LRUSplay::new();
        let mut dists = Vec::new();
        for c in (0..limit).chain(0..limit) {
            dists.push(analyzer.access(c));
        }
        let access: Vec<Option<usize>> = (0..limit)
            .map(|_| None)
            .chain((0..limit).map(|_| Some(limit - 1)))
            .collect();
        assert_eq!(&dists, &access);
    }

    #[test]
    fn sawtooth() {
        let mut analyzer = LRUSplay::<String>::new();
        let mut dists = Vec::new();
        for c in "abc cba".chars().filter(|c| !c.is_whitespace()) {
            dists.push(analyzer.access(c.to_string()));
        }

        assert_eq!(dists, [None, None, None, Some(0), Some(1), Some(2)]);
    }

    #[test]
    fn sawtooth_large() {
        let limit = 64;

        let mut analyzer = LRUSplay::new();
        let mut dists = Vec::new();
        for c in (0..limit).chain((0..limit).rev()) {
            dists.push(analyzer.access(c));
        }
        let access: Vec<Option<usize>> = (0..limit)
            .map(|_| None)
            .chain((0..limit).map(Some))
            .collect();
        assert_eq!(&dists, &access);
    }

    #[test]
    fn predecessor_func() {
        let mut analyzer = LRUSplay::<String>::new();
        let mut dists = Vec::new();
        for c in "abc cbca".chars().filter(|c| !c.is_whitespace()) {
            dists.push(analyzer.access(c.to_string()));
        }

        (0..3).for_each(|i| {
            println!("{:?}", analyzer.predecessor(i));
        });

        assert_eq!(analyzer.len(), 3);
        assert_eq!(analyzer.predecessor(1).unwrap(), "c");
        assert_eq!(
            dists,
            [None, None, None, Some(0), Some(1), Some(1), Some(2)]
        );
    }

    #[test]
    fn drop() {
        let mut analyzer = LRUSplay::<String>::new();
        let mut dists = Vec::new();
        // let st = "abc abc";
        for c in "abc abc abc".chars().filter(|c| !c.is_whitespace()) {
            dists.push(analyzer.access(c.to_string()));
            if c == 'c' {
                analyzer.drop_the_oldest();
            }
        }

        assert_eq!(
            dists,
            [
                None,
                None,
                None,
                None,
                Some(2),
                Some(2),
                None,
                Some(2),
                Some(2)
            ]
        );
    }
}
