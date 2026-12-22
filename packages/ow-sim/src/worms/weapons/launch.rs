// SPDX-License-Identifier: 0BSD
use super::*;

fn direction(angle: i32) -> (Fix16, Fix16) {
    let angle = Angle::from_wrapping_units(angle);
    (sine(angle), cosine(angle))
}

fn scale(value: Fix16, multiplier: i32) -> Fix16 {
    Fix16::from_raw(value.raw().wrapping_mul(multiplier))
}

impl Worm {
    /// Muzzle position for a given shot vector. The sight can use the same
    /// geometry without sampling spread or advancing the simulation.
    pub fn aimed_origin(
        &self,
        state: &crate::RoundSimulationState,
        subtype: i32,
        dx: Fix16,
        dy: Fix16,
    ) -> (Fix16, Fix16) {
        let (mut x, mut y) = (self.entity.x, self.entity.y);
        let ahead = match subtype {
            3 | 7 => 14,
            10 => 6,
            11 | 12 if state.round_initialization.rules.version.logic.0 != 33 => 14,
            _ => 0,
        };
        x += scale(dx, ahead);
        y += scale(dy, ahead);
        if subtype == 9 {
            x += Fix16::from_pixels(self.facing * 3);
            let mut span = 0;
            while span < 8
                && !state.landscape.collision_mask.get(
                    (x + scale(dx, span)).floor_pixels(),
                    (y + scale(dy, span)).floor_pixels(),
                )
            {
                span += 1;
            }
            x += scale(dx, span);
            y += scale(dy, span);
        }
        (x, y)
    }
}

pub(in crate::worms) fn build_launch_parameters(
    ctx: &mut GameCtx<'_>,
    worm: &Worm,
    weapon: &WeaponDefinition,
) -> ProjectileLaunchParameters {
    let body = &worm.body;
    let (mut x, mut y) = (worm.entity.x, worm.entity.y);
    let angle = if worm.facing < 0 {
        0x20000_i32.wrapping_sub(body.crosshair_angle)
    } else {
        body.crosshair_angle
    };
    let (mut dx, mut dy) = (Fix16::ZERO, Fix16::ZERO);
    let (style, subtype) = (weapon.activation_type(), weapon.subtype());
    match style {
        WeaponActivationType::Crosshair => {
            let spread_roll = i32::try_from(ctx.game_random() & 65535).unwrap_or_default() - 0x8000;
            let spread = if weapon.activation_options_word() == 2 {
                weapon.effect_words().get(3).copied().unwrap_or_default()
            } else {
                0
            };
            (dx, dy) = direction(angle.wrapping_add(spread_roll.wrapping_mul(spread) / 360) / 2);
            (x, y) = worm.aimed_origin(ctx.state, subtype, dx, dy);
            let factor = match weapon.activation_options_word() {
                1 | 3 => 24,
                4 => 20,
                _ => 1,
            };
            if weapon.activation_options_word() == 3 {
                dx *= Fix16::from_raw(body.shot_power);
                dy *= Fix16::from_raw(body.shot_power);
            }
            dx = scale(dx, factor);
            dy = scale(dy, factor);
        }
        WeaponActivationType::Throw => {
            (dx, dy) = direction((if worm.facing < 0 { 0x13334 } else { 0xcccc }) / 2);
            dx = scale(dx * Fix16::from_raw(body.shot_power), 24);
            dy = scale(dy * Fix16::from_raw(body.shot_power), 24);
            if worm.state() == WormState::Jumping {
                dy += worm.entity.velocity_y;
            }
        }
        WeaponActivationType::AirStrike => dx = Fix16::from_pixels(body.target_direction_or_unset),
        WeaponActivationType::Spacebar if subtype == 3 => {
            x += Fix16::from_pixels(4 * worm.facing);
            y -= Fix16::from_pixels(3);
            dx = Fix16::from_pixels(worm.facing);
        }
        WeaponActivationType::Spacebar if subtype == 11 && ctx.logic() >= 56 => {
            let stepped =
                (body.crosshair_angle.wrapping_mul(2).wrapping_sub(0x10000) / 3 + 0x4000) & !0xff;
            (dx, dy) = direction(stepped);
            if worm.facing < 0 {
                dx = -dx;
            }
        }
        WeaponActivationType::Spacebar if matches!(subtype, 2 | 4 | 6 | 11) => {
            (dx, dy) = direction(angle / 2);
        }
        _ => {}
    }
    projectile_launch_parameters(ctx, worm, [x, y], [dx, dy])
}

pub(in crate::worms) fn projectile_launch_parameters(
    ctx: &GameCtx<'_>,
    worm: &Worm,
    [x, y]: [Fix16; 2],
    [dx, dy]: [Fix16; 2],
) -> ProjectileLaunchParameters {
    let body = &worm.body;
    let options = &ctx.state.round_initialization.rules.extended;
    let low = if options.extended_fuses_and_herds != 0
        && ctx.state.round_initialization.rules.version.emulation >= 27
    {
        -1
    } else {
        0
    };
    let high = if options.extended_fuses_and_herds != 0 {
        10
    } else {
        5
    };
    ProjectileLaunchParameters {
        team: i32::from(worm.team),
        worm: i32::from(worm.slot),
        x,
        y,
        velocity_x: dx,
        velocity_y: dy,
        target_pos_x: Fix16::from_raw(body.target_pos_x),
        target_pos_y: Fix16::from_raw(body.target_pos_y),
        fragment_index: 0,
        launch_bounciness_percent: match body.grenade_bounce_setting {
            0 => 30,
            1 => 60,
            _ => 0,
        },
        fuse_duration_ms: if (low..high).contains(&body.selected_fuse_seconds_minus_one) {
            1000 * (body.selected_fuse_seconds_minus_one + 1)
        } else {
            0
        },
    }
}

pub(in crate::worms) fn fire(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
) -> Result<(), StepError> {
    let launch = build_launch_parameters(ctx, worm, weapon);
    projectile_origin(ctx, id, worm, weapon, launch)
}

pub(in crate::worms) fn projectile_origin(
    ctx: &mut GameCtx<'_>,
    id: TaskId,
    worm: &mut Worm,
    weapon: &WeaponDefinition,
    launch_parameters: ProjectileLaunchParameters,
) -> Result<(), StepError> {
    if worm.body.burst_shot_index == worm.body.burst_shot_count {
        ctx.reset_camera_target(14);
    }
    if matches!(weapon.id.0, 34 | 36) && worm.body.placement_cursor_mask_index == 0 {
        worm.body.shots_used = worm.body.weapon_use_shot_limit;
    }
    report_used(ctx, id, worm)?;
    let kind = usize::try_from(weapon.id.0).unwrap();
    let is_super_weapon = crate::weapons::is_super(
        kind,
        ctx.state.participants.select_worm_counts_as_super_weapon,
    );
    let groups = [
        false,
        matches!(kind, 28 | 44 | 47 | 50),
        matches!(kind, 4 | 5 | 23..=26 | 31 | 45 | 46 | 48 | 50 | 52..=54),
        (62..=70).contains(&kind),
        is_super_weapon,
    ];
    let record = runtime::record_mut(ctx.state, worm);
    for (count, used) in record.weapon_category_use_counts.iter_mut().zip(groups) {
        *count = count.wrapping_add(u32::from(used));
    }
    if weapon.activation_type() == WeaponActivationType::Crosshair
        && matches!(weapon.subtype(), 1 | 4..=6)
    {
        crate::objects::runtime::effect(
            ctx,
            id,
            crate::objects::EffectEvent::CartridgeEjected {
                x: worm.entity.x,
                y: worm.entity.y,
                facing: worm.facing,
                shotgun: weapon.subtype() == 5,
                gravity: ctx.state.gravity,
                effects_rng: ctx.state.random.rng_streams.effects.state(),
            },
        );
        ctx.effects_random();
        ctx.effects_random();
    }
    weapon_launch_sound(ctx, id, worm, weapon);
    if weapon.activation_type() == WeaponActivationType::Spacebar {
        match weapon.subtype() {
            10 => {
                // A weapon launch hides its shooter until the launch returns.
                // Teleport owns its movement but follows the same boundary.
                worm.entity.physics_enabled = false;
                teleport::start(ctx, id, worm)?;
                worm.entity.physics_enabled = true;
                return Ok(());
            }
            7 | 12 => return Ok(()),
            13 | 14 => {
                let skip = weapon.subtype() == 14;
                let control = ctx.state.participants.batty_rope_mode;
                if skip
                    && (control < 2
                        || control >= 5
                            && (worm.state() == WormState::Parachute
                                || control < 8 && worm.state() == WormState::JetPack))
                {
                    worm.replace_runtime_state(WormState::Idle, ctx, id)?;
                }
                crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
                    let kind = if skip {
                        GameMessageCode::FINISH_TURN_REQUEST
                    } else {
                        GameMessageCode::TEAM_FORCED_OUT
                    };
                    ctx.round_manager(&mut Message::new(id, kind, &[launch_parameters.team]))?;
                    Ok(())
                })?;
                if skip {
                    let r = runtime::record_mut(ctx.state, worm);
                    r.weighted_turn_time_seconds = r.weighted_turn_time_seconds.wrapping_add(7)
                }
                return Ok(());
            }
            19 => {
                let toggle = ctx.logic() >= 29;
                let bit = 1i32.wrapping_shl(weapon.activation_parameter_word().cast_unsigned());
                if let Some(team) = ctx.state.team_mut(launch_parameters.team) {
                    if toggle {
                        team.active_utility_flags ^= bit
                    } else {
                        team.active_utility_flags |= bit
                    }
                }
                return Ok(());
            }
            16 if !worm.state().retains_weapon_control() => {
                worm.replace_runtime_state(WormState::WaitingForNuclearStrike, ctx, id)?;
                runtime::commit(ctx, id, worm.clone())?;
                ctx.round_manager(&mut Message::new(
                    id,
                    GameMessageCode::SET_CAMERA_FOCUS_HOLD,
                    &[0],
                ))?;
                ctx.state.set_camera_target(
                    worm.entity.x,
                    Fix16::from_pixels(ctx.state.water_surface_y_px),
                );
                crate::weapons::trigger_nuclear_blast(ctx, id, *weapon, launch_parameters.team)?;
                *worm = runtime::take_view(ctx, id)?;
                return Ok(());
            }
            23 => return rope::start_jet_pack(ctx, id, worm),
            4 | 5 => {
                crate::worms::tools::start(ctx, id, worm, weapon, launch_parameters)?;
                // Both attacks lock motion, but the launch only excludes the worm
                // from collision queries until the activation returns.
                worm.entity.physics_enabled = true;
                return Ok(());
            }
            1 | 8 | 11 | 18 => {
                return crate::worms::tools::start(ctx, id, worm, weapon, launch_parameters);
            }
            _ => {}
        }
    }
    worm.entity.physics_enabled = false;
    crate::worms::runtime::with_committed(ctx, id, worm, |ctx| {
        execute_weapon_activation(ctx, id, weapon.id, launch_parameters)?;
        Ok(())
    })?;
    worm.entity.physics_enabled = true;
    Ok(())
}

fn weapon_launch_sound(ctx: &mut GameCtx<'_>, id: TaskId, worm: &Worm, weapon: &WeaponDefinition) {
    let queue_effect = |ctx: &mut GameCtx<'_>, effect| {
        if effect != 0 {
            worm.queue_sound(ctx, id, AudioClip::Effect(effect), 3);
        }
    };
    match (weapon.activation_type(), weapon.subtype()) {
        (WeaponActivationType::Crosshair, 1) => worm.action_sound(ctx, id, 78, true, Fix16::ONE),
        (WeaponActivationType::Crosshair, 4) => worm.action_sound(ctx, id, 79, true, Fix16::ONE),
        (WeaponActivationType::Crosshair, subtype @ (2 | 3 | 7 | 10 | 11 | 12)) => {
            queue_effect(
                ctx,
                match subtype {
                    2 => 73,
                    10 => 29,
                    _ => 75,
                },
            );
            sound::slot(ctx, id, sound::WEAPON_ACTION_SOUND_SLOT, AudioAction::Stop);
        }
        (WeaponActivationType::Crosshair, 5) => queue_effect(ctx, 80),
        (WeaponActivationType::Crosshair, 6) => queue_effect(ctx, 82),
        (WeaponActivationType::Throw, _)
            if worm.body.planned_herd_size == 0 || worm.body.next_herd_member_index == 1 =>
        {
            worm.queue_sound(ctx, id, worm.team_speech_line(29), 3);
        }
        (WeaponActivationType::Spacebar, 2) => queue_effect(ctx, 96),
        (WeaponActivationType::Spacebar, 3) => {
            queue_effect(ctx, weapon.activation_options_word() & 0xffff)
        }
        (WeaponActivationType::Spacebar, 4) => queue_effect(ctx, weapon.effect_words()[2] & 0xffff),
        (WeaponActivationType::Spacebar, 10) if worm.body.pending_manual_placement == 0 => {
            queue_effect(ctx, 67)
        }
        (WeaponActivationType::Spacebar, 11) => worm.action_sound(ctx, id, 53, true, Fix16::ONE),
        _ => {}
    }
}
