// The validator inspects this export; it does not call it across an FFI boundary.
// Runtime inputs keep the actual step and its event branches reachable when linking.
use ow_sim::{RoundWorld, StepInput};

#[unsafe(no_mangle)]
pub fn sim_step(world: &mut RoundWorld, input: StepInput<'_>) -> bool {
    world.step(input, &mut Vec::new()).is_ok()
}
