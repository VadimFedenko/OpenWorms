//! Tasks keep their delivery order independently of arena and physics order.
use crate::{
    objects::{Object, PhysicsObjectState},
    worms::Worm,
};
use alloc::{boxed::Box, collections::BTreeMap, vec::Vec};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TaskId {
    slot: usize,
    generation: u32,
}

impl TaskId {
    /// Index for per-frame lookup tables. Compare the full ID before reusing a slot.
    pub const fn slot_index(self) -> usize {
        self.slot
    }
}

// Physics and effect tasks dominate the arena. Keeping their payload in
// the slot avoids a second allocation and pointer chase per particle.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum TaskData {
    RoundManagerState,
    Team(u8),
    Worm(Box<Worm>),
    Object(Object),
}
impl TaskData {
    pub fn physics_body(&self) -> Option<&PhysicsObjectState> {
        match self {
            Self::Object(o) => o.physics_body(),
            Self::Worm(w) => Some(&w.entity),
            _ => None,
        }
    }
    fn physics_body_mut(&mut self) -> Option<&mut PhysicsObjectState> {
        match self {
            Self::Object(object) => object.physics_body_mut(),
            Self::Worm(worm) => Some(&mut worm.entity),
            _ => None,
        }
    }
    pub fn native_class_code(&self) -> u8 {
        match self {
            Self::RoundManagerState => 6,
            Self::Team(_) => 10,
            Self::Worm(_) => 18,
            Self::Object(o) => o.native_class_code(),
        }
    }
    pub fn task_registration_keys(&self) -> [u8; 2] {
        match self {
            Self::RoundManagerState => [20, 0],
            Self::Team(id) => [21, *id],
            Self::Worm(w) => w.task_registration_keys(),
            Self::Object(o) => o.task_registration_keys(),
        }
    }
}

#[derive(Clone, Default)]
struct ChildList(Vec<Option<TaskId>>);
impl ChildList {
    fn append(&mut self, id: TaskId) {
        self.0.push(Some(id))
    }
    fn unlink(&mut self, id: TaskId) {
        if let Some(slot) = self.0.iter_mut().find(|x| **x == Some(id)) {
            *slot = None
        }
    }
    fn compact(&mut self) {
        self.0.retain(Option::is_some)
    }
    fn position(&self, id: TaskId) -> u32 {
        self.0
            .iter()
            .position(|x| *x == Some(id))
            .and_then(|i| u32::try_from(i).ok())
            .unwrap_or(u32::MAX)
    }
}

#[derive(Clone)]
struct TaskNode {
    parent: Option<TaskId>,
    child_task_slots: ChildList,
    layer: Option<u8>,
    task_removed: bool,
    data: TaskData,
}
#[derive(Clone)]
struct Slot {
    generation: u32,
    task_node: Option<TaskNode>,
}
#[derive(Clone, Default)]
struct TaskStore {
    has_removed: bool,
    slots: Vec<Slot>,
    free: Vec<usize>,
}
impl TaskStore {
    fn insert(&mut self, task_node: TaskNode) -> TaskId {
        let slot = self.free.pop().unwrap_or_else(|| {
            self.slots.push(Slot {
                generation: 0,
                task_node: None,
            });
            self.slots.len() - 1
        });
        let cell = &mut self.slots[slot];
        cell.task_node = Some(task_node);
        TaskId {
            slot,
            generation: cell.generation,
        }
    }
    fn task_node(&self, id: TaskId) -> Option<&TaskNode> {
        let s = self.slots.get(id.slot)?;
        if s.generation != id.generation {
            return None;
        }
        s.task_node.as_ref().filter(|n| !n.task_removed)
    }
    fn node_mut(&mut self, id: TaskId) -> Option<&mut TaskNode> {
        let s = self.slots.get_mut(id.slot)?;
        if s.generation != id.generation {
            return None;
        }
        s.task_node.as_mut().filter(|n| !n.task_removed)
    }
    fn sweep_removed_tasks(&mut self) {
        if !core::mem::take(&mut self.has_removed) {
            return;
        }
        for (i, s) in self.slots.iter_mut().enumerate() {
            let Some(task_node) = s.task_node.as_mut() else {
                continue;
            };
            if !task_node.task_removed {
                task_node.child_task_slots.compact();
                continue;
            }
            s.task_node = None;
            if let Some(next) = s.generation.checked_add(1) {
                s.generation = next;
                self.free.push(i);
            }
        }
    }
}

#[derive(Clone, Default)]
struct PhysicsOrder {
    needs_compaction: bool,
    all: ChildList,
    // Same relative order as all, including layer changes and restored slots.
    fire_targets: ChildList,
    layers: [ChildList; 32],
}
impl PhysicsOrder {
    fn fire_target(layer: u8) -> bool {
        matches!(layer, 2..=5 | 17)
    }

    fn unlink(&mut self, id: TaskId, layer: u8) {
        self.needs_compaction = true;
        self.all.unlink(id);
        if Self::fire_target(layer) {
            self.fire_targets.unlink(id);
        }
        self.layers[usize::from(layer)].unlink(id);
    }
}
#[derive(Clone, Default)]
pub struct TaskTree {
    store: TaskStore,
    physics: PhysicsOrder,
    registry: BTreeMap<[u8; 2], Vec<TaskId>>,
    root: Option<TaskId>,
}
impl TaskTree {
    pub(crate) fn round_manager(&mut self) -> TaskId {
        assert!(self.root.is_none());
        let id = self.insert(None, TaskData::RoundManagerState);
        self.root = Some(id);
        id
    }
    fn insert(&mut self, parent: Option<TaskId>, data: TaskData) -> TaskId {
        let keys = data.task_registration_keys();
        let id = self.store.insert(TaskNode {
            parent,
            child_task_slots: ChildList::default(),
            layer: None,
            task_removed: false,
            data,
        });
        if keys != [0, 0] {
            self.registry.entry(keys).or_default().push(id);
        }
        id
    }
    pub(crate) fn add(&mut self, parent: TaskId, data: TaskData) -> TaskId {
        assert!(self.store.task_node(parent).is_some());
        let id = self.insert(Some(parent), data);
        self.store
            .node_mut(parent)
            .unwrap()
            .child_task_slots
            .append(id);
        id
    }
    pub fn root(&self) -> Option<TaskId> {
        self.root
    }
    pub fn get(&self, id: TaskId) -> Option<&TaskData> {
        Some(&self.store.task_node(id)?.data)
    }
    pub(crate) fn get_mut(&mut self, id: TaskId) -> Option<&mut TaskData> {
        Some(&mut self.store.node_mut(id)?.data)
    }
    pub(crate) fn projectile_listener(&self) -> Option<TaskId> {
        self.registered(0x19, 0)
    }
    pub fn registered(&self, kind: u8, key: u8) -> Option<TaskId> {
        self.registry.get(&[kind, key])?.last().copied()
    }
    pub fn physics_body(&self, id: TaskId) -> Option<&PhysicsObjectState> {
        self.get(id)?.physics_body()
    }
    pub fn parent(&self, id: TaskId) -> Option<TaskId> {
        self.store.task_node(id)?.parent
    }
    pub(crate) fn child_slot(&self, id: TaskId, at: usize) -> Option<Option<TaskId>> {
        self.store
            .task_node(id)?
            .child_task_slots
            .0
            .get(at)
            .copied()
    }
    pub(crate) fn physics_body_mut(&mut self, id: TaskId) -> Option<&mut PhysicsObjectState> {
        self.get_mut(id)?.physics_body_mut()
    }
    pub fn physics_layer(&self, layer: u8) -> impl Iterator<Item = TaskId> + '_ {
        self.physics
            .layers
            .get(usize::from(layer))
            .into_iter()
            .flat_map(|list| list.0.iter().flatten().copied())
    }
    pub(crate) fn for_each_body_in_layer(
        &mut self,
        layer: u8,
        mut visit: impl FnMut(TaskId, &mut PhysicsObjectState),
    ) {
        // Borrow the order separately so the visitor can update bodies in place.
        for &id in self.physics.layers[usize::from(layer)].0.iter().flatten() {
            if let Some(node) = self.store.node_mut(id)
                && let Some(body) = node.data.physics_body_mut()
            {
                visit(id, body);
            }
        }
    }
    pub(crate) fn physics_id_at(&self, index: usize) -> Option<TaskId> {
        self.physics.all.0.get(index).copied().flatten()
    }
    pub(crate) fn physics_slot_count(&self) -> usize {
        self.physics.all.0.len()
    }
    pub fn child_task_slots(&self, id: TaskId) -> impl Iterator<Item = TaskId> + '_ {
        self.store
            .task_node(id)
            .into_iter()
            .flat_map(|task_node| task_node.child_task_slots.0.iter().flatten().copied())
    }
    pub fn iter(&self) -> impl Iterator<Item = (TaskId, &TaskData)> + '_ {
        self.store.slots.iter().enumerate().filter_map(|(slot, s)| {
            let node = s.task_node.as_ref().filter(|node| !node.task_removed)?;
            Some((
                TaskId {
                    slot,
                    generation: s.generation,
                },
                &node.data,
            ))
        })
    }
    pub fn physics(&self) -> impl Iterator<Item = (TaskId, &PhysicsObjectState)> + '_ {
        self.bodies(&self.physics.all)
    }
    pub(crate) fn fire_targets(&self) -> impl Iterator<Item = (TaskId, &PhysicsObjectState)> + '_ {
        self.bodies(&self.physics.fire_targets)
    }
    fn bodies<'a>(
        &'a self,
        list: &'a ChildList,
    ) -> impl Iterator<Item = (TaskId, &'a PhysicsObjectState)> {
        list.0
            .iter()
            .flatten()
            .filter_map(|&id| Some((id, self.get(id)?.physics_body()?)))
    }
    pub(crate) fn indices(&self, id: TaskId) -> [u32; 2] {
        let Some(layer) = self.store.task_node(id).and_then(|n| n.layer) else {
            return [u32::MAX; 2];
        };
        [
            self.physics.layers[usize::from(layer)].position(id),
            self.physics.all.position(id),
        ]
    }
    pub(crate) fn restore_indices(
        &mut self,
        id: TaskId,
        indices: [u32; 2],
        limit: usize,
    ) -> Option<()> {
        fn place(list: &mut ChildList, index: u32, limit: usize, id: TaskId) -> Option<()> {
            let index = usize::try_from(index).ok()?;
            if index >= limit {
                return None;
            }
            if list.0.len() <= index {
                list.0.resize(index + 1, None);
            }
            let slot = &mut list.0[index];
            if slot.is_some() {
                return None;
            }
            *slot = Some(id);
            Some(())
        }
        let layer = self.physics_body(id)?.layer;
        self.physics.needs_compaction = true;
        let layer_list = self.physics.layers.get_mut(usize::from(layer))?;
        place(layer_list, indices[0], limit, id)?;
        place(&mut self.physics.all, indices[1], limit, id)?;
        if PhysicsOrder::fire_target(layer) {
            place(&mut self.physics.fire_targets, indices[1], limit, id)?;
        }
        self.store.node_mut(id)?.layer = Some(layer);
        Some(())
    }

    /// Registration appends to the physics order even when the layer stays the same.
    pub(crate) fn register_in_physics_layer(&mut self, id: TaskId, layer: u8) {
        let Some(task_node) = self.store.node_mut(id) else {
            return;
        };
        if layer >= 32 {
            return;
        }
        if let Some(old) = task_node.layer.replace(layer) {
            self.physics.unlink(id, old)
        }
        self.physics.all.append(id);
        if PhysicsOrder::fire_target(layer) {
            self.physics.fire_targets.append(id);
        }
        self.physics.layers[usize::from(layer)].append(id);
    }
    /// The caller has already visited the children and emitted their removal events.
    pub(crate) fn retire_after_children(&mut self, id: TaskId) {
        let Some(task_node) = self.store.node_mut(id) else {
            return;
        };
        task_node.task_removed = true;
        let parent = task_node.parent;
        let keys = task_node.data.task_registration_keys();
        task_node.child_task_slots = ChildList::default();
        if let Some(layer) = task_node.layer {
            self.physics.unlink(id, layer)
        }
        self.store.has_removed = true;
        if let Some(ids) = self.registry.get_mut(&keys) {
            ids.retain(|&item| item != id);
            if ids.is_empty() {
                self.registry.remove(&keys);
            }
        }
        if let Some(owner) = parent.and_then(|p| self.store.node_mut(p)) {
            owner.child_task_slots.unlink(id)
        }
        if self.root == Some(id) {
            self.root = None
        }
    }
    pub(crate) fn complete_simulation_frame(&mut self) {
        self.store.sweep_removed_tasks();
        if !core::mem::take(&mut self.physics.needs_compaction) {
            return;
        }
        self.physics.all.compact();
        self.physics.fire_targets.compact();
        for list in &mut self.physics.layers {
            list.compact()
        }
    }
}
