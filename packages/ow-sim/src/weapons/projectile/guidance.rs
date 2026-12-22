// SPDX-License-Identifier: 0BSD
use super::*;

pub(super) fn update_homing_guidance(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    p: &mut Projectile,
) -> Result<(), StepError> {
    if p.shot().guidance_delay() != 0 {
        if p.active_shot.tick_guidance_delay() {
            notify(
                ctx,
                id,
                GameMessageCode::WEAPON_HOMING_SOUND_TRIGGER,
                p.launch.team,
            )?;
        }
        return Ok(());
    }
    if p.shot().guidance_duration() == 0 {
        return Ok(());
    }
    if matches!(p.shot().guidance_mode(), 1 | 2) {
        if !p.homing_guidance_active {
            p.homing_velocity_x = p.entity.velocity_x.raw();
            p.homing_velocity_y = p.entity.velocity_y.raw();
            p.homing_guidance_active = true;
        }
        let (mut dx, mut dy) = (
            p.launch.target_pos_x.wrapping_sub(p.entity.x),
            p.launch.target_pos_y.wrapping_sub(p.entity.y),
        );
        let distance = normalize(&mut dx, &mut dy, EmulatedEngineVersion(ctx.logic()))
            .unwrap_or_default()
            .raw();
        if distance >= 65536 {
            let width = i32::from(ctx.state.landscape.collision_mask.width());
            let total = width << 16;
            let pull = total.wrapping_sub(distance).clamp(total / 4, total);
            let share = pull
                .checked_div(width)
                .ok_or(StepError::Fatal("homing width division"))?;
            let x = p
                .homing_velocity_x
                .wrapping_add(2i32.wrapping_mul(mul(share, dx.raw())));
            let y = p
                .homing_velocity_y
                .wrapping_add(2i32.wrapping_mul(mul(share, dy.raw())));
            let limit = |speed: i32| speed.clamp(-0x100000, 0x100000);
            let (mut hx, mut hy) = (limit(x), limit(y));
            if hx != x {
                hy = Fix16::from_raw(mul(y, hx))
                    .checked_div(Fix16::from_raw(x))
                    .unwrap()
                    .raw();
            } else if hy != y {
                hx = Fix16::from_raw(mul(x, hy))
                    .checked_div(Fix16::from_raw(y))
                    .unwrap()
                    .raw();
            }
            p.homing_velocity_x = hx;
            p.homing_velocity_y = hy;
        }
        if p.shot().guidance_mode() == 2 {
            let mut sx = Fix16::from_raw(p.homing_velocity_x);
            let mut sy = Fix16::from_raw(p.homing_velocity_y);
            let mut speed = normalize(&mut sx, &mut sy, EmulatedEngineVersion(ctx.logic()))
                .unwrap_or_default()
                .raw();
            let mut heading = i32::from(screen_heading(sx, sy).0);
            let probe_heading = Angle(low_u16(heading));
            let (x, y) = (p.entity.x.raw(), p.entity.y.raw());
            let solid = |x, y| ctx.state.landscape.collision_mask.get(x, y);
            let mut ground = 0;
            for dy in [5, 10, 15, 20] {
                if solid(x >> 16, (y >> 16) - dy) {
                    ground = -1;
                    break;
                }
                if solid(x >> 16, (y >> 16) + dy) {
                    ground = 1;
                    break;
                }
            }
            let mut reach = (distance >> 16).min(300);
            let (mut probe_x_fixed, mut probe_y_fixed) = (x, y);
            let mut detects_ground = true;
            while !solid(probe_x_fixed >> 16, probe_y_fixed >> 16) {
                probe_x_fixed = probe_x_fixed.wrapping_add(10 * sine(probe_heading).raw());
                probe_y_fixed = probe_y_fixed.wrapping_sub(10 * cosine(probe_heading).raw());
                reach -= 20;
                if reach <= 0 {
                    detects_ground = false;
                    break;
                }
            }
            if detects_ground {
                let raise_facing_angle = match ground {
                    1 => p.homing_velocity_x > 0,
                    -1 => p.homing_velocity_x < 0,
                    _ => p.launch.target_pos_x > p.entity.x && p.homing_velocity_x > 0,
                };
                heading = heading.wrapping_add(
                    (if raise_facing_angle { -65536i32 } else { 65536 }).wrapping_mul(reach) / 700,
                );
                speed = 0xc0000;
            }
            let angle = Angle(low_u16(heading));
            p.homing_velocity_x = mul(sine(angle).raw(), speed).clamp(-0x100000, 0x100000);
            p.homing_velocity_y = mul(cosine(angle).raw(), speed)
                .wrapping_neg()
                .clamp(-0x100000, 0x100000);
        }
        if distance >= 65536 || p.shot().guidance_mode() == 2 {
            p.entity.velocity_x = Fix16::from_raw(p.homing_velocity_x);
            p.entity.velocity_y = Fix16::from_raw(p.homing_velocity_y);
        }
    }
    if p.active_shot.tick_guidance_duration() {
        p.homing_guidance_active = false;
    }
    Ok(())
}
