// SPDX-License-Identifier: 0BSD
//! One movable body. Only live queries can update the world contact cache.
use super::{Fix16, PhysicsObjectState, RoundSimulationState, TaskId, TaskTree, collision};

pub(super) trait Motion {
    fn world(&self) -> &RoundSimulationState;
    fn body(&self) -> &PhysicsObjectState;
    fn world_and_body_mut(&mut self) -> (&RoundSimulationState, &mut PhysicsObjectState);
    fn body_mut(&mut self) -> &mut PhysicsObjectState {
        self.world_and_body_mut().1
    }
    fn collision(&mut self, x: Fix16, y: Fix16) -> Option<TaskId>;
}

pub(super) struct Live<'a> {
    state: &'a mut RoundSimulationState,
    tasks: &'a mut TaskTree,
    id: TaskId,
}

impl<'a> Live<'a> {
    pub(super) fn new(
        state: &'a mut RoundSimulationState,
        tasks: &'a mut TaskTree,
        id: TaskId,
    ) -> Option<Self> {
        tasks.physics_body(id)?;
        Some(Self { state, tasks, id })
    }
}

impl Motion for Live<'_> {
    fn world(&self) -> &RoundSimulationState {
        self.state
    }
    fn body(&self) -> &PhysicsObjectState {
        self.tasks.physics_body(self.id).expect("live motion body")
    }
    fn world_and_body_mut(&mut self) -> (&RoundSimulationState, &mut PhysicsObjectState) {
        (
            self.state,
            self.tasks
                .physics_body_mut(self.id)
                .expect("live motion body"),
        )
    }
    fn collision(&mut self, x: Fix16, y: Fix16) -> Option<TaskId> {
        collision::query_collision_position(self.state, self.tasks, self.id, x, y)
    }
}

pub(super) struct Prediction<'a> {
    pub state: &'a RoundSimulationState,
    pub tasks: &'a TaskTree,
    pub id: TaskId,
    pub entity: PhysicsObjectState,
}

impl Motion for Prediction<'_> {
    fn world(&self) -> &RoundSimulationState {
        self.state
    }
    fn body(&self) -> &PhysicsObjectState {
        &self.entity
    }
    fn world_and_body_mut(&mut self) -> (&RoundSimulationState, &mut PhysicsObjectState) {
        (self.state, &mut self.entity)
    }
    fn collision(&mut self, x: Fix16, y: Fix16) -> Option<TaskId> {
        collision::query_body(self.state, self.tasks, self.id, &self.entity, x, y)
    }
}
