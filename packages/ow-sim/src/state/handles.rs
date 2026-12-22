use super::{ReloadError, stream::Reader};
use crate::sync::ByteSink;
use alloc::{vec, vec::Vec};

#[derive(Clone)]
pub struct ObjectHandleTable {
    free: Vec<u32>,
    free_handle_count: usize,
    slots: Vec<u32>,
    active_handle_count: usize,
    recency_ranks: Vec<u32>,
}
impl ObjectHandleTable {
    pub fn new(logic: i32) -> Self {
        let capacity = if logic >= 60 { 1024usize } else { 256 };
        Self {
            free: (0..u32::try_from(capacity).unwrap()).collect(),
            free_handle_count: capacity,
            slots: vec![0; capacity],
            active_handle_count: 0,
            recency_ranks: vec![u32::MAX; capacity],
        }
    }
    /// Allocate a free native handle, or return -1 when the table is full.
    pub fn take(&mut self) -> i32 {
        if self.free_handle_count == 0 {
            return -1;
        }
        self.free_handle_count -= 1;
        let slot = self.free[self.free_handle_count];
        self.recency_ranks[usize::try_from(slot).unwrap()] =
            u32::try_from(self.active_handle_count).unwrap();
        self.slots[self.active_handle_count] = slot;
        self.active_handle_count += 1;
        slot.cast_signed()
    }
    pub fn release(&mut self, slot: i32) {
        let Some(index) = self.slots[..self.active_handle_count]
            .iter()
            .position(|&s| s == slot.cast_unsigned())
        else {
            return;
        };
        let previous_rank = core::mem::replace(
            &mut self.recency_ranks[usize::try_from(slot).unwrap()],
            u32::MAX,
        );
        self.active_handle_count -= 1;
        self.slots[index] = self.slots[self.active_handle_count];
        self.free[self.free_handle_count] = slot.cast_unsigned();
        self.free_handle_count += 1;
        for &idx in &self.slots[..self.active_handle_count] {
            let a = &mut self.recency_ranks[usize::try_from(idx).unwrap()];
            if *a > previous_rank {
                *a -= 1;
            }
        }
    }
    pub fn touch(&mut self, slot: i32) {
        let touched_rank = if slot < 0 {
            if self.free.len() > 256 || self.active_handle_count == 0 {
                return;
            }
            u32::try_from(self.active_handle_count).unwrap()
        } else {
            let Some(&v) = self.recency_ranks.get(usize::try_from(slot).unwrap()) else {
                return;
            };
            if v == 0 {
                return;
            }
            v
        };
        for &idx in &self.slots[..self.active_handle_count] {
            let x = &mut self.recency_ranks[usize::try_from(idx).unwrap()];
            if *x < touched_rank {
                *x += 1;
            }
        }
        if let Ok(idx) = usize::try_from(slot) {
            self.recency_ranks[idx] = 0
        } else {
            self.active_handle_count = 0
        }
    }
    pub(super) fn read(out: &mut Reader<'_>, logic: i32) -> Result<Self, ReloadError> {
        let mut result = Self::new(logic);
        let capacity = result.free.len();
        for n in &mut result.free {
            *n = out.word()?;
        }
        result.free_handle_count = out.limited_count(capacity)?;
        for n in &mut result.slots {
            *n = out.word()?;
        }
        result.active_handle_count = out.limited_count(capacity)?;
        for n in &mut result.recency_ranks {
            *n = out.word()?;
        }
        // Unused entries are retained by the native writer; only live lists are indexed.
        let mut seen_handles = vec![false; capacity];
        for &idx in result.free[..result.free_handle_count]
            .iter()
            .chain(&result.slots[..result.active_handle_count])
        {
            let idx = usize::try_from(idx).map_err(|_| ReloadError::InvalidRecord)?;
            if core::mem::replace(
                seen_handles
                    .get_mut(idx)
                    .ok_or(ReloadError::InvalidRecord)?,
                true,
            ) {
                return Err(ReloadError::InvalidRecord);
            }
        }
        Ok(result)
    }

    pub fn write(&self, out: &mut impl ByteSink) {
        for (values, count) in [
            (&self.free, self.free_handle_count),
            (&self.slots, self.active_handle_count),
        ] {
            for &n in values {
                out.dword(n)
            }
            out.dword(u32::try_from(count).unwrap());
        }
        for &rank in &self.recency_ranks {
            out.dword(rank)
        }
    }
}
