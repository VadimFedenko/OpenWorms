// SPDX-License-Identifier: 0BSD
use super::{GameCtx, Worm, low_i32, record};
use alloc::string::ToString;

pub(super) fn pin_thought_bubble(worm: &mut Worm) {
    if worm.body.thought_bubble_state == 1 {
        worm.body.thought_bubble_state = 2;
        worm.body.thought_bubble_anchor_x = worm.entity.x.raw();
        worm.body.thought_bubble_anchor_y = worm.entity.y.raw();
    }
}

pub(super) fn write_decimal_c_string(value: i32, text: &mut [u8]) {
    let value = value.to_string();
    let length = value.len().min(text.len().saturating_sub(1));
    text[..length].copy_from_slice(&value.as_bytes()[..length]);
    if let Some(terminator) = text.get_mut(length) {
        *terminator = 0;
    }
}

pub(super) fn health_display(ctx: &mut GameCtx<'_>, worm: &mut Worm) {
    let health = record(ctx, worm).health;
    let body = &mut worm.body;
    if body.damage_number_visible != 0 {
        ctx.state.delay_turn_resolution(12);
        body.damage_number_animation = body.damage_number_animation.wrapping_add(0x395);
        if body.damage_number_animation >= 65536 {
            body.damage_number_animation = 0;
            body.damage_number_visible = 0;
        }
    } else if health > body.displayed_health_fixed >> 16 {
        body.target_health_display_fixed = health << 16;
    }
    if body.displayed_health_fixed != body.target_health_display_fixed {
        let eased = low_i32((i64::from(body.target_health_display_fixed) * 6553) >> 16)
            .wrapping_add(low_i32(
                (i64::from(body.displayed_health_fixed) * 58982) >> 16,
            ));
        body.displayed_health_fixed = if body
            .target_health_display_fixed
            .wrapping_sub(eased)
            .wrapping_abs()
            < 65536
        {
            body.target_health_display_fixed
        } else {
            eased
        };
        write_decimal_c_string(
            (body.displayed_health_fixed >> 16).clamp(-9999, 9999),
            &mut body.energy_label,
        );
    }
}
