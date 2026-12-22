// SPDX-License-Identifier: 0BSD
use ow_input::{CommandQueue, QueueError};
use ow_types::GameInputEvent::*;

#[test]
fn retry_precedes_later_commands_and_preserves_frame_boundaries() {
    let mut q = CommandQueue::default();
    for c in [ControlSpacer, ExtraFrameBoundary, Draw, FrameEnd, Quit] {
        q.push(c);
    }
    let batch = q.offer_until(|c| *c == FrameEnd).unwrap();
    assert_eq!(
        batch.commands(),
        &[ControlSpacer, ExtraFrameBoundary, Draw, FrameEnd]
    );
    assert_eq!(q.offer_until(|_| false).unwrap_err(), QueueError::Pending);
    assert_eq!(
        q.complete(&batch, 5),
        Err(QueueError::InvalidConsumption {
            offered: 4,
            consumed: 5
        })
    );
    q.complete(&batch, 2).unwrap();
    assert_eq!(q.complete(&batch, 2), Err(QueueError::WrongBatch));
    q.push(FrameEnd);
    let retry = q.offer_until(|c| *c == FrameEnd).unwrap();
    assert_eq!(retry.returned_prefix_len(), 2);
    assert_eq!(retry.commands(), &[Draw, FrameEnd]);
    q.complete(&retry, 2).unwrap();
    let last = q.offer_until(|_| false).unwrap();
    assert_eq!(last.commands(), &[Quit, FrameEnd]);
    assert_eq!(last.returned_prefix_len(), 0);
}

#[test]
fn checkpoint_can_finish_inherited_batch_but_cannot_accept_sibling_batch() {
    let mut q = CommandQueue::default();
    q.push(ControlSpacer);
    let batch = q.offer_until(|_| false).unwrap();
    let mut fork = q.clone();
    q.complete(&batch, 1).unwrap();
    fork.complete(&batch, 0).unwrap();
    let empty = q.offer_until(|_| false).unwrap();
    let retry = fork.offer_until(|_| false).unwrap();
    assert_eq!(q.complete(&retry, 0), Err(QueueError::WrongBatch));
    assert_eq!(fork.complete(&empty, 0), Err(QueueError::WrongBatch));
    q.complete(&empty, 0).unwrap();
    fork.complete(&retry, 1).unwrap();
}
