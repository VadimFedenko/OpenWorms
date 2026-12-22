// SPDX-License-Identifier: 0BSD
// Keep every word for snapshots, including unused fields and unknown effect types.
#[derive(Clone, Copy, Debug)]
pub(crate) struct SecondaryEffect(pub(super) [i32; 7]);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EffectKind {
    None,
    Cluster,
    Fire,
    DeferredCluster,
}

pub(crate) struct FireSpread {
    pub lifetime_ms: i32,
    pub interval_ms: i32,
    pub generations: i32,
    pub persists_between_turns: i32,
}

pub(super) struct Fragments {
    pub count: i32,
    pub speed_percent: i32,
    pub speed_variation_percent: i32,
    pub direction_degrees: i32,
    pub spread_degrees: i32,
}

impl SecondaryEffect {
    pub(crate) fn kind(self) -> EffectKind {
        match self.0[0] {
            1 => EffectKind::Cluster,
            2 => EffectKind::Fire,
            3 => EffectKind::DeferredCluster,
            _ => EffectKind::None,
        }
    }

    pub(super) fn launch_sound(self) -> i32 {
        self.0[1]
    }

    pub(super) fn fire(self) -> Option<FireSpread> {
        let [
            _,
            _,
            spread,
            interval_ms,
            lifetime_ms,
            persists_between_turns,
            _,
        ] = self.0;
        (self.kind() == EffectKind::Fire).then_some(FireSpread {
            lifetime_ms,
            interval_ms,
            generations: spread / 2,
            persists_between_turns,
        })
    }

    pub(super) fn fragments(self) -> Option<Fragments> {
        let [
            _,
            _,
            count,
            speed_percent,
            speed_variation_percent,
            direction_degrees,
            spread_degrees,
        ] = self.0;
        self.has_fragments().then_some(Fragments {
            count,
            speed_percent,
            speed_variation_percent,
            direction_degrees,
            spread_degrees,
        })
    }

    pub(crate) fn has_fragments(self) -> bool {
        matches!(
            self.kind(),
            EffectKind::Cluster | EffectKind::DeferredCluster
        )
    }
}
