use super::{ReloadError, stream::Reader};
use crate::{init::BaseScheme, sync::ByteSink};
use alloc::vec::Vec;
use ow_math::{DualRng, LinearCongruentialRng};

/// A stored selection bag has 100 token slots and an active count. The inactive
/// tail still contributes to the state and can contain zero-valued tokens.
pub(super) fn read_selection_bag(input: &mut Reader<'_>) -> Result<(Vec<u32>, usize), ReloadError> {
    let words = input.words::<100>()?;
    let active = input.limited_count(words.len())?;
    let retained = words
        .iter()
        .rposition(|&word| word != 0)
        .map_or(0, |i| i + 1);
    Ok((words[..active.max(retained)].to_vec(), active))
}

#[derive(Clone, Default)]
pub struct RandomSelectionBag {
    tokens: Vec<u32>,
    active_len: usize,
}
impl RandomSelectionBag {
    pub fn add(&mut self, token: u32, copies: u8) {
        let size = self.tokens.len() + usize::from(copies);
        if size <= 100 {
            self.tokens.resize(size, token);
            self.active_len = size
        }
    }
    fn write(&self, out: &mut impl ByteSink) {
        for &token in &self.tokens {
            out.dword(token)
        }
        out.write(&[0; 400][4 * self.tokens.len()..]);
        out.dword(u32::try_from(self.active_len).unwrap());
    }
}

#[derive(Clone)]
pub struct RoundGlobalState {
    pub sheep_heaven_enabled: u8,
    pub god_worms_enabled: u8,
    pub blood_enabled: u8,
    pub round_end_result_code: u32,
    pub earthquake_impulse_amplitude: i32,
    pub earthquake_source_team: ow_types::TeamNumber,
    pub suppress_grouped_camera_tracking_for_global_weapon_event: u32,
    pub rng_streams: DualRng,
    pub initial_placement_rng: LinearCongruentialRng,
    pub rng_selection_bags: [RandomSelectionBag; 10],
    /// Displayed team health-bar fractions in 16.16 units, relative to the highest team energy.
    pub team_health_bar_fractions: [i32; 6],
    pub team_health_bar_targets: [i32; 6],
}
impl RoundGlobalState {
    /// A draw replaces the token with the last live token. Both inactive tails
    /// participate in synchronization, even immediately after a refill.
    pub fn choose_from_shuffle_bag(&mut self, pair: usize, roll: u16) -> Option<u32> {
        let [live, used] = self
            .rng_selection_bags
            .get_mut(pair.checked_mul(2)?..)?
            .first_chunk_mut::<2>()?;
        let i = usize::from(roll).checked_rem(live.active_len)?;
        let value = live.tokens[i];
        live.active_len -= 1;
        live.tokens[i] = live.tokens[live.active_len];
        if used.active_len == used.tokens.len() {
            used.tokens.push(value)
        } else {
            used.tokens[used.active_len] = value
        }
        used.active_len += 1;
        if live.active_len == 0 {
            live.tokens[..used.active_len].copy_from_slice(&used.tokens[..used.active_len]);
            live.active_len = used.active_len;
            used.active_len = 0;
        }
        Some(value)
    }
    pub fn new(seed: u32, teams: usize, base: &mut BaseScheme) -> Self {
        let mut rng_selection_bags: [RandomSelectionBag; 10] = Default::default();
        rng_selection_bags[0].add(0, 5);
        rng_selection_bags[0].add(1, 1);
        let mut remaining = 100u8;
        for category_weight in &mut base.effective_crate_category_weights[..3] {
            *category_weight = (*category_weight).min(remaining);
            remaining -= *category_weight;
        }
        if !base.has_explicit_no_crate_probability {
            base.effective_crate_category_weights[3] = remaining
        } else if base.effective_crate_category_weights[3] > remaining {
            base.effective_crate_category_weights[3] = 0
        }
        for (id, category_weight) in [1, 2, 4, 0]
            .into_iter()
            .zip(base.effective_crate_category_weights)
        {
            rng_selection_bags[6].add(id, category_weight)
        }
        for id in 0..2 {
            rng_selection_bags[2].add(id, 1)
        }
        for id in 0..4 {
            rng_selection_bags[8].add(id, 1)
        }
        let mut team_health_bar_fractions = [0; 6];
        team_health_bar_fractions[..teams].fill(65536);
        Self {
            sheep_heaven_enabled: base.sheep_heaven_enabled,
            god_worms_enabled: base.god_worms_enabled,
            blood_enabled: base.blood_enabled,
            round_end_result_code: 0,
            earthquake_impulse_amplitude: 0,
            earthquake_source_team: ow_types::TeamNumber(0),
            suppress_grouped_camera_tracking_for_global_weapon_event: 0,
            rng_streams: DualRng::new(seed, seed),
            initial_placement_rng: LinearCongruentialRng::new(seed),
            rng_selection_bags,
            team_health_bar_fractions,
            team_health_bar_targets: team_health_bar_fractions,
        }
    }

    pub(super) fn read(
        h: &mut Reader<'_>,
        v: i32,
        initial_placement_rng: LinearCongruentialRng,
    ) -> Result<Self, ReloadError> {
        let mut rng_selection_bags: [RandomSelectionBag; 10] = Default::default();
        for bag in &mut rng_selection_bags {
            let (tokens, active_len) = read_selection_bag(h)?;
            *bag = RandomSelectionBag { tokens, active_len };
        }
        for [live, used] in rng_selection_bags.as_chunks_mut::<2>().0 {
            let capacity = live.active_len + used.active_len;
            if capacity > 100 {
                return Err(ReloadError::InvalidRecord);
            }
            live.tokens.resize(live.tokens.len().max(capacity), 0);
        }
        Ok(Self {
            sheep_heaven_enabled: h.narrow()?,
            god_worms_enabled: h.narrow()?,
            blood_enabled: h.narrow()?,
            earthquake_impulse_amplitude: h.int()?,
            earthquake_source_team: ow_types::TeamNumber(if v >= 101 { h.int()? } else { 0 }),
            suppress_grouped_camera_tracking_for_global_weapon_event: h.word()?,
            rng_streams: DualRng::new(h.word()?, h.word()?),
            team_health_bar_fractions: h.ints()?,
            team_health_bar_targets: h.ints()?,
            round_end_result_code: h.word()?,
            rng_selection_bags,
            initial_placement_rng,
        })
    }

    pub fn write(&self, out: &mut impl ByteSink, v: i32) {
        for bag in &self.rng_selection_bags {
            bag.write(out)
        }
        for b in [
            self.sheep_heaven_enabled,
            self.god_worms_enabled,
            self.blood_enabled,
        ] {
            out.dword(b.into())
        }
        out.dword(self.earthquake_impulse_amplitude.cast_unsigned());
        if v >= 101 {
            out.dword(self.earthquake_source_team.0.cast_unsigned())
        }
        out.dword(self.suppress_grouped_camera_tracking_for_global_weapon_event);
        out.dword(self.rng_streams.game.state());
        out.dword(self.rng_streams.effects.state());
        for &x in self
            .team_health_bar_fractions
            .iter()
            .chain(&self.team_health_bar_targets)
        {
            out.dword(x.cast_unsigned())
        }
        out.dword(self.round_end_result_code);
    }
}
