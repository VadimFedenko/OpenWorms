// SPDX-License-Identifier: 0BSD
use alloc::vec::Vec;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeightedChoices {
    entries: Vec<(i32, i32)>,
}

impl WeightedChoices {
    /// Creates equally weighted keys from packed initial placement coordinates.
    pub fn from_positions(points: &[(i32, i32)]) -> Self {
        let mut choices = Self::default();
        for &(x, y) in points {
            let key = x.wrapping_shl(16).wrapping_add(y);
            if choices.entries.len() < 600 && !choices.entries.iter().any(|&(k, _)| k == key) {
                choices.entries.push((key, 1));
            }
        }
        choices
    }

    pub(crate) fn add_weighted(&mut self, key: i32, weight: i32) {
        if weight > 0 {
            self.entries.push((key, weight));
        }
    }

    pub(crate) fn entries(&self) -> &[(i32, i32)] {
        &self.entries
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn first(&self) -> Option<i32> {
        self.entries.first().map(|&(key, _)| key)
    }
    pub fn last(&self) -> Option<i32> {
        self.entries.last().map(|&(key, _)| key)
    }

    pub fn remove(&mut self, key: i32) -> bool {
        if let Some(index) = self.entries.iter().position(|&(k, _)| k == key) {
            self.entries.remove(index);
            true
        } else {
            false
        }
    }

    pub fn pick(&self, roll: u32) -> Option<i32> {
        pick_weighted(&self.entries, roll)
    }
}

pub(crate) fn pick_weighted<Key: Copy>(entries: &[(Key, i32)], roll: u32) -> Option<Key> {
    let target = (roll & 0xffff).cast_signed();
    let total = entries
        .iter()
        .fold(0_i32, |sum, &(_, weight)| sum.wrapping_add(weight));
    let mut accumulated_weight = 0_i32;
    for &(key, weight) in entries {
        accumulated_weight = accumulated_weight.wrapping_add(weight);
        // Keep the original signed 16.16 bound and its truncation.
        let bound = accumulated_weight.wrapping_shl(16).checked_div(total)?;
        if target < bound {
            return Some(key);
        }
    }
    None
}
