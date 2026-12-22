// SPDX-License-Identifier: 0BSD
use ow_sim::init::PresetWeaponStock as Stock;

// In W:A 3.8.1 these stock and delay adjustments supplement the recorded WSC.
// Other preset fields are not used to initialize the replay inventory.
pub(super) fn for_scheme(id: i8) -> &'static [Stock] {
    match id {
        1 => const { &[Stock::new(19, 2, 0), Stock::new(65, 2, 0)] },
        2 => {
            const {
                &[
                    Stock::new(19, 1, 0),
                    Stock::new(59, 3, 0),
                    Stock::new(62, 1, 2),
                    Stock::new(63, 1, 0),
                ]
            }
        }
        3 => {
            const {
                &[
                    Stock::new(19, 1, 0),
                    Stock::new(60, 1, 0),
                    Stock::new(64, 1, 0),
                ]
            }
        }
        6 => const { &[Stock::new(36, 1, 0), Stock::new(65, 2, 0)] },
        8 => {
            const {
                &[
                    Stock::new(10, 1, 4),
                    Stock::new(30, 1, 2),
                    Stock::new(50, 1, 5),
                ]
            }
        }
        9 => {
            const {
                &[
                    Stock::new(19, 1, 0),
                    Stock::new(31, 1, 7),
                    Stock::new(36, 1, 0),
                    Stock::new(41, 2, 0),
                    Stock::new(59, 3, 0),
                    Stock::new(60, 1, 0),
                ]
            }
        }
        13 => {
            const {
                &[
                    Stock::new(19, 1, 0),
                    Stock::new(41, 1, 0),
                    Stock::new(59, 5, 0),
                    Stock::new(60, 1, 0),
                    Stock::new(63, 1, 0),
                    Stock::new(64, 1, 0),
                ]
            }
        }
        14 => {
            const {
                &[
                    Stock::new(19, 1, 0),
                    Stock::new(36, 1, 0),
                    Stock::new(59, 3, 0),
                    Stock::new(60, 1, 0),
                    Stock::new(62, 1, 2),
                    Stock::new(63, 1, 0),
                ]
            }
        }
        15 => {
            const {
                &[
                    Stock::new(19, 1, 0),
                    Stock::new(59, 3, 0),
                    Stock::new(62, 1, 2),
                    Stock::new(64, 1, 0),
                ]
            }
        }
        16 => {
            const {
                &[
                    Stock::new(10, 1, 4),
                    Stock::new(29, 1, 0),
                    Stock::new(30, 1, 0),
                    Stock::new(49, 1, 0),
                    Stock::new(51, 1, 0),
                ]
            }
        }
        17 => {
            const {
                &[
                    Stock::new(10, 10, 0),
                    Stock::new(19, 10, 0),
                    Stock::new(25, 10, 0),
                    Stock::new(29, 10, 0),
                    Stock::new(30, 10, 0),
                    Stock::new(31, 10, 0),
                    Stock::new(36, 10, 0),
                    Stock::new(41, 10, 0),
                    Stock::new(42, 10, 0),
                    Stock::new(45, 10, 0),
                    Stock::new(46, 10, 0),
                    Stock::new(49, 10, 0),
                    Stock::new(50, 10, 0),
                    Stock::new(51, 10, 0),
                    Stock::new(54, 10, 0),
                    Stock::new(55, 10, 0),
                    Stock::new(56, 10, 0),
                    Stock::new(59, 10, 0),
                    Stock::new(60, 10, 0),
                    Stock::new(61, 10, 0),
                    Stock::new(62, 10, 0),
                    Stock::new(63, 10, 0),
                    Stock::new(64, 10, 0),
                    Stock::new(65, 10, 0),
                ]
            }
        }
        _ => &[],
    }
}
