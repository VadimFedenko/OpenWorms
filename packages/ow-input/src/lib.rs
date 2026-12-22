// SPDX-License-Identifier: 0BSD
//! Ordered delivery of simulation commands from ow-controls, playback and remote peers.
//! Sources own framing and validation. Use InputStream for ready ticks.
//! Each world has its own queue. Checkpoint the queue together with the world.
#![no_std]
extern crate alloc;
use alloc::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    vec::Vec,
};
use ow_sim::{EventSink, FrameContext, RoundWorld, StepError, StepInput, StepResult};
use ow_types::GameInputEvent as Event;

/// Sources may retain metadata such as recording offsets alongside events.
pub trait Command: Copy {
    fn event(self) -> Event;
}
impl Command for Event {
    fn event(self) -> Event {
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueError {
    Pending,
    WrongBatch,
    InvalidConsumption { offered: usize, consumed: usize },
}

#[derive(Clone, Debug)]
pub struct Batch<C> {
    owner: Arc<()>,
    sequence: usize,
    returned: usize,
    commands: Vec<C>,
    actions: Vec<Event>,
}
impl<C> Batch<C> {
    pub fn sequence(&self) -> usize {
        self.sequence
    }
    pub fn returned_prefix_len(&self) -> usize {
        self.returned
    }
    pub fn commands(&self) -> &[C] {
        &self.commands
    }
    pub fn input(&self, context: FrameContext) -> StepInput<'_> {
        StepInput {
            context,
            actions: &self.actions,
        }
    }
    pub fn run(
        &self,
        world: &mut RoundWorld,
        context: FrameContext,
        events: &mut impl EventSink,
    ) -> Result<StepResult, StepError> {
        world.step(self.input(context), events)
    }
}

#[derive(Clone, Debug)]
pub struct CommandQueue<C = Event> {
    pending: VecDeque<C>,
    returned: usize,
    owner: Arc<()>,
    sequence: usize,
    outstanding: bool,
    commands: Vec<C>,
    actions: Vec<Event>,
}
impl<C> Default for CommandQueue<C> {
    fn default() -> Self {
        Self {
            pending: VecDeque::new(),
            returned: 0,
            owner: Arc::new(()),
            sequence: 0,
            outstanding: false,
            commands: Vec::new(),
            actions: Vec::new(),
        }
    }
}
impl<C: Command> CommandQueue<C> {
    pub fn push(&mut self, command: C) {
        self.pending.push_back(command)
    }
    pub fn len(&self) -> usize {
        self.pending.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }
    pub fn outstanding(&self) -> bool {
        self.outstanding
    }
    pub fn pending(&self) -> impl Iterator<Item = &C> {
        self.pending.iter()
    }
    /// Discard source-specific markers before offering a final batch.
    pub fn retain(&mut self, mut keep: impl FnMut(&C) -> bool) {
        let mut i = 0;
        let mut returned = 0;
        self.pending.retain(|c| {
            let yes = keep(c);
            if yes && i < self.returned {
                returned += 1;
            }
            i += 1;
            yes
        });
        self.returned = returned;
    }
    /// Offer through the first matching boundary, inclusive. An empty tick
    /// is meaningful and distinct from a missing tick.
    pub fn offer_until(&mut self, mut end: impl FnMut(&C) -> bool) -> Result<Batch<C>, QueueError> {
        if self.outstanding {
            return Err(QueueError::Pending);
        }
        let mut commands = core::mem::take(&mut self.commands);
        let mut actions = core::mem::take(&mut self.actions);
        while let Some(c) = self.pending.pop_front() {
            commands.push(c);
            actions.push(c.event());
            if end(&c) {
                break;
            }
        }
        let returned = self.returned.min(commands.len());
        self.returned -= returned;
        // A fork can finish its inherited offer. Later offers belong only
        // to the branch that created them, even at identical sequence numbers.
        Arc::make_mut(&mut self.owner);
        self.outstanding = true;
        Ok(Batch {
            owner: self.owner.clone(),
            sequence: self.sequence,
            returned,
            commands,
            actions,
        })
    }
    pub fn complete(&mut self, batch: &Batch<C>, consumed: usize) -> Result<(), QueueError> {
        if !self.outstanding
            || batch.sequence != self.sequence
            || !Arc::ptr_eq(&batch.owner, &self.owner)
        {
            return Err(QueueError::WrongBatch);
        }
        let tail = batch
            .commands
            .get(consumed..)
            .ok_or(QueueError::InvalidConsumption {
                offered: batch.commands.len(),
                consumed,
            })?;
        for &c in tail.iter().rev() {
            self.pending.push_front(c);
        }
        self.returned += tail.len();
        self.sequence += 1;
        self.outstanding = false;
        Ok(())
    }
    pub fn recycle(&mut self, mut batch: Batch<C>) {
        batch.commands.clear();
        batch.actions.clear();
        self.commands = batch.commands;
        self.actions = batch.actions;
    }
}

/// A ready frame from a live player, a shot review, or an ordered remote stream.
#[derive(Clone, Debug, Default)]
pub struct InputStream(CommandQueue);
impl InputStream {
    pub fn step(
        &mut self,
        world: &mut RoundWorld,
        actions: &[Event],
        context: FrameContext,
        events: &mut impl EventSink,
    ) -> Result<StepResult, StepError> {
        for &action in actions {
            self.0.push(action);
        }
        let batch = self
            .0
            .offer_until(|_| false)
            .expect("synchronous input stream");
        let result = batch.run(world, context, events);
        self.0
            .complete(&batch, result.as_ref().map_or(0, |r| r.consumed))
            .expect("simulation consumed more than offered");
        self.0.recycle(batch);
        result
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TickError {
    Late,
    Duplicate,
    TooFarAhead,
}

/// Buffer one validated, authoritative batch per tick. The host must check
/// sender rights, command types and packet sizes before calling insert.
pub struct TickBuffer {
    next: u64,
    max_ahead: u64,
    frames: BTreeMap<u64, Vec<Event>>,
}
impl TickBuffer {
    pub fn new(first: u64, max_ahead: u64) -> Self {
        Self {
            next: first,
            max_ahead,
            frames: BTreeMap::new(),
        }
    }
    pub fn next_tick(&self) -> u64 {
        self.next
    }
    pub fn insert(&mut self, tick: u64, actions: Vec<Event>) -> Result<(), TickError> {
        let ahead = tick.checked_sub(self.next).ok_or(TickError::Late)?;
        if ahead > self.max_ahead || tick == u64::MAX {
            return Err(TickError::TooFarAhead);
        }
        let alloc::collections::btree_map::Entry::Vacant(slot) = self.frames.entry(tick) else {
            return Err(TickError::Duplicate);
        };
        slot.insert(actions);
        Ok(())
    }
    /// None means wait. An empty vector still advances one tick.
    pub fn pop_ready(&mut self) -> Option<Vec<Event>> {
        let actions = self.frames.remove(&self.next)?;
        self.next += 1;
        Some(actions)
    }
}
