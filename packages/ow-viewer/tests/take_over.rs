// SPDX-License-Identifier: 0BSD
use ow_playback::{PlaybackEnd, ReplayAdvanceResult};
use ow_viewer::{GameKey, OwnedViewer};
use std::time::Duration;

fn demo(at: usize) -> OwnedViewer {
    scripted(at, |_| {})
}
fn scripted(at: usize, edit: impl FnOnce(&mut Vec<ow_formats::ReplayMessage>)) -> OwnedViewer {
    let mut replay = ow_setup::ReplayLimits::NATIVE
        .parse(include_bytes!(
            "../../../tests/fixtures/quartz-slate.WAgame"
        ))
        .unwrap();
    edit(&mut replay.replay_events);
    let (game, _) = ow_setup::prepare_replay(replay, Default::default(), |_| Ok(None)).unwrap();
    let mut viewer = OwnedViewer::open_unrendered(game, PlaybackEnd::StopAtStreamEnd);
    viewer.seek_replay_frame(at).unwrap();
    viewer
}

fn step(v: &mut OwnedViewer, n: usize) {
    for _ in 0..n {
        assert!(matches!(
            v.step().unwrap(),
            ReplayAdvanceResult::FrameAdvanced(_)
        ));
    }
}

#[test]
fn export_and_render_share_hud_settings() {
    fn check(scene: &ow_scene::Scene<'_>) {
        assert_eq!(scene.worm_info, ow_scene::WormInfo::HealthAndName);
        assert!(!scene.worm_info_opaque);
        assert!(scene.team_status_autohide);
        assert!(!scene.extra_info);
        assert!(scene.chat_overlay_visible);
        assert_eq!(scene.chat_rows_adjustment, -2);
    }

    struct Probe;
    impl ow_themes::GraphicsPack for Probe {
        fn name(&self) -> &str {
            "probe"
        }
        fn reset(&mut self) {}
        fn draw(
            &mut self,
            scene: &ow_scene::Scene<'_>,
            _: ow_themes::Viewport,
            pixels: &mut [u32],
        ) {
            check(scene);
            pixels[0] = scene.frame;
        }
    }

    use ow_bindings::Command::*;
    let mut v = demo(100);
    v.install(Probe);
    for command in [
        WormInfo,
        WormInfoOpacity,
        TeamStatusAutohide,
        ExtraInfo,
        ChatLock,
        ChatShrink,
        ChatShrink,
    ] {
        v.dispatch_command(command, 0, 0, false);
    }
    check(&v.visible_scene());
    let frame = v.visible_scene().frame;
    assert_eq!(v.draw(640, 360)[0], frame);
}

#[test]
fn view_preferences_restore_without_seeking() {
    let mut v = demo(100);
    v.cycle_worm_info();
    v.toggle_inventory_pin();
    v.lock_chat(true);
    v.clock_mut().faster();
    let prefs = v.view_preferences();
    v.toggle_hud();
    v.toggle_inventory_pin();
    v.set_chat_visible(false);
    v.clock_mut().slower();
    step(&mut v, 1);
    v.restore_view_preferences(prefs);
    assert_eq!(v.view_preferences(), prefs);
    assert_eq!(v.position(), 101);
}

#[test]
fn shared_commands_chain_seeks_and_switch_modes() {
    use ow_bindings::Command::*;
    use ow_viewer::{CommandEffect, SeekTarget};
    let mut v = demo(100);
    assert_eq!(
        v.dispatch_command(Forward, 0, 20, false),
        CommandEffect::Transport
    );
    v.dispatch_command(FrameBack, 0, 20, false);
    assert_eq!(v.target(), Some(SeekTarget::Position(119)));
    assert!(v.clock().playback_paused());
    v.dispatch_command(ReplayEnd, 0, 0, false);
    assert_eq!(v.target(), Some(SeekTarget::End));
    v.cancel_seek();
    assert_eq!(
        v.dispatch_command(TakeOver, 0, 0, false),
        CommandEffect::ModeSwitch
    );
    assert!(v.playing_locally());
    v.dispatch_command(TakeOver, 0, 0, false);
    assert!(!v.playing_locally());
    assert_eq!(
        v.dispatch_command(SpeedFast, 1, 0, false),
        CommandEffect::Speed
    );
    assert!(!v.clock().playback_paused());
}

#[test]
fn seek_origin_tracks_only_finite_targets() {
    use ow_viewer::{Progress, SeekTarget};
    let mut v = demo(100);
    v.request_seek(120);
    assert_eq!(v.seek_origin(), 120);
    let id = v.request_end();
    assert_eq!(v.target(), Some(SeekTarget::End));
    assert_eq!(
        v.update(Duration::ZERO, 1, false, |_| true),
        Progress::Seeking(id)
    );
    assert_eq!(v.seek_origin(), v.position());
    v.request_seek(90);
    assert_eq!(v.seek_origin(), 90);
    v.cancel_seek();
    assert_eq!(v.seek_origin(), v.position());
    v.request_end();
    assert_eq!(
        v.update(Duration::ZERO, 2000, false, |_| true),
        Progress::Ended
    );
    assert_eq!(v.target(), None);
    assert_eq!(v.position(), 1600);
}

#[test]
fn prediction_follows_live_input_without_consuming_it() {
    let mut v = demo(100);
    assert_eq!(v.extrapolation_ms(), 0);
    v.set_extrapolation_ms(40);
    let at = v.world().frame().0;
    v.prepare_prediction();
    assert_eq!(v.visible_scene().frame, at);
    assert!(v.take_over());
    let original = v.world().checksum().unwrap();
    v.prepare_prediction();
    let positions = |scene: ow_scene::Scene<'_>| {
        scene
            .objects
            .iter()
            .map(|o| {
                (
                    o.position,
                    o.sprite.map(|s| (s.sprite_code, s.phase, s.position)),
                )
            })
            .collect::<Vec<_>>()
    };
    let idle = positions(v.visible_scene());
    v.game_key(GameKey::Right, true);
    v.prepare_prediction();
    assert_eq!(v.visible_scene().frame, at + 2);
    assert_eq!(v.world().checksum().unwrap(), original);
    let predicted = positions(v.visible_scene());
    assert_ne!(predicted, idle);
    step(&mut v, 1);
    v.prepare_prediction();
    assert_eq!(v.visible_scene().frame, at + 3);
    let next = positions(v.visible_scene());
    step(&mut v, 1);
    assert_eq!(positions(ow_scene::Scene::from_world(v.world())), predicted);
    step(&mut v, 1);
    assert_eq!(positions(ow_scene::Scene::from_world(v.world())), next);
    v.clock_mut().pause(true);
    v.prepare_prediction();
    assert_eq!(v.visible_scene().frame, at + 3);
    v.clock_mut().pause(false);
    v.set_extrapolation_ms(20);
    v.prepare_prediction();
    assert_eq!(v.visible_scene().frame, at + 4);
    v.set_extrapolation_ms(0);
    assert_eq!(v.visible_scene().frame, at + 3);
}

#[test]
fn predicted_render_tracks_fraction_across_tick_boundaries() {
    struct Probe;
    impl ow_themes::GraphicsPack for Probe {
        fn name(&self) -> &str {
            "probe"
        }
        fn interpolates(&self) -> bool {
            true
        }
        fn reset(&mut self) {}
        fn draw(
            &mut self,
            scene: &ow_scene::Scene<'_>,
            _: ow_themes::Viewport,
            pixels: &mut [u32],
        ) {
            pixels[0] = scene.frame;
            pixels[1] = scene.lag;
        }
    }
    let mut v = demo(100);
    v.install(Probe);
    assert!(v.take_over());
    v.game_key(GameKey::Right, true);
    v.draw_interpolated(640, 360, 65536);
    v.step_for_display().unwrap();
    let at = v.world().frame().0;
    let check = |v: &mut OwnedViewer, ms, phase, frame, lag| {
        v.set_extrapolation_ms(ms);
        assert_eq!(v.extrapolation_ms(), ms);
        assert_eq!(
            &v.draw_interpolated(640, 360, phase)[..2],
            &[at + frame, lag]
        );
    };
    check(&mut v, 0, 0, 0, 65536);
    check(&mut v, 1, 0, 0, 62259);
    check(&mut v, 0, 32768, 0, 32768);
    check(&mut v, 1, 32768, 0, 29491);
    check(&mut v, 10, 32768, 0, 0);
    check(&mut v, 10, 32769, 1, 65535);
    check(&mut v, 35, 0, 1, 16384);
    check(&mut v, 35, 16384, 1, 0);
    check(&mut v, 35, 32768, 2, 49152);
    check(&mut v, 35, 65535, 2, 16385);
    assert_eq!(v.world().frame().0, at);
    v.step_for_display().unwrap();
    check(&mut v, 35, 0, 2, 16384);
    check(&mut v, 50, 32768, 3, 0);
    check(&mut v, 50, 65535, 4, 32769);
    check(&mut v, 50, 65536, 4, 0);
    check(&mut v, 0, 0, 1, 65536);
    v.set_extrapolation_ms(200);
    assert_eq!(v.extrapolation_ms(), 50);
}

#[test]
fn branch_moves_and_fires_without_advancing_the_recording() {
    let mut v = demo(100);
    let at = v.world().frame();
    let original = v.world().checksum().unwrap();
    let start = ow_scene::active_worm_position(v.world()).unwrap();
    v.clock_mut().faster();
    v.clock_mut().pause(true);
    assert!(v.take_over());
    assert!(!v.take_over());
    assert_eq!(v.clock().rate(), (1, 1));
    v.game_key(GameKey::Right, true);
    v.update(Duration::from_millis(400), 100, false, |_| true);
    assert_eq!(v.world().frame().0, at.0 + 20);
    v.game_key(GameKey::Right, false);
    assert!(ow_scene::active_worm_position(v.world()).unwrap().0 > start.0);
    step(&mut v, 10);
    v.game_key(GameKey::Fire, true);
    step(&mut v, 12);
    assert_eq!(
        v.world().state().worm(1, 1).unwrap().state_code,
        ow_sim::worms::WormState::Charging as i32
    );
    v.game_key(GameKey::Fire, false);
    step(&mut v, 1);
    assert_ne!(
        v.world().state().worm(1, 1).unwrap().state_code,
        ow_sim::worms::WormState::Charging as i32
    );
    assert_eq!(v.position(), 100);
    v.return_to_replay();
    assert_eq!(v.world().checksum().unwrap(), original);
    assert_eq!(v.clock().rate(), (2, 1));
    assert!(v.clock().playback_paused());
    step(&mut v, 200);
    let reference = demo(300);
    assert_eq!(
        v.world().checksum().unwrap(),
        reference.world().checksum().unwrap()
    );
    assert_eq!(v.stats().sync_matched, reference.stats().sync_matched);
}

#[test]
fn handoff_clears_held_input_and_routes_new_commands_to_team_two() {
    let mut v = demo(480);
    assert!(v.take_over());
    v.game_key(GameKey::Left, true);
    step(&mut v, 320);
    let team = v.world().state().turn.active_team_number;
    assert_eq!(team, 2);
    assert_eq!(
        ow_scene::active_worm_position(v.world()),
        ow_scene::active_worm_position(demo(800).world())
    );
    v.game_key(GameKey::WeaponGroup(12), true);
    step(&mut v, 1);
    assert_eq!(v.world().state().team(team).unwrap().selected_weapon_id, 57);
    v.game_key(GameKey::WeaponGroup(12), true);
    step(&mut v, 1);
    assert_eq!(v.world().state().team(team).unwrap().selected_weapon_id, 58);
    v.seek_replay_frame(490).unwrap();
    assert!(!v.playing_locally());
    assert_eq!(
        v.world().checksum().unwrap(),
        demo(490).world().checksum().unwrap()
    );
}

#[test]
fn incomplete_recording_can_continue_past_eof() {
    let mut v = demo(usize::MAX);
    assert!(v.ended());
    assert!(v.take_over());
    step(&mut v, 800);
    assert_eq!(v.position(), 1600);
    assert_eq!(v.world().state().turn.active_team_number, 2);
    v.return_to_replay();
    assert!(v.ended());
    assert_eq!(v.position(), 1600);
}

#[test]
fn replay_end_fades_even_with_hud_hidden_and_clears_on_seek() {
    let mut v = demo(1600);
    v.install(
        ow_themes::mask_recipe::PreparedMask::from_toml(include_str!(
            "../../../User/Mods/Graphics/Minimal/pack.toml"
        ))
        .unwrap(),
    );
    v.adapt_view(640, 360);
    if v.viewport().hud {
        v.toggle_hud();
    }
    v.set_ui_time(100);
    v.seek_replay_frame(usize::MAX).unwrap();
    assert!(v.ended() && v.hud_feedback().repaint);
    let initial = v.draw_window(640, 360, 65536).0.to_vec();
    v.set_ui_time(400);
    let middle = v.draw_window(640, 360, 65536).0;
    assert!(middle.iter().zip(&initial).any(|(&a, &b)| a > 0 && a < b));
    let mut canvas = ow_themes::Canvas::default();
    v.record(640, 360, 65536, Some(400), &mut canvas).unwrap();
    assert!(
        canvas
            .commands()
            .iter()
            .any(|cmd| { cmd[0] == [0, 0, 640, 360] && cmd[1] == [18, 0, 128, 0] })
    );
    v.set_ui_time(700);
    let end = v.draw_window(640, 360, 65536).0;
    assert!(end.iter().all(|&pixel| pixel == 0 || pixel == 0xffffff));
    let lines: Vec<_> = end
        .as_chunks::<640>()
        .0
        .iter()
        .enumerate()
        .filter_map(|(y, row)| row.contains(&0xffffff).then_some(y))
        .collect();
    assert_eq!(lines, (169..190).collect::<Vec<_>>());
    assert!(!v.hud_feedback().repaint);
    v.seek_replay_frame(100).unwrap();
    assert!(!v.ended());
    assert!(
        v.draw_window(640, 360, 65536)
            .0
            .iter()
            .any(|&p| p != 0 && p != 0xffffff)
    );
}

#[test]
fn takeover_during_seek_is_rejected() {
    let mut v = demo(0);
    v.request_seek(500);
    assert!(!v.take_over());
    v.cancel_seek();
    assert!(v.take_over());
    step(&mut v, 100);
    assert_eq!(v.world().state().turn.active_team_number, 1);
}

#[test]
fn recorded_fire_is_only_consumed_after_return() {
    // Add a recorded Space press in the middle of turn one.
    let mut v = scripted(100, |messages| {
        let i = messages
            .iter()
            .enumerate()
            .filter(|(_, m)| m.engine_message_code == 2)
            .nth(120)
            .unwrap()
            .0;
        messages.insert(
            i,
            ow_formats::ReplayMessage {
                opcode: 38,
                engine_message_code: 38,
                offset: messages[i].offset,
                encoded_byte_length: 2,
                decoded_payload: 1i32.to_le_bytes().to_vec(),
            },
        );
    });
    let charging = ow_sim::worms::WormState::Charging as i32;
    assert!(v.take_over());
    step(&mut v, 40);
    assert_ne!(v.world().state().worm(1, 1).unwrap().state_code, charging);
    v.return_to_replay();
    step(&mut v, 40);
    assert_eq!(v.world().state().worm(1, 1).unwrap().state_code, charging);
}

#[test]
fn focus_pause_preserves_manual_pause_and_discards_background_time() {
    for local in [false, true] {
        let mut v = demo(100);
        if local {
            assert!(v.take_over());
        }
        for paused in [false, true] {
            v.clock_mut().pause(paused);
            let start = v.world().frame();
            assert!(v.clock_mut().set_window_active(false));
            assert!(!v.clock_mut().set_window_active(false));
            assert!(v.clock().playback_paused());
            v.update(Duration::from_secs(60), 500, true, |_| true);
            assert_eq!(start, v.world().frame());
            assert!(v.clock_mut().set_window_active(true));
            assert!(!v.clock_mut().set_window_active(true));
            assert_eq!(v.clock().playback_paused(), paused);
            v.update(Duration::from_millis(20), 500, true, |_| true);
            assert_eq!(v.world().frame().0, start.0 + if paused { 0 } else { 1 });
        }
    }
}

#[test]
fn pause_releases_controls_without_spending_background_time() {
    let mut v = demo(100);
    assert!(v.take_over());
    v.game_key(GameKey::Fire, true);
    step(&mut v, 5);
    v.toggle_playback();
    let frame = v.world().frame();
    v.update(Duration::from_secs(60), 500, false, |_| true);
    assert_eq!(frame, v.world().frame());
    v.toggle_playback();
    v.update(Duration::from_millis(20), 500, false, |_| true);
    assert_eq!(frame.0 + 1, v.world().frame().0);
    assert_ne!(
        v.world().state().worm(1, 1).unwrap().state_code,
        ow_sim::worms::WormState::Charging as i32
    );
}

#[test]
fn pinned_inventory_stays_visible_without_capturing_map_input() {
    let mut viewer = demo(100);
    viewer.install(
        ow_themes::mask_recipe::PreparedMask::from_toml(include_str!(
            "../../../User/Mods/Graphics/Minimal/pack.toml"
        ))
        .unwrap(),
    );
    viewer.adapt_view(1280, 720);
    viewer.set_inventory_visible(Some(false));
    assert!(!viewer.weapon_panel_open());
    viewer.toggle_inventory_pin();
    assert!(viewer.weapon_panel_open());
    assert!(!viewer.weapon_panel_active());
    viewer.draw_window(1280, 720, 65536);
    assert!(viewer.hud_feedback().inventory_bounds.is_some());
    assert!(viewer.weapon_panel_contains(1170, 646));
    assert!(!viewer.weapon_panel_contains(640, 360));
    assert!(!viewer.game_pointer(640, 360, true));
    assert!(viewer.game_pointer(1170, 646, true));

    viewer.toggle_inventory();
    assert!(viewer.weapon_panel_active());
    assert!(viewer.game_motion(0, 0, false));
    viewer.toggle_inventory();
    assert!(viewer.weapon_panel_open());
    assert!(!viewer.weapon_panel_active());

    assert!(viewer.take_over());
    viewer.draw_window(1280, 720, 65536);
    assert!(viewer.game_pointer(1170, 646, true));
    step(&mut viewer, 1);
    assert_eq!(
        viewer.world().state().team(1).unwrap().selected_weapon_id,
        58
    );
    assert!(viewer.weapon_panel_open());
    assert!(!viewer.weapon_panel_active());
    viewer.toggle_inventory_pin();
    assert!(!viewer.weapon_panel_open());
    viewer.toggle_inventory();
    assert!(viewer.weapon_panel_open());
    viewer.set_inventory_visible(Some(false));
    assert!(!viewer.weapon_panel_open());
}

#[test]
fn locked_inventory_routes_relative_motion_and_click_to_weapon_selection() {
    let mut viewer = demo(100);
    viewer.install(
        ow_themes::mask_recipe::PreparedMask::from_toml(include_str!(
            "../../../User/Mods/Graphics/Minimal/pack.toml"
        ))
        .unwrap(),
    );
    assert!(viewer.take_over());
    viewer.adapt_view(1280, 720);
    viewer.set_pointer_locked(true);
    viewer.toggle_inventory();
    viewer.draw_window(1280, 720, 65536);
    let center = viewer.viewport().center;
    let (x, y) = viewer.locked_inventory_cursor().unwrap();
    assert!(viewer.weapon_panel_contains(x, y));
    viewer.camera_motion(1170 - x, 646 - y, 1);
    assert!(viewer.relative_click());
    assert!(!viewer.weapon_panel_active());
    assert_eq!(viewer.viewport().center, center);
    step(&mut viewer, 1);
    assert_eq!(
        viewer.world().state().team(1).unwrap().selected_weapon_id,
        58
    );
    assert!(viewer.locked_inventory_cursor().is_none());
    viewer.set_pointer_locked(false);
}

#[test]
fn pinned_inventory_survives_actions_and_turn_handoff() {
    let mut viewer = demo(480);
    assert!(viewer.take_over());
    viewer.toggle_inventory_pin();
    viewer.toggle_inventory();
    assert!(viewer.weapon_panel_active());
    viewer.game_key(GameKey::Left, true);
    assert!(!viewer.weapon_panel_active());
    assert!(viewer.weapon_panel_open());
    viewer.toggle_inventory();
    step(&mut viewer, 320);
    assert_eq!(viewer.world().state().turn.active_team_number, 2);
    assert!(viewer.weapon_panel_open());
    assert!(!viewer.weapon_panel_active());
    viewer.return_to_replay();
    assert!(viewer.weapon_panel_open());
    viewer.toggle_inventory_pin();
    assert!(!viewer.weapon_panel_open());
}

#[test]
fn inventory_click_uses_hud_pixels_and_can_finish_the_round() {
    let mut v = demo(100);
    let graphics = ow_themes::mask_recipe::PreparedMask::from_toml(include_str!(
        "../../../User/Mods/Graphics/Minimal/pack.toml"
    ))
    .unwrap();
    v.install(graphics);
    assert!(v.take_over());
    v.adapt_view(1280, 720);
    v.set_inventory_visible(Some(true));
    let baseline = v.draw_window(1280, 720, 65536).0.to_vec();
    let before = v.world().checksum().unwrap();
    // Moving the pointer changes the hovered row and the footer, without selecting it.
    for y in [634, 646] {
        v.set_inventory_pointer(Some((1170, y)));
        let pixels = v.draw_window(1280, 720, 65536).0;
        let mut changes = 0;
        for (i, (a, b)) in baseline.iter().zip(pixels).enumerate() {
            if a != b {
                changes += 1;
                assert!((1062..1272).contains(&(i % 1280)));
                assert!((i / 1280).abs_diff(y as usize) < 12 || (652..672).contains(&(i / 1280)));
            }
        }
        assert!(changes > 0);
    }
    v.set_inventory_pointer(None);
    assert!(baseline == v.draw_window(1280, 720, 65536).0);
    assert_eq!(before, v.world().checksum().unwrap());
    // Last of three visible inventory rows is Surrender.
    assert!(v.game_pointer(1170, 646, true));
    step(&mut v, 1);
    assert_eq!(v.world().state().team(1).unwrap().selected_weapon_id, 58);
    v.game_key(GameKey::Fire, true);
    step(&mut v, 1);
    v.game_key(GameKey::Fire, false);
    for _ in 0..100 {
        let status = v.update(Duration::from_millis(500), 50, true, |_| true);
        if status == ow_viewer::Progress::Returned {
            break;
        }
    }
    assert!(!v.playing_locally());
    assert!(!v.clock().playback_paused());
    assert_eq!(
        v.world().checksum().unwrap(),
        demo(100).world().checksum().unwrap()
    );
    assert!(!v.ended());
    assert!(v.round_announcements().is_empty());
    assert_eq!(v.position(), 100);
    v.update(Duration::from_millis(20), 50, true, |_| true);
    assert_eq!(v.position(), 101);
}

#[test]
fn walk_frames_never_slide_between_cycle_origins() {
    use ow_scene::{MotionSample, Scene, VisualObjectKind};
    for (direction, locked) in [
        (GameKey::Right, false),
        (GameKey::Left, false),
        (GameKey::Left, true),
    ] {
        let mut v = demo(100);
        assert!(v.take_over());
        if locked {
            v.game_key(GameKey::LockFacing, true);
        }
        v.game_key(direction, true);
        let mut jumps = 0;
        let mut previous = None;
        for _ in 0..55 {
            let sample = MotionSample::capture_world(v.world());
            step(&mut v, 1);
            let mut scene = Scene::from_world(v.world());
            let Some(i) = scene.objects.iter().position(|o| {
                o.kind == VisualObjectKind::Worm
                    && o.sprite.is_some_and(|s| s.sprite_code & 65535 == 137)
            }) else {
                continue;
            };
            let current = scene.objects[i].sprite.unwrap();
            if previous.is_some_and(|x: i32| x.abs_diff(current.position.0) >= 6) {
                jumps += 1;
            }
            previous = Some(current.position.0);
            for t in [0, 16384, 32768, 49152, 65535] {
                scene = Scene::from_world(v.world());
                assert!(sample.apply(&mut scene, t));
                let shown = scene.objects[i].sprite.unwrap();
                assert_eq!(shown.phase, current.phase);
                assert_eq!(
                    shown.position.0,
                    current.position.0,
                    "at tick {} fraction {t}",
                    v.world().frame().0
                );
            }
        }
        assert!(
            jumps >= 1,
            "no cycle reset for {direction:?}, locked={locked}"
        );
    }
}

#[test]
fn continuous_sprites_still_interpolate_and_slope_variants_do_not_blend() {
    use ow_scene::{MotionSample, Scene, VisualObjectKind};
    let v = demo(100);
    let mut scene = Scene::from_world(v.world());
    let index = scene
        .objects
        .iter()
        .position(|o| o.sprite.is_some())
        .unwrap();
    for (kind, code, slope, expected) in [
        (VisualObjectKind::Projectile, 137, 0, (104, 2000)),
        (VisualObjectKind::Worm, 140, 0, (108, 3000)),
        (VisualObjectKind::Worm, 142, 0, (108, 3000)),
        (VisualObjectKind::Worm, 138, 1, (104, 3000)),
    ] {
        let o = &mut scene.objects[index];
        o.kind = kind;
        o.position = (100, 100);
        let s = o.sprite.as_mut().unwrap();
        s.sprite_code = code;
        s.position = o.position;
        s.phase = 1000;
        s.slope = 0;
        let sample = MotionSample::capture(&scene);
        scene.frame += 1;
        let o = &mut scene.objects[index];
        o.position = (108, 104);
        let s = o.sprite.as_mut().unwrap();
        s.position = o.position;
        s.phase = 3000;
        s.slope = slope;
        assert!(sample.apply(&mut scene, 32768));
        let shown = scene.objects[index].sprite.unwrap();
        assert_eq!((shown.position.0, shown.phase), expected);
        assert_eq!(shown.position.1, 102);
    }
}

#[test]
fn shot_review_replays_inputs_and_restores_the_live_world() {
    for cancel in [false, true] {
        let mut v = demo(100);
        assert!(v.take_over());
        assert!(!v.toggle_shot_replay());
        v.game_key(GameKey::Fire, true);
        step(&mut v, 10);
        let charging = v.world().checksum().unwrap();
        assert!(!v.toggle_shot_replay());
        v.game_key(GameKey::Fire, false);
        step(&mut v, 35);
        let end = (v.world().frame(), v.world().checksum().unwrap());
        assert!(v.toggle_shot_replay());
        assert!(v.reviewing_shot());
        let review = v.visible_scene();
        assert_eq!(review.review_clock().as_deref(), Some("--;-0.90"));
        assert!(!review.extra_info);
        assert_eq!(review.wind_drop(), 0);
        assert!(matches!(
            v.display_mode(),
            ow_scene::DisplayMode::Review {
                remaining: 1..,
                elapsed: 0
            }
        ));
        assert!(!v.request_round_end(true));
        v.game_key(GameKey::Right, true);
        step(&mut v, 10);
        assert_eq!(v.world().checksum().unwrap(), charging);
        if cancel {
            v.game_key(GameKey::Fire, true);
        } else {
            step(&mut v, 35);
        }
        assert!(!v.reviewing_shot());
        assert_eq!((v.world().frame(), v.world().checksum().unwrap()), end);
        let restored = v.visible_scene();
        assert_eq!(restored.wind_drop(), if cancel { 9 } else { 32 });
        assert!(restored.review_clock().is_some());
        step(&mut v, 2);
        assert!(v.visible_scene().review_clock().is_none());
        assert_eq!(v.position(), 100);
    }
}

#[test]
fn jump_sequences_reach_the_simulation() {
    use GameKey::{Jump as J, VerticalJump as V};
    let trajectory = |keys: &[GameKey]| {
        let mut v = demo(100);
        assert!(v.take_over());
        let start = ow_scene::active_worm_position(v.world()).unwrap();
        for tick in 0..31 {
            if let Some(&key) = keys.get(tick) {
                v.game_key(key, true);
            }
            step(&mut v, 1);
            if let Some(&key) = keys.get(tick) {
                v.game_key(key, false);
            }
        }
        let end = ow_scene::active_worm_position(v.world()).unwrap();
        (end.0 - start.0, end.1 - start.1)
    };
    let forward = trajectory(&[J]);
    let backward = trajectory(&[J, J]);
    let vertical = trajectory(&[V]);
    let flip = trajectory(&[V, V]);
    assert!(forward.0 * backward.0 < 0, "{forward:?} {backward:?}");
    assert_eq!(vertical.0, 0);
    assert!(flip.0 * backward.0 > 0);
    assert_ne!(flip, backward);
    assert_eq!(trajectory(&[V, J]), backward);
    assert_eq!(trajectory(&[V, V, J]), backward);
}

#[test]
fn match_hud_follows_the_fork_and_restores_replay_precision() {
    use ow_scene::{DisplayMode, DisplayOptions, Scene, VisualObjectKind as Kind, WormInfo};
    let mut v = demo(100);
    let initial = v.world().checksum().unwrap();
    for live in [false, true] {
        if live {
            assert!(v.take_over());
        }
        let mut scene = Scene::from_world(v.world());
        let opts = DisplayOptions {
            mode: v.display_mode(),
            ..Default::default()
        };
        let index = scene
            .objects
            .iter()
            .position(|o| o.kind == Kind::Worm)
            .unwrap();
        let mine = scene.objects.len();
        let mut o = scene.objects[index].clone();
        o.kind = Kind::Mine;
        o.timer_millis = Some(2120);
        o.phase = 0;
        o.active = false;
        scene.objects.push(o.clone());
        o.kind = Kind::Projectile;
        o.timer_millis = Some(3100);
        o.countdown_window = 3000;
        scene.objects.push(o.clone());
        o.timer_millis = Some(2080);
        scene.objects.push(o);
        scene.apply_display(v.world(), opts);
        scene.hud.timer_team = Some(1);
        scene.hud.display_turn_millis = 2010;
        scene.hud.round_countdown_ms = 60010;
        scene.hud.display_retreat = false;
        scene.hud.turn_counts_up = false;
        assert_eq!(scene.turn_clock(), if live { "3" } else { "2.01" });
        assert_eq!(
            scene.round_clock().unwrap(),
            if live { "01:01" } else { "01:00.01" }
        );
        assert_eq!(
            scene.object_caption(&scene.objects[mine]).as_deref(),
            (!live).then_some("2.12")
        );
        scene.objects[mine].fixed_mine_fuse = true;
        scene.objects[mine].timer_millis = Some(0);
        assert_eq!(
            scene.object_caption(&scene.objects[mine]).as_deref(),
            (!live).then_some("0")
        );
        assert_eq!(
            scene.object_caption(&scene.objects[mine + 1]).as_deref(),
            (!live).then_some("3.10")
        );
        assert_eq!(
            scene.object_caption(&scene.objects[mine + 2]).unwrap(),
            if live { "3" } else { "2.08" }
        );
        scene.worm_info = WormInfo::Hidden;
        assert_eq!(
            scene.object_caption(&scene.objects[mine + 2]).as_deref(),
            Some("3")
        );
        assert!(scene.object_caption(&scene.objects[mine + 1]).is_none());
        assert!(scene.object_caption(&scene.objects[mine]).is_none());
    }
    v.return_to_replay();
    assert_eq!(v.display_mode(), DisplayMode::Replay);
    assert_eq!(v.world().checksum().unwrap(), initial);
}

#[test]
fn walking_hides_aim_and_selection_uses_a_temporary_message() {
    use ow_scene::{DisplayOptions, Scene, WormState};
    let mut v = demo(100);
    assert!(v.take_over());
    v.game_key(GameKey::Right, true);
    step(&mut v, 10);
    let scene = Scene::from_world(v.world());
    assert!(
        scene
            .objects
            .iter()
            .any(|o| o.active && o.state == Some(WormState::Walking as i32))
    );
    assert!(scene.aim.is_none());
    v.game_key(GameKey::Right, false);
    v.game_key(GameKey::WeaponGroup(12), true);
    step(&mut v, 8);
    let options = DisplayOptions {
        mode: v.display_mode(),
        ..Default::default()
    };
    let mut scene = Scene::from_world(v.world());
    scene.apply_display(v.world(), options);
    let name = scene
        .language()
        .display_weapon_label(scene.hud.weapon.unwrap())
        .unwrap();
    assert!(scene.board.as_ref().unwrap().text.contains(name));
    step(&mut v, 180);
    let mut scene = Scene::from_world(v.world());
    scene.apply_display(v.world(), options);
    assert!(scene.board.is_none());
}
#[test]
fn menu_commands_do_not_edit_the_recording() {
    let mut v = demo(100);
    assert!(!v.request_round_end(true));
    let before = v.world().checksum().unwrap();
    for draw in [false, true] {
        assert!(v.take_over());
        assert!(v.request_round_end(draw));
        for _ in 0..10 {
            if v.step().unwrap() == ReplayAdvanceResult::PlaybackEnded {
                break;
            }
        }
        let turn = &v.world().state().turn;
        if draw {
            assert!(turn.round_finished != 0 || v.world().round_conclusion().ending());
        } else {
            assert_eq!(turn.round_time_remaining_ms.0, 0);
            assert!(
                v.world()
                    .state()
                    .round_initialization
                    .rules
                    .base
                    .round_ends_when_timer_expires
                    || turn.turns_until_sudden_death == 1,
                "unexpected countdown {}",
                turn.turns_until_sudden_death
            );
        }
        v.return_to_replay();
        assert_eq!(v.world().checksum().unwrap(), before);
    }
}

#[test]
fn alliance_visibility_is_independent_of_replay_timing() {
    use ow_scene::{DisplayMode, DisplayOptions, Scene, VisualObjectKind as Kind};
    let v = demo(100);
    let world = v.world();
    let mut scene = Scene::from_world(world);
    let enemy = scene.teams.iter().find(|t| t.active).unwrap().id;
    let team = scene.teams.iter_mut().find(|t| t.active).unwrap();
    team.utilities |= 8;
    team.target = Some((14, 47));
    let ally = scene.teams.iter().find(|t| t.id != enemy).unwrap().alliance;
    scene.apply_display(
        world,
        DisplayOptions {
            mode: DisplayMode::Play,
            alliance: Some(ally),
            ..Default::default()
        },
    );
    assert_eq!(scene.tabs().len(), 1);
    assert!(
        scene
            .teams
            .iter()
            .find(|t| t.active)
            .unwrap()
            .target
            .is_none()
    );
    assert!(
        !scene
            .objects
            .iter()
            .any(|o| o.kind == Kind::Worm && o.team == Some(enemy))
    );
    assert!(scene.aim.is_none() && scene.hud.weapon.is_none());
    scene.show_inventory(world);
    assert_eq!(scene.stock_alliance, Some(ally));

    let mut replay = Scene::from_world(world);
    replay
        .teams
        .iter_mut()
        .find(|t| t.active)
        .unwrap()
        .utilities |= 8;
    replay.apply_display(
        world,
        DisplayOptions {
            extra: false,
            alliance: Some(ally),
            ..Default::default()
        },
    );
    assert!(!replay.extra_info);
    assert!(
        replay
            .objects
            .iter()
            .any(|o| o.team == Some(enemy) && o.invisible)
    );
    assert_eq!(replay.tabs().len(), 2);
}

#[test]
fn replay_inventory_tabs_survive_pack_redraw_without_selecting_weapons() {
    let mut v = demo(100);
    let before = v.world().checksum().unwrap();
    v.install(
        ow_themes::mask_recipe::PreparedMask::from_toml(include_str!(
            "../../../User/Mods/Graphics/Minimal/pack.toml"
        ))
        .unwrap(),
    );
    v.adapt_view(1280, 720);
    v.set_inventory_visible(Some(true));
    let _ = v.draw_window(1280, 720, 65536);
    let [l, t, r, b] = v.hud_feedback().inventory_bounds.unwrap();
    assert!(l <= 1280 - 187 && t <= 720 - 44 && r >= 1280 - 13 && b >= 720 - 25);
    assert!(v.game_pointer(1280 - 187 + 12, 720 - 34, true));
    let a = v.draw_window(1280, 720, 65536).0.to_vec();
    assert!(v.game_pointer(1280 - 187 + 29 + 12, 720 - 34, true));
    assert!(a != v.draw_window(1280, 720, 65536).0);
    assert_eq!(before, v.world().checksum().unwrap());
}

#[test]
fn transport_overlays_end_on_retreat_and_ready_lines_survive_blink() {
    use ow_scene::{DisplayOptions, Scene, VisualObjectKind};
    let viewer = demo(100);
    let mut scene = Scene::from_world(viewer.world());
    let worm = scene
        .objects
        .iter_mut()
        .find(|o| o.kind == VisualObjectKind::Worm)
        .unwrap();
    worm.active = true;
    worm.icon = Some((6, 65536));
    worm.fuel = Some(28);
    scene.hud.retreating = true;
    scene.apply_display(viewer.world(), DisplayOptions::default());
    assert!(
        scene
            .objects
            .iter()
            .all(|o| o.icon.is_none() && o.fuel.is_none())
    );
    scene.hud.retreating = false;
    scene.hud.hot_seat_remaining_ms = 9000;
    scene.frame = 24;
    let (ink, ready) = scene.ready_prompt().unwrap();
    assert!(matches!(ink, ow_scene::ChatColour::Plain));
    scene.frame = 25;
    let (ink, next) = scene.ready_prompt().unwrap();
    assert!(matches!(ink, ow_scene::ChatColour::Team(_)));
    assert_eq!(ready, next);
}

#[test]
fn fuse_labels_have_priority_and_change_at_three_seconds() {
    use ow_scene::{Scene, VisualObjectKind};
    let viewer = demo(100);
    let mut scene = Scene::from_world(viewer.world());
    let mut projectile = scene.objects[0].clone();
    projectile.kind = VisualObjectKind::Projectile;
    projectile.position = (100, 50);
    projectile.timer_millis = Some(3000);
    scene.frame = 25;
    let label = scene.projectile_label(&projectile).unwrap();
    assert_eq!(label.center, (82, 32));
    assert!(!label.warning && !label.highlight);
    projectile.timer_millis = Some(2980);
    assert!(scene.projectile_label(&projectile).unwrap().highlight);
    scene.frame = 50;
    let label = scene.projectile_label(&projectile).unwrap();
    assert!(label.warning && !label.highlight);
    scene.objects.insert(0, projectile);
    assert_eq!(
        scene.label_order().last().unwrap().kind,
        VisualObjectKind::Projectile
    );
}

#[test]
fn round_opening_fades_once_and_damage_stops_rising() {
    use ow_scene::{DisplayOptions, Scene, VisualObjectKind};
    let viewer = demo(100);
    let mut scene = Scene::from_world(viewer.world());
    let mut previous = 257;
    for frame in 0..=17 {
        scene.frame = frame;
        scene.apply_display(viewer.world(), DisplayOptions::default());
        assert!(scene.hud.transition < previous);
        previous = scene.hud.transition;
    }
    assert_eq!(previous, 0);
    let worm = scene
        .objects
        .iter_mut()
        .find(|o| o.kind == VisualObjectKind::Worm)
        .unwrap();
    worm.position = (50, 100);
    for (q, y) in [(0, 58), (16384, 31), (32768, 3), (65536, 3)] {
        worm.damage_popup = Some((b"79", q));
        assert_eq!(worm.damage_center(), (50, y));
    }
}

#[test]
fn short_fuses_survive_hidden_names_but_do_not_leak_precise_times() {
    use ow_scene::{DisplayMode, DisplayOptions, Scene, VisualObjectKind, WormInfo};
    let viewer = demo(100);
    for mode in [DisplayMode::Play, DisplayMode::Replay] {
        for hidden in [false, true] {
            let mut scene = Scene::from_world(viewer.world());
            if hidden {
                scene.worm_info = WormInfo::Hidden;
            }
            let mut shot = scene.objects[0].clone();
            shot.kind = VisualObjectKind::Projectile;
            shot.countdown_window = 3000;
            scene.objects.clear();
            for ms in [3020, 3000, 2980, 0, 1000] {
                shot.timer_millis = Some(ms);
                shot.submerged = ms == 1000;
                scene.objects.push(shot.clone());
            }
            scene.apply_display(
                viewer.world(),
                DisplayOptions {
                    mode,
                    ..Default::default()
                },
            );
            let precise = !hidden && mode == DisplayMode::Replay;
            let captions: Vec<_> = scene
                .objects
                .iter()
                .map(|o| scene.object_caption(o))
                .collect();
            assert_eq!(captions[0].as_deref(), precise.then_some("3.02"));
            assert_eq!(captions[1].as_deref(), precise.then_some("3.00"));
            assert_eq!(
                captions[2].as_deref(),
                Some(if precise { "2.98" } else { "3" })
            );
            assert_eq!(captions[3..], [None, None]);
            assert_eq!(scene.objects[1].timer_millis, precise.then_some(3000));
        }
    }
}

#[test]
fn local_display_preserves_replay_preferences_and_hides_enemy_targets() {
    use ow_scene::{DisplayMode, DisplayOptions, Scene};
    let mut viewer = demo(100);
    assert!(viewer.visible_scene().extra_info);
    assert!(viewer.take_over());
    viewer.toggle_extra_info();
    let mut scene = Scene::from_world(viewer.world());
    let owner = scene.teams.iter().find(|t| t.active).unwrap().alliance;
    for team in &mut scene.teams {
        team.target = Some((1, 2));
    }
    scene.hud.display_retreat = true;
    scene.hud.retreating = false;
    scene.hud.speed = 32768;
    scene.apply_display(
        viewer.world(),
        DisplayOptions {
            mode: DisplayMode::Play,
            ..Default::default()
        },
    );
    assert!(!scene.hud.display_retreat);
    assert_eq!(scene.speed_label().as_deref(), Some("0.500\u{d7}"));
    for team in &scene.teams {
        assert_eq!(team.target.is_some(), team.alliance == owner);
    }
    viewer.return_to_replay();
    let mut replay = viewer.visible_scene();
    assert!(replay.extra_info);
    replay.hud.speed = 32768;
    assert_eq!(replay.speed_label().as_deref(), Some("0.50000\u{d7}"));
    replay.hud.round_countdown_ms = 0;
    replay.hud.display_retreat = false;
    assert_eq!(replay.round_clock().as_deref(), Some("00:00.00"));
}

#[test]
fn laser_sweeps_in_world_pixels_and_stops_at_water() {
    let viewer = demo(100);
    let mut scene = viewer.visible_scene();
    scene.hud.laser = true;
    scene.water_surface_y_px = 300;
    scene.aim = Some(ow_scene::AimView {
        origin: (0, 0),
        target: (80, 0),
        charge: 0,
        mode: ow_scene::AimMode::Direction,
        direction: 0,
        phase: 0,
        looking_left: false,
        pointer: None,
        ray: Some([(0, 0), (65536, 0)]),
        laser: true,
        teleport: false,
    });
    scene.frame = 0;
    assert_eq!(scene.laser_points().last(), Some((400, 0)));
    scene.frame = 1;
    assert_eq!(scene.laser_points().next(), Some((1, 0)));
    scene.frame = 10;
    assert_eq!(scene.laser_points().last(), Some((390, 0)));
    scene.aim.as_mut().unwrap().ray = Some([(0, 0), (0, 65536)]);
    scene.water_surface_y_px = 50;
    assert_eq!(scene.laser_points().collect::<Vec<_>>(), [(0, 10), (0, 30)]);
    scene.hud.laser = false;
    assert_eq!(scene.laser_points().next(), None);
}

#[test]
fn translucent_tags_and_chat_transitions_leave_the_world_unchanged() {
    let mut viewer = demo(100);
    viewer.install(
        ow_themes::mask_recipe::PreparedMask::from_toml(include_str!(
            "../../../User/Mods/Graphics/Minimal/pack.toml"
        ))
        .unwrap(),
    );
    viewer.adapt_view(800, 600);
    let initial = viewer.world().checksum().unwrap();
    let paint = |v: &mut OwnedViewer, ms| {
        v.set_ui_time(ms);
        v.draw_window(800, 600, 65536);
        v.hud_feedback().chat_progress.unwrap()
    };
    assert_eq!(paint(&mut viewer, 100), 0);
    assert_eq!(viewer.visible_chat_height(600), 0);
    viewer.camera_input(
        ow_viewer::CameraInput {
            dragging: true,
            ..Default::default()
        },
        0,
        -10000,
    );
    viewer.ease_camera(Duration::from_secs(2));
    let roof = viewer.viewport().world(400, 0);
    viewer.toggle_worm_info_opacity();
    viewer.toggle_chat();
    assert_eq!(paint(&mut viewer, 101), 0);
    let halfway = paint(&mut viewer, 181);
    assert!((1..u16::MAX).contains(&halfway));
    let partial_height = viewer.visible_chat_height(600);
    assert!(partial_height > 0);
    // At fractional zoom the camera rounds to whole world pixels.
    let check_roof = |v: &OwnedViewer, y| {
        let edge = v.viewport().world(400, y);
        assert_eq!(edge.0, roof.0);
        assert!(edge.1.abs_diff(roof.1) <= 1, "{edge:?} vs {roof:?}");
    };
    check_roof(&viewer, partial_height);
    assert_eq!(paint(&mut viewer, 181), halfway);
    assert_eq!(paint(&mut viewer, 261), u16::MAX);
    let full_height = viewer.visible_chat_height(600);
    assert!(full_height > partial_height);
    check_roof(&viewer, full_height);
    viewer.chat_ui().unwrap().input('/');
    let footer = |v: &mut OwnedViewer, ms| {
        v.set_ui_time(ms);
        v.draw_window(800, 600, 65536).0[800 * 132..800 * 148].to_vec()
    };
    let with_cursor = footer(&mut viewer, 262);
    assert_ne!(with_cursor, footer(&mut viewer, 762));
    viewer.resize_chat(2);
    paint(&mut viewer, 780);
    assert!(viewer.visible_chat_height(600) > full_height);
    check_roof(&viewer, viewer.visible_chat_height(600));
    viewer.toggle_chat();
    paint(&mut viewer, 800);
    assert!(viewer.visible_chat_height(600) > 0);
    assert!(viewer.chat_height(600).is_none());
    assert_eq!(paint(&mut viewer, 970), 0);
    assert_eq!(viewer.viewport().world(400, 0), roof);
    assert_eq!(viewer.visible_chat_height(600), 0);
    assert_eq!(viewer.world().checksum().unwrap(), initial);
}

#[test]
fn inactive_teams_and_poison_use_scene_visibility() {
    use ow_scene::WormInfo;
    let viewer = demo(100);
    let mut scene = viewer.visible_scene();
    let team = &mut scene.teams[0];
    team.passive = true;
    assert_eq!(team.visible_rows(WormInfo::Full), WormInfo::Health);
    assert_eq!(team.visible_rows(WormInfo::Hidden), WormInfo::Hidden);
    assert_eq!(team.worm_label_offset(), 40);
    let mut worm = scene.objects[0].clone();
    worm.poisoned = true;
    scene.frame = 24;
    assert!(!scene.poison_warning(&worm));
    scene.frame = 25;
    assert!(scene.poison_warning(&worm));
}

#[test]
fn inventory_counts_are_distinct_from_hover_names_and_delays() {
    let v = demo(100);
    let mut scene = v.visible_scene();
    scene.show_inventory(v.world());
    let owner = scene.teams.iter().find(|t| t.active).unwrap().alliance;
    assert!(!scene.foreign_stock());
    scene.stock_alliance = Some(
        scene
            .teams
            .iter()
            .find(|t| t.alliance != owner)
            .unwrap()
            .alliance,
    );
    assert!(scene.foreign_stock());
    scene.inventory = vec![(1, -1), (2, 7)];
    scene.delays = vec![(2, 3)];
    assert!(scene.inventory_columns(1).1.is_empty());
    let (name, stock) = scene.inventory_columns(2);
    assert!(name.ends_with("(3)"));
    assert_eq!(stock, "x7");
}

#[test]
fn manual_pan_expires_and_movement_recovers_focus() {
    use ow_viewer::CameraInput;
    for key in [GameKey::Right, GameKey::Jump] {
        let mut v = demo(100);
        v.adapt_view(640, 360);
        assert!(v.take_over());
        let start = ow_scene::active_worm_position(v.world()).unwrap().0;
        let dx = if start > 800 { -640 } else { 640 };
        let normal = CameraInput::default();
        v.camera_input(normal, dx, 0);
        v.ease_camera(Duration::from_secs(1));
        let panned = v.viewport().center.0;
        assert!((start - panned).abs() > 200);
        v.game_key(key, true);
        step(&mut v, 1);
        v.game_key(key, false);
        step(&mut v, 12);
        assert_eq!(v.viewport().center.0, panned);
        step(&mut v, 87);
        v.game_key(key, true);
        step(&mut v, 1);
        v.game_key(key, false);
        step(&mut v, 15);
        let x = ow_scene::active_worm_position(v.world()).unwrap().0;
        assert!(
            (v.viewport().center.0 - x).abs() < (panned - x).abs(),
            "{key:?} {x} {panned} {:?}",
            v.viewport().center
        );
    }
}

#[test]
fn home_recovers_from_manual_navigation_without_playing_or_seeking() {
    use ow_viewer::CameraInput;
    let mut v = demo(100);
    v.adapt_view(640, 360);
    v.clock_mut().pause(true);
    let at = v.position();
    let x = ow_scene::active_worm_position(v.world()).unwrap().0;
    v.camera_input(
        CameraInput {
            scroll_lock: true,
            ..Default::default()
        },
        if x > 800 { -640 } else { 640 },
        0,
    );
    v.ease_camera(Duration::from_secs(1));
    let before = (v.viewport().center.0 - x).abs();
    v.camera_input(
        CameraInput {
            home: true,
            scroll_lock: true,
            ..Default::default()
        },
        100,
        0,
    );
    v.center_worm();
    v.ease_camera(Duration::from_secs(1));
    assert!((v.viewport().center.0 - x).abs() < before);
    assert_eq!(at, v.position());
}

#[test]
fn locked_pointer_pans_in_the_same_direction_and_unlock_stops_motion() {
    let mut viewer = demo(100);
    viewer.adapt_view(640, 360);
    viewer.clock_mut().pause(true);
    let at = viewer.position();
    let start = viewer.viewport().center;
    let dx = if start.0 > 800 { -64 } else { 64 };
    viewer.camera_motion(dx, 0, 1);
    viewer.ease_camera(Duration::from_secs(1));
    assert_eq!(viewer.viewport().center, start);

    viewer.set_pointer_locked(true);
    viewer.camera_pan_button(true);
    viewer.camera_motion(dx, 0, 1);
    viewer.ease_camera(Duration::from_secs(1));
    let moved = viewer.viewport().center;
    assert_eq!((moved.0 - start.0).signum(), dx.signum());

    viewer.camera_motion(dx, 0, 1);
    viewer.set_pointer_locked(false);
    viewer.ease_camera(Duration::from_secs(1));
    assert_eq!(viewer.viewport().center, moved);
    assert_eq!(viewer.position(), at);
}

#[test]
fn vertical_input_keeps_the_worm_in_camera_focus() {
    for key in [GameKey::Up, GameKey::Down] {
        let mut v = demo(100);
        assert!(v.take_over());
        let (x, y) = ow_scene::active_worm_position(v.world()).unwrap();
        v.game_key(key, true);
        step(&mut v, 1);
        let focus = &v.world().state().transient.camera_view_target;
        let bounds = focus.grouped_by_reason[1].expect("local worm focus");
        assert!((bounds.left.floor_pixels()..=bounds.right.floor_pixels()).contains(&x));
        assert!((bounds.top.floor_pixels()..=bounds.bottom.floor_pixels()).contains(&y));
    }
}

#[test]
fn home_tracks_a_moving_worm_and_returns_after_a_drag() {
    use ow_viewer::CameraInput;
    let mut v = demo(100);
    v.adapt_view(640, 360);
    v.zoom(1, (320, 180));
    v.zoom(1, (320, 180));
    assert!(v.take_over());
    let home = CameraInput {
        home: true,
        scroll_lock: true,
        ..Default::default()
    };
    v.camera_input(home, 0, 0);
    let initial = ow_scene::active_worm_position(v.world()).unwrap().0;
    let key = if initial > 800 {
        GameKey::Left
    } else {
        GameKey::Right
    };
    v.game_key(key, true);
    step(&mut v, 60);
    v.game_key(key, false);
    step(&mut v, 35);
    let x = ow_scene::active_worm_position(v.world()).unwrap().0;
    assert_ne!(initial, x);
    assert!(
        (v.viewport().center.0 - x).abs() <= 1,
        "{initial} {x} {:?}",
        v.viewport()
    );
    let drag = CameraInput {
        dragging: true,
        ..home
    };
    v.camera_input(drag, if x > 800 { -400 } else { 400 }, 0);
    v.ease_camera(Duration::from_secs(1));
    let panned = v.viewport().center;
    step(&mut v, 3);
    assert_eq!(v.viewport().center, panned);
    v.camera_input(home, 300, 0);
    step(&mut v, 40);
    assert!((v.viewport().center.0 - x).abs() <= 1);
}

fn armed_demo() -> OwnedViewer {
    let mut replay = ow_setup::ReplayLimits::NATIVE
        .parse(include_bytes!(
            "../../../tests/fixtures/quartz-slate.WAgame"
        ))
        .unwrap();
    for w in &mut replay.header.setup.scheme.weapons {
        w.ammo = 1;
        w.delay = 0;
    }
    for team in &mut replay.header.setup.alliances {
        team.weapon_inventory_bytes = None;
    }
    let (game, _) = ow_setup::prepare_replay(replay, Default::default(), |_| Ok(None)).unwrap();
    let mut v = OwnedViewer::open_unrendered(game, PlaybackEnd::StopAtStreamEnd);
    step(&mut v, 100);
    assert!(v.take_over());
    v
}

fn teleport_demo() -> OwnedViewer {
    let mut v = armed_demo();
    // Cycle to Teleport.
    for _ in 0..4 {
        v.game_key(GameKey::WeaponGroup(8), true);
        step(&mut v, 1);
    }
    assert_eq!(v.world().state().team(1).unwrap().selected_weapon_id, 40);
    v
}

#[test]
fn teleport_click_resolves_terrain_before_the_shot() {
    let mut v = teleport_demo();
    let (x, y) = ow_scene::active_worm_position(v.world()).unwrap();
    let [cx, cy] = v.world().state().cursor.map(|c| c.floor_pixels());
    let aim = [x + 25, y + 4];
    assert!(v.game_motion(aim[0] - cx, aim[1] - cy, false));
    step(&mut v, 1);
    assert_eq!(v.world().state().cursor.map(|c| c.floor_pixels()), aim);
    assert!(v.game_motion(0, 0, true));
    step(&mut v, 1);
    let spot = v.world().state().cursor.map(|c| c.floor_pixels());
    assert_ne!(aim, spot);
    step(&mut v, 110);
    assert_eq!(
        ow_scene::active_worm_position(v.world()),
        Some((spot[0], spot[1]))
    );
}

#[test]
fn home_moves_the_local_target_once_without_locking_out_aim() {
    let mut v = teleport_demo();
    let (x, y) = ow_scene::active_worm_position(v.world()).unwrap();
    assert!(v.game_motion(100, 30, false));
    step(&mut v, 1);
    v.home_cursor();
    v.camera_input(
        ow_viewer::CameraInput {
            home: true,
            ..Default::default()
        },
        0,
        0,
    );
    step(&mut v, 1);
    let cursor = |v: &OwnedViewer| v.world().state().cursor.map(|c| c.floor_pixels());
    assert_eq!(cursor(&v), [x, y - 32]);
    assert!(ow_scene::home_position(v.world(), false).is_none());
    assert!(v.game_motion(90, 15, false));
    step(&mut v, 3);
    assert_eq!(cursor(&v), [x + 90, y - 17]);
}

#[test]
fn suicide_bomber_remains_a_collision_target_during_the_countdown() {
    let mut v = armed_demo();
    for _ in 0..4 {
        v.game_key(GameKey::WeaponGroup(4), true);
        step(&mut v, 1);
        v.game_key(GameKey::WeaponGroup(4), false);
    }
    assert_eq!(v.world().state().team(1).unwrap().selected_weapon_id, 19);
    v.game_key(GameKey::Fire, true);
    step(&mut v, 2);
    v.game_key(GameKey::Fire, false);
    for _ in 0..60 {
        let w = v.world();
        assert_eq!(
            w.state().worm(1, 1).unwrap().state(),
            ow_sim::worms::WormState::SuicideBomber
        );
        let tasks = w.tasks();
        let body = tasks
            .physics_body(tasks.registered(2, 17).unwrap())
            .unwrap();
        assert!(body.physics_enabled);
        assert_eq!(body.motion_lock, 1);
        step(&mut v, 1);
    }
    step(&mut v, 12);
    assert_ne!(
        v.world().state().worm(1, 1).unwrap().state(),
        ow_sim::worms::WormState::SuicideBomber
    );
}

#[test]
fn girder_wraps_through_all_orientations_without_walking() {
    let mut v = armed_demo();
    for _ in 0..3 {
        v.game_key(GameKey::WeaponGroup(7), true);
        step(&mut v, 1);
    }
    assert_eq!(v.world().state().team(1).unwrap().selected_weapon_id, 34);
    let pos = ow_scene::active_worm_position(v.world());
    for (key, expected) in [
        (GameKey::Left, 18),
        (GameKey::Left, 17),
        (GameKey::Right, 18),
        (GameKey::Right, 1),
    ] {
        v.game_key(key, true);
        step(&mut v, 1);
        v.game_key(key, false);
        assert_eq!(
            v.world()
                .state()
                .team(1)
                .unwrap()
                .placement_cursor_mask_index,
            expected
        );
    }
    assert_eq!(ow_scene::active_worm_position(v.world()), pos);
}

#[test]
fn weapon_group_starts_from_equipped_weapon() {
    let mut v = armed_demo();
    assert_eq!(v.world().state().team(1).unwrap().selected_weapon_id, 1);
    v.game_key(GameKey::WeaponGroup(1), true);
    step(&mut v, 1);
    assert_eq!(v.world().state().team(1).unwrap().selected_weapon_id, 2);
}

#[test]
fn held_fire_starts_charging_after_marking_homing_target() {
    let mut v = armed_demo();
    v.game_key(GameKey::WeaponGroup(1), true);
    step(&mut v, 15);
    v.game_key(GameKey::Fire, true);
    assert!(v.game_motion(40, -90, false));
    assert!(v.game_motion(0, 0, true));
    step(&mut v, 15);
    let state = v.world().state();
    assert_eq!(state.team(1).unwrap().weapon_target_marked, 1);
    assert_eq!(
        state.worm(1, 1).unwrap().state(),
        ow_sim::worms::WormState::Charging
    );
    v.game_key(GameKey::Fire, false);
    step(&mut v, 15);
    assert_ne!(
        v.world().state().worm(1, 1).unwrap().state(),
        ow_sim::worms::WormState::Charging
    );
}

#[test]
fn timeline_scan_matches_linear_play_and_survives_rewinds_and_local_play() {
    let mut viewer = demo(0);
    let mut scan = viewer.timeline_scan().unwrap();
    let length = loop {
        if let Some(length) = viewer.scan_slice(&mut scan, 23).unwrap() {
            break length;
        }
    };
    assert_eq!(length, 1600);
    assert_eq!(viewer.position(), 0);
    let linear = demo(length);
    let turns = &linear.timeline().turns;
    assert_eq!(viewer.timeline().turns, *turns);
    assert_eq!(
        turns.iter().map(|t| t.start).collect::<Vec<_>>(),
        [1, 651, 1301]
    );
    assert_ne!(turns[0].color, turns[1].color);
    assert_eq!(turns[0].color, turns[2].color);
    viewer.seek_replay_frame(800).unwrap();
    assert!(viewer.take_over());
    step(&mut viewer, 50);
    viewer.return_to_replay();
    viewer.previous_turn();
    viewer.update(Duration::ZERO, 1000, false, |_| true);
    assert_eq!(viewer.position(), 1);
    viewer.skip_turn();
    viewer.update(Duration::ZERO, 1000, false, |_| true);
    assert_eq!(viewer.position(), 651);
    assert_eq!(viewer.timeline().turns, *turns);
    let mut early = demo(100);
    early.skip_turn();
    assert!(matches!(
        early.target(),
        Some(ow_viewer::SeekTarget::NextTurn(_))
    ));
    assert_eq!(early.seek_origin(), 100);
    early.update(Duration::ZERO, 1000, false, |_| true);
    assert_eq!(early.position(), 651);
}
