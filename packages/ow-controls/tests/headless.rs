// SPDX-License-Identifier: 0BSD
use ow_controls::{ControlScope, GameKey, PlayerInput, local_context, local_step};
use ow_input::{InputStream, TickBuffer, TickError};
use ow_sim::RoundWorld;
use ow_types::{GameInputEvent as Event, TeamNumber, WeaponCode, WormControl};

fn start() -> RoundWorld {
    start_with_weapons(false)
}

fn start_with_weapons(armed: bool) -> RoundWorld {
    // Use only the map and initial round setup. No command stream is played.
    let mut replay = ow_setup::ReplayLimits::NATIVE
        .parse(include_bytes!(
            "../../../tests/fixtures/quartz-slate.WAgame"
        ))
        .unwrap();
    if armed {
        for weapon in &mut replay.header.setup.scheme.weapons {
            weapon.ammo = 1;
            weapon.delay = 0;
        }
        for alliance in &mut replay.header.setup.alliances {
            alliance.weapon_inventory_bytes = None;
        }
    }
    let (game, _) = ow_setup::prepare_replay(replay, Default::default(), |_| Ok(None)).unwrap();
    let mut world = game.world.fork_local();
    for _ in 0..100 {
        world.step(local_step(&[]), &mut Vec::new()).unwrap();
    }
    assert_eq!(world.state().turn.active_team_number, 1);
    world
}

#[test]
fn buffered_commands_reproduce_local_simulation() {
    let mut world = start();
    let mut peer = world.clone();
    let mut player = PlayerInput::new(ControlScope::Team(TeamNumber(1)));
    let mut history = Vec::new();
    let mut local = InputStream::default();
    let mut remote = InputStream::default();
    let mut ticks = TickBuffer::new(0, 79);
    for tick in 0..80 {
        match tick {
            0 => player.key(world.state(), GameKey::Right, true),
            10 => player.key(world.state(), GameKey::Right, false),
            20 => player.key(world.state(), GameKey::Fire, true),
            34 => player.release(world.state()),
            _ => {}
        }
        let actions = player.sample(world.state());
        if tick < 10 {
            assert!(matches!(
                actions.as_slice(),
                [Event::Control {
                    control: WormControl::Right,
                    pressed: true,
                    ..
                }]
            ));
        }
        if tick == 34 {
            assert!(matches!(
                actions.as_slice(),
                [Event::Control {
                    control: WormControl::SpacebarAction,
                    pressed: false,
                    ..
                }]
            ));
        }
        local
            .step(&mut world, &actions, local_context(), &mut Vec::new())
            .unwrap();
        history.push((actions, world.checksum().unwrap()));
    }
    for (tick, (actions, _)) in history.iter().enumerate().rev() {
        if tick != 0 {
            assert!(ticks.pop_ready().is_none());
        }
        ticks.insert(tick as u64, actions.clone()).unwrap();
    }
    assert_eq!(ticks.insert(0, Vec::new()), Err(TickError::Duplicate));
    assert_eq!(ticks.insert(80, Vec::new()), Err(TickError::TooFarAhead));
    for (original, expected) in history {
        let actions = ticks.pop_ready().unwrap();
        assert_eq!(actions, original);
        remote
            .step(&mut peer, &actions, local_context(), &mut Vec::new())
            .unwrap();
        assert_eq!(peer.checksum().unwrap(), expected);
    }
    assert_eq!(ticks.insert(0, Vec::new()), Err(TickError::Late));
}

#[test]
fn team_scope_rejects_foreign_turns_and_discards_stale_input() {
    let mut world = start();
    let mut first = PlayerInput::new(ControlScope::Team(TeamNumber(1)));
    let mut second = PlayerInput::new(ControlScope::Team(TeamNumber(2)));
    let mut shared = PlayerInput::new(ControlScope::AllTeams);
    second.key(world.state(), GameKey::Right, true);
    assert!(!second.select_weapon(world.state(), WeaponCode(1)));
    assert!(!second.pointer(&world, 100, 100, true));
    assert!(second.sample(world.state()).is_empty());
    first.key(world.state(), GameKey::Left, true);
    shared.key(world.state(), GameKey::Left, true);
    assert!(shared.select_weapon(world.state(), WeaponCode(57)));
    for _ in 0..4000 {
        world.step(local_step(&[]), &mut Vec::new()).unwrap();
        if second.target(world.state()).is_some() {
            break;
        }
    }
    assert!(second.target(world.state()).is_some());
    assert!(shared.sample(world.state()).is_empty());
    assert!(first.sample(world.state()).is_empty());
    assert!(second.sample(world.state()).is_empty());
    for controller in [&mut second, &mut shared] {
        controller.key(world.state(), GameKey::Right, true);
        assert!(
            matches!(controller.sample(world.state()).as_slice(),[Event::Control{target,..}] if target.team==TeamNumber(2))
        );
        controller.key(world.state(), GameKey::Right, false);
        assert!(controller.sample(world.state()).is_empty());
    }
}

#[test]
fn simultaneous_controls_follow_tick_order_and_walk_pause() {
    use GameKey::*;
    let world = start();
    let mut s = world.state().clone();
    s.round_initialization.rules.extended.skipwalking_mode = 1;
    s.round_initialization.rules.version.logic.0 = 500;
    s.worm_mut(1, 1).unwrap().state_code = 102;
    let mut p = PlayerInput::new(ControlScope::AllTeams);
    for k in [Jump, Left, Down, LockFacing, VerticalJump] {
        p.key(&s, k, true);
    }
    let controls = |events: Vec<Event>| {
        events
            .into_iter()
            .map(|e| match e {
                Event::Control { control, .. } => control,
                _ => panic!(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        controls(p.sample(&s)),
        [WormControl::UpwardJumpOrBackflip, WormControl::JumpOrDetach]
    );
    assert_eq!(
        controls(p.sample(&s)),
        [WormControl::Left, WormControl::KeepWormFacing]
    );
    p.key(&s, Left, false);
    assert_eq!(
        controls(p.sample(&s)),
        [WormControl::DownArrow, WormControl::KeepWormFacing]
    );
    p.key(&s, Down, false);
    assert!(p.sample(&s).is_empty());
}

#[test]
fn remote_trigger_follows_transport_and_does_not_repeat() {
    let world = start();
    let mut s = world.state().clone();
    let t = s.team_mut(1).unwrap();
    t.registered_remote_trigger_count = 1;
    t.active_projectile_count = 1;
    let mut p = PlayerInput::new(ControlScope::AllTeams);
    for (state, key) in [
        (101, GameKey::Fire),
        (123, GameKey::Jump),
        (120, GameKey::Jump),
    ] {
        s.worm_mut(1, 1).unwrap().state_code = state;
        p.key(&s, key, true);
        assert!(matches!(
            p.sample(&s).as_slice(),
            [Event::Control {
                control: WormControl::TriggerSelfManagedWeapon,
                ..
            }]
        ));
        p.key(&s, key, false);
        assert!(p.sample(&s).is_empty());
    }
}

#[test]
fn targeting_does_not_pass_keys_to_worm() {
    let world = start();
    let mut s = world.state().clone();
    s.team_mut(1).unwrap().traits.needs_mouse_target = true;
    let mut p = PlayerInput::new(ControlScope::AllTeams);
    for k in [
        GameKey::Jump,
        GameKey::Fire,
        GameKey::VerticalJump,
        GameKey::Up,
        GameKey::Left,
    ] {
        p.key(&s, k, true);
    }
    assert!(p.sample(&s).is_empty());
    assert!(p.sample(&s).is_empty());
}

#[test]
fn pending_detonation_is_local_and_consumed_once() {
    let world = start();
    let mut s = world.state().clone();
    let team = s.team_mut(1).unwrap();
    team.active_projectile_count = 1;
    team.registered_remote_trigger_count = 1;
    let mut p = PlayerInput::new(ControlScope::AllTeams);
    let request = |team| ow_sim::GameEvent::Notification {
        sender: world.tasks().root().unwrap(),
        kind: ow_sim::GameMessageCode::PENDING_REMOTE_DETONATION,
        words: vec![team],
    };
    p.observe(&s, &[request(2)]);
    assert!(p.sample(&s).is_empty());
    p.observe(&s, &[request(1)]);
    assert!(matches!(
        p.sample(&s).as_slice(),
        [Event::Control {
            control: WormControl::TriggerSelfManagedWeapon,
            ..
        }]
    ));
    assert!(p.sample(&s).is_empty());
}

#[test]
fn press_released_before_poll_does_not_start_a_shot_or_move() {
    let w = start();
    let mut input = PlayerInput::new(ControlScope::AllTeams);
    for key in [GameKey::Fire, GameKey::Left, GameKey::Jump] {
        input.key(w.state(), key, true);
        input.key(w.state(), key, false);
    }
    assert!(input.sample_in_world(&w).is_empty());
}

#[test]
fn steering_hands_held_keys_back_to_worm_once() {
    let w = start();
    let mut s = w.state().clone();
    let mut p = PlayerInput::new(ControlScope::AllTeams);
    let t = s.team_mut(1).unwrap();
    t.active_projectile_count = 1;
    t.active_roaming_flight_count = 1;
    p.key(&s, GameKey::VerticalJump, true);
    p.key(&s, GameKey::Left, true);
    assert!(matches!(
        p.sample(&s).as_slice(),
        [Event::Control {
            control: WormControl::SteerFlyingWeaponLeft,
            ..
        }]
    ));
    let t = s.team_mut(1).unwrap();
    t.active_projectile_count = 0;
    t.active_roaming_flight_count = 0;
    assert!(matches!(
        p.sample(&s).as_slice(),
        [
            Event::Control {
                control: WormControl::Left,
                ..
            },
            Event::Control {
                control: WormControl::UpwardJumpOrBackflip,
                ..
            }
        ]
    ));
    assert!(matches!(
        p.sample(&s).as_slice(),
        [Event::Control {
            control: WormControl::Left,
            ..
        }]
    ));
}

#[test]
fn simultaneous_settings_are_polled_by_value_and_low_bounce_first() {
    use ow_types::WeaponParameterChange::*;
    let w = start();
    let mut s = w.state().clone();
    let t = s.team_mut(1).unwrap();
    t.traits.display_weapon_fuse = true;
    t.traits.display_grenade_bounce = true;
    let mut p = PlayerInput::new(ControlScope::AllTeams);
    for key in [
        GameKey::Bounce(true),
        GameKey::Number(5),
        GameKey::Bounce(false),
        GameKey::Number(2),
    ] {
        p.key(&s, key, true);
    }
    let settings = |events: Vec<Event>| {
        events
            .into_iter()
            .map(|e| match e {
                Event::SetWeaponSetting { setting, .. } => setting,
                _ => panic!(),
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        settings(p.sample(&s)),
        [
            FuseSecondsMinusOne(1),
            FuseSecondsMinusOne(4),
            BounceHeight(0)
        ]
    );
    assert_eq!(settings(p.sample(&s)), [BounceHeight(1)]);
    assert!(p.sample(&s).is_empty());
}

#[test]
fn targeting_reports_the_initial_cursor_once_and_respects_an_immediate_click() {
    let mut world = start_with_weapons(true);
    let mut input = PlayerInput::new(ControlScope::AllTeams);
    assert!(input.select_weapon(world.state(), WeaponCode(2)));
    let actions = input.sample_in_world(&world);
    let mut events = Vec::new();
    world.step(local_step(&actions), &mut events).unwrap();
    input.observe(world.state(), &events);

    let [x, y] = world.state().cursor.map(|p| p.floor_pixels());
    assert_eq!(
        input.sample_in_world(&world),
        [Event::CursorMovement {
            team: TeamNumber(1),
            x,
            y
        }]
    );
    input.observe(world.state(), &events);
    assert!(input.sample_in_world(&world).is_empty());

    let mut click = PlayerInput::new(ControlScope::AllTeams);
    click.observe(world.state(), &events);
    assert!(click.move_pointer(&world, 8, 3, false));
    assert!(click.move_pointer(&world, 0, 0, true));
    assert!(matches!(
        click.sample_in_world(&world).as_slice(),
        [Event::ClickWeaponTarget { x: px, y: py, .. }] if i32::from(*px) == x + 8 && i32::from(*py) == y + 3
    ));
}
