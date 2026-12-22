// SPDX-License-Identifier: 0BSD

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LinearCongruentialRng(u32);

impl LinearCongruentialRng {
    pub const fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub const fn state(self) -> u32 {
        self.0
    }

    #[allow(clippy::should_implement_trait)]
    pub const fn next(&mut self) -> u32 {
        self.0 = lcg_step(self.0);
        self.0
    }
}

pub const fn lcg_step(state: u32) -> u32 {
    state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GameLogicRng(u32);

impl GameLogicRng {
    pub const fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub const fn state(self) -> u32 {
        self.0
    }

    pub const fn next(&mut self, frame: u32) -> u32 {
        self.0 = lcg_step(self.0.wrapping_add(frame));
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CrtRand15(u32);

impl Default for CrtRand15 {
    fn default() -> Self {
        Self::new(1)
    }
}

impl CrtRand15 {
    pub const fn new(seed: u32) -> Self {
        Self(seed)
    }

    pub const fn state(self) -> u32 {
        self.0
    }

    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> i32 {
        self.0 = self.0.wrapping_mul(214_013).wrapping_add(2_531_011);
        i32::try_from((self.0 >> 16) & 0x7fff).expect("15-bit draw")
    }
}

/// Two successive 15-bit draws form the high and low words of a setup seed.
pub fn advance_setup_seed(seed: u32) -> u32 {
    let mut random = CrtRand15::new(seed);
    let hi = random.next().cast_unsigned();
    let lo = random.next().cast_unsigned();
    (hi << 16) | lo
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DualRng {
    pub game: GameLogicRng,
    pub effects: LinearCongruentialRng,
}

impl DualRng {
    pub const fn new(game: u32, effects: u32) -> Self {
        Self {
            game: GameLogicRng::new(game),
            effects: LinearCongruentialRng::new(effects),
        }
    }
}
