use super::*;
#[derive(Clone, Copy, Default)]
enum StatusLinePhase {
    #[default]
    Idle,
    Appear,
    Hold,
    FadeOut,
}
#[derive(Clone, Default)]
pub(crate) struct StatusLineQueue {
    write_cursor: usize,
    read_cursor: usize,
    payload: [([i32; 14], [u8; 32]); 20],
    opacity_q16: i32,
    held_ms: i32,
    phase: StatusLinePhase,
}
impl RoundSimulationState {
    /// Presentation-only ring contents. The queue clock is already part of
    /// turn processing. Reading it never consumes messages or advances RNG.
    pub fn status_line(&self) -> Option<(&[i32; 14], &[u8], i32)> {
        let q = &self.transient.lines;
        if q.is_empty() || matches!(q.phase, StatusLinePhase::Idle) {
            return None;
        }
        let (words, name) = &q.payload[q.read_cursor];
        Some((words, name, q.opacity_q16))
    }
}
impl StatusLineQueue {
    pub(crate) fn is_empty(&self) -> bool {
        self.write_cursor == self.read_cursor
    }
    fn current_is_long(&self) -> bool {
        self.payload[self.read_cursor].0[4] < 0
    }
    fn queue_status_message(&mut self, line: &Message) -> bool {
        if line.status_replaces_queue() {
            self.write_cursor = self.read_cursor;
            self.phase = StatusLinePhase::Idle
        }
        let next = (self.write_cursor + 1) % self.payload.len();
        if next == self.read_cursor {
            return false;
        }
        let n = line.words.len().min(14);
        self.payload[self.write_cursor] = Default::default();
        self.payload[self.write_cursor].0[..n].copy_from_slice(&line.words[..n]);
        self.write_cursor = next;
        true
    }
    pub(super) fn tick(&mut self, long_status_message_active: &mut u32) {
        if !self.is_empty() {
            let duration = match (self.write_cursor + self.payload.len() - self.read_cursor)
                % self.payload.len()
            {
                1 => 1000,
                2 => 875,
                _ => 750,
            } * if self.current_is_long() { 3 } else { 1 };
            match self.phase {
                StatusLinePhase::Idle => {
                    self.phase = StatusLinePhase::Appear;
                    self.opacity_q16 = 0
                }
                StatusLinePhase::Appear => {
                    self.opacity_q16 += 19660;
                    if self.opacity_q16 >= 65536 {
                        self.phase = StatusLinePhase::Hold;
                        self.opacity_q16 = 65536;
                        self.held_ms = 0
                    }
                }
                StatusLinePhase::Hold => {
                    self.held_ms += 20;
                    if self.held_ms <= duration {
                        return;
                    }
                    self.phase = StatusLinePhase::FadeOut
                }
                StatusLinePhase::FadeOut => {
                    self.opacity_q16 -= 19660;
                    if self.opacity_q16 <= 0 {
                        self.phase = StatusLinePhase::Idle;
                        self.read_cursor = (self.read_cursor + 1) % self.payload.len()
                    }
                }
            }
        }
        *long_status_message_active =
            u32::from(!matches!(self.phase, StatusLinePhase::Idle) && self.current_is_long())
    }
}
pub(super) fn receive_task_message(ctx: &mut GameCtx<'_>, m: &Message) {
    if ctx.state.transient.lines.queue_status_message(m) {
        notify(ctx, m)
    }
}
pub(crate) fn say(ctx: &mut GameCtx<'_>, kind: i32, clear: bool, list: i32, draw: i32) {
    if let Some(root) = ctx.tasks.root() {
        receive_task_message(
            ctx,
            &Message::new(
                root,
                M::HUD_STATUS_MESSAGE,
                &[0, 0, i32::from(clear), 0, kind, list, draw],
            ),
        )
    }
}
pub(crate) fn random(ctx: &mut GameCtx<'_>, kind: i32, list: i32) {
    let draw = (ctx.game_random() & 255).cast_signed();
    say(ctx, kind, false, list, draw)
}
pub(super) fn event(ctx: &mut GameCtx<'_>, quake: bool) {
    let index = ctx.state.transient.lines.write_cursor;
    random(ctx, 23, 0);
    let q = &mut ctx.state.transient.lines;
    if index != q.write_cursor {
        q.payload[index].0[7] = if quake { 1 } else { 2 };
    }
}
pub(crate) fn unlocked(ctx: &mut GameCtx<'_>, team_id: i32, ids: &[i32]) {
    let index = ctx.state.transient.lines.write_cursor;
    team(ctx, team_id, 1692, -1);
    let q = &mut ctx.state.transient.lines;
    if index != q.write_cursor {
        let last = (q.write_cursor + q.payload.len() - 1) % q.payload.len();
        let words = &mut q.payload[last].0;
        words[0] = team_id;
        words[1] = 1;
        let n = ids.len().min(7);
        words[7..7 + n].copy_from_slice(&ids[..n]);
    }
}
pub(super) fn queue_radiation_status(ctx: &mut GameCtx<'_>) {
    // GAME_RADIATION_COMMENTS in the original language table.
    random(ctx, 23, 1738)
}
pub(super) fn round_ending(ctx: &mut GameCtx<'_>) {
    random(ctx, 23, 1714)
}
pub(crate) fn team(ctx: &mut GameCtx<'_>, team: i32, list: i32, trigger: i32) {
    let Some(row) = ctx.state.team(team) else {
        return;
    };
    let name = row.name;
    emit_status_reaction(
        ctx,
        trigger,
        17 + i32::from(row.team_colour_index),
        &name,
        list,
    )
}
pub(crate) fn emit_status_reaction(
    ctx: &mut GameCtx<'_>,
    trigger: i32,
    kind: i32,
    name: &[u8],
    list: i32,
) {
    let draw = ctx.game_random() & 255;
    let p = &ctx.state.participants;
    let clear = if trigger < 0
        && !p.disable_legacy_bang_name_status_reactions
        && name.first() == Some(&b'!')
    {
        let variant =
            usize::from(ctx.logic() >= 35) + 2 * usize::from(p.legacy_short_status_marker_mask);
        let bits = status_markers(
            usize::from(p.legacy_status_phrase_set_id).min(8),
            usize::try_from(!trigger).unwrap().min(21),
            variant,
        );
        bits & (1 << (draw % bits.ilog2())) != 0
    } else {
        trigger > 0
    };
    let index = ctx.state.transient.lines.write_cursor;
    say(ctx, kind, clear, list, draw.cast_signed());
    let q = &mut ctx.state.transient.lines;
    if index != q.write_cursor || clear {
        let last = (q.write_cursor + q.payload.len() - 1) % q.payload.len();
        let n = name.len().min(32);
        q.payload[last].1[..n].copy_from_slice(&name[..n]);
    }
}
// The high bit encodes the period. Each lower bit decides whether a
// particular reaction to a name starting with '!' clears the previous line.
fn status_markers(set: usize, kind: usize, variant: usize) -> u64 {
    const STATUS_LINE_MASKS: [[u64; 22]; 9] = [
        [
            0x12,
            0x27c,
            0x10000f400000,
            0x9fdf,
            0x800,
            0x3bff7b,
            0x15f5,
            0x2a1,
            0x29,
            0x49,
            0x1cb,
            0x48,
            0x68,
            0x1aa,
            0x1b,
            0x6a,
            0x10,
            0x8,
            0x21,
            0x13d,
            0x5f,
            0x3ffff,
        ],
        [
            0x1a,
            0x27c,
            0x1c7fdf7ffcff,
            0x9fff,
            0xbff,
            0x3bff7f,
            0x11e5,
            0x2e1,
            0x29,
            0x49,
            0x1c9,
            0x40,
            0x68,
            0x128,
            0x1a,
            0x68,
            0x10,
            0x8,
            0x20,
            0x13d,
            0x5f,
            0x3ffff,
        ],
        [
            0x12,
            0x27c,
            0x71ff7dffe7f,
            0x4fff,
            0x5ff,
            0xeff7f,
            0x4f5,
            0x161,
            0x15,
            0x25,
            0x65,
            0x24,
            0x34,
            0x94,
            0x1a,
            0x34,
            0x8,
            0x8,
            0x20,
            0x13d,
            0x5f,
            0x3ffff,
        ],
        [
            0x12,
            0x260,
            0x98ff7dfd9f,
            0x9ff9,
            0x3ff,
            0x3bff7f,
            0x1e4,
            0x80,
            0x20,
            0x41,
            0x80,
            0x50,
            0x41,
            0x101,
            0x10,
            0x40,
            0x10,
            0x8,
            0x20,
            0x129,
            0x5e,
            0x3ffff,
        ],
        [
            0x12,
            0x27c,
            0xe3feb7fecff,
            0x9fff,
            0xb7f,
            0x3bff7f,
            0x11e1,
            0x2e1,
            0x29,
            0x49,
            0x1c9,
            0x50,
            0x68,
            0x128,
            0x1a,
            0x68,
            0x10,
            0x8,
            0x20,
            0x13d,
            0x5f,
            0x3ffff,
        ],
        [
            0x1a,
            0x27c,
            0xe3fefbffe7f,
            0x9fff,
            0xbff,
            0x1dffbf,
            0x11e5,
            0x2e1,
            0x29,
            0x49,
            0x1c9,
            0x48,
            0x68,
            0x128,
            0x1a,
            0x68,
            0x10,
            0x8,
            0x20,
            0x13d,
            0x5f,
            0x3ffff,
        ],
        [
            0x12,
            0x27c,
            0x1e3fcf7ffcff,
            0x9fff,
            0xbff,
            0x3bff7f,
            0x11a5,
            0x2e1,
            0x29,
            0x49,
            0x1c9,
            0x5a,
            0x68,
            0x128,
            0x18,
            0x68,
            0x10,
            0x8,
            0x20,
            0x13d,
            0x5f,
            0x3ffff,
        ],
        [
            0x1a,
            0x2c,
            0xe3fdf7ff9f,
            0x4ff,
            0xbff,
            0x77f7f,
            0x8e5,
            0x2e1,
            0x29,
            0x49,
            0x1c9,
            0x48,
            0x68,
            0x128,
            0x1a,
            0x68,
            0x10,
            0x8,
            0x20,
            0x13d,
            0x5f,
            0x3ffff,
        ],
        [
            0x12,
            0x2c,
            0xe9fcf7fd9f,
            0x4ff,
            0xbff,
            0x77f7f,
            0xbe7,
            0x3f5,
            0x2d,
            0x4f,
            0x149,
            0x58,
            0x68,
            0x128,
            0x1a,
            0x68,
            0x10,
            0x8,
            0x20,
            0x1bd,
            0x5b,
            0x3fff3,
        ],
    ];
    match (set, kind) {
        (0, 21) => [0x1ffff, 0x3ffff, 0x1ffff, 0x3ffff][variant],
        (1, 21) => [0x1ffff, 0x3ffff, 0x1ffff, 0x3ffff][variant],
        (2, 21) => [0x1ffff, 0x3ffff, 0x1ffff, 0x3ffff][variant],
        (3, 2) => [0x38ff7dfb3f, 0x98ff7dfd9f, 0x38ff7dfb3f, 0x98ff7dfd9f][variant],
        (3, 21) => [0x1ffff, 0x3ffff, 0x1ffff, 0x3ffff][variant],
        (4, 21) => [0x1ffff, 0x3ffff, 0x1ffff, 0x3ffff][variant],
        (5, 21) => [0x1ffff, 0x3ffff, 0x1ffff, 0x3ffff][variant],
        (6, 21) => [0x1ffff, 0x3ffff, 0x1ffff, 0x3ffff][variant],
        (8, 2) => [0xe9fcf7fd9f, 0xe9fcf7fd9f, 0x74fe7ffd9f, 0x74fe7ffd9f][variant],
        _ => STATUS_LINE_MASKS[set][kind],
    }
}
pub(crate) fn nearest(ctx: &GameCtx<'_>, team: i32, x: Fix16, y: Fix16) -> Option<i32> {
    ctx.tasks
        .physics()
        .filter_map(|(id, e)| {
            let crate::tasks::TaskData::Worm(w) = ctx.tasks.get(id)? else {
                return None;
            };
            if i32::from(w.team) == team || e.layer != 2 {
                return None;
            }
            let distance = (x - e.x)
                .raw()
                .wrapping_abs()
                .wrapping_add((y - e.y).raw().wrapping_abs());
            Some((distance, i32::from(w.team)))
        })
        .min_by_key(|p| p.0)
        .map(|p| p.1)
}
pub(crate) fn voice(ctx: &mut GameCtx<'_>, team: i32, category: i32) {
    ctx.emit(GameEvent::Speech { team, category })
}
pub(super) fn play_coward_taunt(ctx: &mut GameCtx<'_>, team: i32) {
    let t = &ctx.state.turn;
    let speaker =
        nearest(ctx, team, t.reaction_reference_x, t.reaction_reference_y).unwrap_or(team);
    voice(ctx, speaker, 9)
}
