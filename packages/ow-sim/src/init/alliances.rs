use super::{PresetWeaponStock, RoundInitialization, RoundSetupRequest, StartError};
pub use ow_math::advance_setup_seed as roll;

#[derive(Clone, Debug)]
pub struct AlliedColourGroup {
    pub first_turn_team: i8,
    pub ammo: [i16; 71],
    pub delays: [i16; 71],
}

impl Default for AlliedColourGroup {
    fn default() -> Self {
        Self {
            first_turn_team: 0,
            ammo: [0; 71],
            delays: [0; 71],
        }
    }
}

fn draw(seed: &mut u32, n: usize) -> i8 {
    let choice = *seed % u32::try_from(n).expect("at most six teams");
    *seed = roll(*seed);
    i8::try_from(choice).unwrap()
}

// Scheme order differs from inventory order. Slots 45..63 are super weapons.
const WEAPON_TO_SCHEME_SLOT: [usize; 68] = [
    0, 0, 1, 2, 32, 36, 3, 4, 7, 20, 49, 9, 8, 10, 11, 12, 16, 17, 18, 60, 19, 28, 15, 29, 37, 37,
    38, 13, 14, 62, 47, 57, 21, 22, 23, 30, 48, 24, 26, 25, 27, 50, 46, 34, 31, 56, 58, 6, 5, 51,
    61, 52, 33, 35, 59, 54, 63, 0, 0, 55, 45, 53, 39, 40, 42, 41, 43, 44,
];
pub(crate) fn weapon_scheme_record_offset(kind: usize) -> usize {
    36 + 4 * WEAPON_TO_SCHEME_SLOT[kind]
}

fn preset_weapon_stock(req: &RoundSetupRequest, kind: usize) -> Option<&PresetWeaponStock> {
    let weapon = i32::try_from(kind).ok()?;
    req.preset_weapon_stock
        .iter()
        .find(|row| row.weapon.0 == weapon)
}

fn initial_weapon_delays(req: &RoundSetupRequest, s: &[u8; 402], logic: i32) -> [i16; 71] {
    core::array::from_fn(|kind| {
        if matches!(kind, 0 | 57 | 58 | 68..) {
            return 0;
        }
        if let Some(row) = preset_weapon_stock(req, kind)
            && row.delay_override != 0
        {
            return i16::from(row.delay_override);
        }
        match kind {
            41 if logic < 53 => 0,
            62..=66 if logic < 92 => 0,
            67 if logic < 420 => 0,
            _ => {
                let delay = i16::from(s[weapon_scheme_record_offset(kind) + 2].cast_signed());
                delay - i16::from(delay < 0 && logic >= 406)
            }
        }
    })
}

fn grant(row: &mut AlliedColourGroup, req: &RoundSetupRequest, scheme: &[u8; 402]) {
    for (kind, ammo) in row.ammo.iter_mut().enumerate().take(68).skip(1) {
        match kind {
            57 | 58 => *ammo = -1,
            25 => {}
            _ if *ammo != -1 || WEAPON_TO_SCHEME_SLOT[kind] >= 45 => {
                let amount = scheme[weapon_scheme_record_offset(kind)];
                *ammo = if amount == 10 {
                    -1
                } else {
                    ammo.wrapping_add(i16::from(amount.cast_signed()))
                };
            }
            _ => {}
        }
        if *ammo != -1
            && let Some(stock) = preset_weapon_stock(req, kind)
        {
            *ammo = if stock.ammo_bonus_or_preset_unlimited == 10 {
                -2
            } else {
                ammo.wrapping_add(i16::from(stock.ammo_bonus_or_preset_unlimited))
            };
        }
    }
}

fn first_name(bytes: &[u8]) -> &[u8] {
    ow_types::bytes_before_nul(&bytes[..bytes.len().min(17)])
}

impl RoundInitialization {
    pub(super) fn fill_alliances(&mut self, req: &RoundSetupRequest) -> Result<(), StartError> {
        let count = self.teams.number_of_alliances;
        let mode = req.alliances.previous_round_count_or_legacy_selector;
        if matches!(mode, 0 | u16::MAX) {
            if count == 0 {
                return Err(StartError::MissingAlliedTeams);
            }
            self.initial_alliance = draw(&mut self.setup_random_seed, count);
            for (i, row) in self.alliances[..count].iter_mut().enumerate() {
                let n = self
                    .teams
                    .roster
                    .iter()
                    .filter(|t| t.alliance_index == i)
                    .count();
                row.first_turn_team = draw(&mut self.setup_random_seed, n);
            }
        }
        if mode != 0 {
            self.initial_alliance = req.alliances.starting_alliance_index;
            for (row, (first, stock)) in self.alliances[..count].iter_mut().zip(&req.alliances.rows)
            {
                row.first_turn_team = *first;
                if let Some(ammo) = stock {
                    row.ammo = *ammo
                }
            }
            if req.session.replay_header_version >= 12
                && (-1..=1).contains(&req.session.logic.0)
                && self.scheme[9] != 0
                && let Some(select) = req.alliances.worm_selection_mode
            {
                self.rules.base.worm_selection_mode = select;
            }
        }
        let v = self.rules.version.logic.0;
        let delays = initial_weapon_delays(req, &self.scheme, v);
        for row in &mut self.alliances {
            row.delays = delays;
        }
        let mut teams_per_alliance = [0i8; 6];
        for team in &self.teams.roster {
            if team.non_playing_team_flag != 0 {
                continue;
            }
            let i = team.alliance_index;
            let row = &mut self.alliances[i];
            if v < 14 && self.scheme[8] == 0 {
                row.ammo.fill(0)
            }
            if self.scheme[8] == 2 && mode != 0 {
                continue;
            }
            if v < 18 || teams_per_alliance[i] == 0 {
                grant(row, req, &self.scheme)
            }
            if self.scheme[0x22] == 1 && (v < 21 || teams_per_alliance[i] == row.first_turn_team) {
                let weapon = req
                    .teams
                    .iter()
                    .flatten()
                    .find(|t| first_name(&t.name) == first_name(&team.name))
                    .and_then(|t| usize::try_from(t.special_team_weapon).ok())
                    .filter(|&w| w < 8);
                if let Some(w) = weapon {
                    let id = [44, 26, 53, 4, 5, 52, 43, 24][w];
                    let bonus = if v < -2 {
                        [1, 3, 1, 1, 1, 3, 1, 1]
                    } else {
                        [1, 3, 1, 2, 1, 2, 1, 1]
                    };
                    row.ammo[id] = row.ammo[id].wrapping_add(bonus[w]);
                }
            }
            teams_per_alliance[i] += 1;
        }
        self.round_number = u32::from(mode) + 1;
        self.game_logic_seed = self.setup_random_seed;
        self.setup_random_seed = roll(self.game_logic_seed);
        Ok(())
    }
}
