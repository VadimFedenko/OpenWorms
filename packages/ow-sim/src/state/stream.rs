use super::{Faulted, RoundWorld};
use crate::{
    sync::{ByteSink, Checksum, HashSink, SerializedRoundState},
    tasks::{TaskData, TaskId},
};

impl RoundWorld {
    pub fn serialize_round_state(&self) -> Result<SerializedRoundState, Faulted> {
        if self.faulted {
            return Err(Faulted);
        }
        let mut output = SerializedRoundState::default();
        self.serialize(
            &mut output.checksummed_bytes,
            &mut output.non_checksummed_bytes,
        );
        Ok(output)
    }
    pub fn write_checksum_state(&self, out: &mut impl ByteSink) -> Result<(), Faulted> {
        if self.faulted {
            return Err(Faulted);
        }
        let mut stream = RecordDirection { out, count: 0 };
        self.serialize(&mut stream, &mut DiscardRecordBytes::default());
        Ok(())
    }
    pub fn checksum(&self) -> Result<Checksum, Faulted> {
        let mut sink = HashSink::default();
        self.write_checksum_state(&mut sink)?;
        Ok(self.state.landscape.contribution(
            sink.hash,
            self.state.round_initialization.rules.version.logic.0,
        ))
    }
    fn serialize(&self, checksummed: &mut impl ByteSink, auxiliary: &mut impl ByteSink) {
        let s = &self.state;
        let logic = s.round_initialization.rules.version.logic.0;
        self.write_round_header(logic, checksummed, auxiliary);
        self.write_task(self.tasks.root().unwrap(), logic, checksummed, auxiliary);
        if logic >= 497 {
            checksummed.dword(s.game_engine_speed_multiplier.raw().cast_unsigned())
        }
        if let Some(rubberworm_collision_pair_history) = &s.rubberworm_collision_pair_history {
            for &(a, b, x) in rubberworm_collision_pair_history {
                auxiliary.align(2);
                auxiliary.write(&a.to_le_bytes());
                auxiliary.write(&b.to_le_bytes());
                auxiliary.dword(x)
            }
        }
    }
    fn write_round_header(
        &self,
        logic: i32,
        checksummed: &mut impl ByteSink,
        auxiliary: &mut impl ByteSink,
    ) {
        let s = &self.state;
        for word in [
            2048,
            s.frame.0.cast_signed(),
            i32::from(s.turn_control.frame_in_progress),
            s.turn_control.round_elapsed_ms.0,
            s.turn_control.total_active_turn_time_ms.0,
            s.turn_control.turn_resolution_delay_frames.0,
            s.water_surface_y_px,
            s.bounds.bottom_despawn_y,
            s.initial_water_surface_y_px,
            i32::from(s.turn_control.worm_selection_enabled_this_turn),
            s.turn_control.damage_multiplier.cast_signed(),
            s.turn_control.gravity_percentage,
            s.team_health_bar_peak_energy,
            s.turn_control.team_taking_turn.0,
        ] {
            checksummed.dword(word.cast_unsigned());
        }
        s.handles.write(checksummed);
        s.random.write(checksummed, logic);
        s.teams.write(
            checksummed,
            logic >= 301
                && !s
                    .round_initialization
                    .omit_alliance_turn_counts_from_snapshot,
        );
        checksummed.write(b"!");
        for value in [s.water_surface_y_px, s.gravity.raw(), s.wind.raw()] {
            checksummed.dword(value.cast_unsigned())
        }
        for threshold in s.collision_stop_thresholds {
            auxiliary.dword(threshold.raw().cast_unsigned())
        }
    }
    fn write_task(
        &self,
        id: TaskId,
        logic: i32,
        checksummed: &mut impl ByteSink,
        auxiliary: &mut impl ByteSink,
    ) {
        let task = self.tasks.get(id).unwrap();
        let [kind, key] = task.task_registration_keys();
        let tag = task.native_class_code();
        checksummed.write(&[tag, 1, tag, kind, key]);
        for child in self.tasks.child_task_slots(id) {
            self.write_task(child, logic, checksummed, auxiliary)
        }
        checksummed.write(&[0]);
        match task {
            TaskData::RoundManagerState => self.state.turn.write_body(logic, checksummed),
            TaskData::Team(team) => self.state.teams.roster[usize::from(*team - 1)].write_body(
                *team,
                logic,
                checksummed,
                auxiliary,
            ),
            TaskData::Worm(w) => {
                w.write_body(logic, self.tasks.indices(id), checksummed, auxiliary)
            }
            TaskData::Object(o) => {
                o.write_body(logic, self.tasks.indices(id), checksummed, auxiliary)
            }
        }
    }
}
// Alignment is relative to the record, even when appended after a file header.
struct RecordDirection<'a, S> {
    out: &'a mut S,
    count: usize,
}
impl<S: ByteSink> ByteSink for RecordDirection<'_, S> {
    fn position(&self) -> usize {
        self.count
    }
    fn write(&mut self, bytes: &[u8]) {
        self.out.write(bytes);
        self.count += bytes.len()
    }
}
#[derive(Default)]
struct DiscardRecordBytes(usize);
impl ByteSink for DiscardRecordBytes {
    fn position(&self) -> usize {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        self.0 += bytes.len()
    }
}

use super::ReloadError;

pub(crate) struct Reader<'a> {
    remaining: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    pub(crate) fn new(bytes: &'a [u8]) -> Self {
        Self {
            remaining: bytes,
            position: 0,
        }
    }

    pub(crate) fn take(&mut self, count: usize) -> Result<&'a [u8], ReloadError> {
        let (head, tail) = self
            .remaining
            .split_at_checked(count)
            .ok_or(ReloadError::InvalidRecord)?;
        self.remaining = tail;
        self.position += count;
        Ok(head)
    }

    pub(crate) fn bytes<const N: usize>(&mut self) -> Result<[u8; N], ReloadError> {
        Ok(self.take(N)?.try_into().unwrap())
    }

    pub(crate) fn expect(&mut self, expected: &[u8]) -> Result<(), ReloadError> {
        if self.take(expected.len())? == expected {
            Ok(())
        } else {
            Err(ReloadError::InvalidRecord)
        }
    }

    pub(crate) fn align(&mut self, quantum: usize) -> Result<(), ReloadError> {
        self.expect(&[0xff; 3][..self.position.wrapping_neg() & (quantum - 1)])
    }

    pub(crate) fn word(&mut self) -> Result<u32, ReloadError> {
        self.align(4)?;
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    pub(crate) fn int(&mut self) -> Result<i32, ReloadError> {
        Ok(self.word()?.cast_signed())
    }

    pub(crate) fn fixed(&mut self) -> Result<ow_types::Fix16, ReloadError> {
        Ok(ow_types::Fix16::from_raw(self.int()?))
    }

    pub(crate) fn boolean(&mut self) -> Result<bool, ReloadError> {
        Self::bool_word(self.word()?)
    }

    pub(crate) fn bool_word(word: u32) -> Result<bool, ReloadError> {
        match word {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(ReloadError::InvalidRecord),
        }
    }

    pub(crate) fn narrow<T: TryFrom<u32>>(&mut self) -> Result<T, ReloadError> {
        T::try_from(self.word()?).map_err(|_| ReloadError::InvalidRecord)
    }

    pub(crate) fn words<const N: usize>(&mut self) -> Result<[u32; N], ReloadError> {
        let mut words = [0; N];
        for word in &mut words {
            *word = self.word()?;
        }
        Ok(words)
    }

    pub(crate) fn ints<const N: usize>(&mut self) -> Result<[i32; N], ReloadError> {
        Ok(self.words::<N>()?.map(u32::cast_signed))
    }

    pub(crate) fn limited_count<T: Ord + TryFrom<u32>>(
        &mut self,
        max: T,
    ) -> Result<T, ReloadError> {
        let count = self.narrow()?;
        if count <= max {
            Ok(count)
        } else {
            Err(ReloadError::InvalidRecord)
        }
    }

    pub(crate) fn require_end(self) -> Result<(), ReloadError> {
        if self.remaining.is_empty() {
            Ok(())
        } else {
            Err(ReloadError::InvalidRecord)
        }
    }
}
