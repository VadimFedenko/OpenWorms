use crate::RoundSetupError;
use ow_formats::{Replay, Scheme};
use ow_sim::init::*;
use ow_types::EmulatedEngineVersion;

mod builtin_stock;

pub fn landscape_request(data: &[u8]) -> Result<LandscapeSetupRequest, RoundSetupError> {
    use ow_formats::maps::{MapSelector, map_selector};
    Ok(match map_selector(data)? {
        MapSelector::Theme(kind) => LandscapeSetupRequest {
            kind,
            ..Default::default()
        },
        MapSelector::Named { seed, name } => LandscapeSetupRequest {
            kind: -2,
            seed,
            name: name.to_vec(),
        },
        MapSelector::Seeded(seed) => LandscapeSetupRequest {
            kind: -1,
            seed,
            ..Default::default()
        },
        MapSelector::Numbered { .. } => return Err(RoundSetupError::UnsupportedMap),
    })
}

/// Expand a WSC or embedded replay scheme to the engine's active options.
pub fn active_scheme(s: &Scheme) -> Result<[u8; 402], RoundSetupError> {
    let mut bytes = [0; 402];
    if !matches!((s.version, s.weapons.len()), (1, 45) | (2 | 3, 64)) || s.extended.len() > 110 {
        return Err(RoundSetupError::InvalidScheme);
    }
    bytes[..36].copy_from_slice(&s.options);
    for (row, w) in bytes[36..292]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(&s.weapons)
    {
        row.copy_from_slice(&[
            w.ammo.cast_unsigned(),
            w.power.cast_unsigned(),
            w.delay.cast_unsigned(),
            w.crate_drop_probability,
        ]);
    }
    bytes[292..].copy_from_slice(&s.extended_options());
    Ok(bytes)
}

pub fn replay_request(
    replay: &Replay,
    host: HostConfigurationFlags,
) -> Result<RoundSetupRequest, RoundSetupError> {
    let h = &replay.header;
    let m = &h.setup;
    if m.players.len() > 13 || h.teams.len() > 6 || m.alliances.len() > 6 {
        return Err(StartError::InvalidRoster.into());
    }
    let session = SessionRules {
        logic: EmulatedEngineVersion(h.emulated_game_engine_version),
        replay_container_version: replay.replay_container_version,
        replay_header_version: h.replay_header_version,
        build: h.build.map_or(-1, u32::cast_signed),
        online_replay: h.online_replay,
        network_recording_mode: h.network_recording_mode,
        playback: true,
        suppress_online_settle_auto_finish: true,
        network: false,
    };
    let mut req = RoundSetupRequest::new(session, active_scheme(&m.scheme)?, m.seed);
    // Format 2 embeds the active scheme without a preset number.
    if let Some(id) = m.scheme.builtin {
        req.preset_weapon_stock = builtin_stock::for_scheme(id);
    }
    req.map = landscape_request(&replay.map_data)?;
    req.replay_timestamp_history = h
        .recording_timestamps_with_kind
        .iter()
        .rev()
        .copied()
        .collect();
    req.host = host;
    req.default_blood_level = m.configured_blood_level;
    req.default_rope_knocking_setting = m.default_rope_knocking;
    req.local_machine_slot =
        m.local_machine_slot
            .unwrap_or(if m.players.iter().any(Option::is_some) {
                255
            } else {
                0
            });
    req.recorded_game_id = m.recorded_game_id.clone();
    for (out, slot) in req.players.iter_mut().zip(&m.players) {
        let Some(p) = slot else { continue };
        *out = Some(PlayerSetupEntry {
            name: p.name.clone(),
            info: p.connected_client_info.clone(),
            voice_pack_country: p.voice_pack_country,
            wormnet_health_bar_flame_style: p.wormnet_health_bar_flame_style,
        });
    }
    for (out, slot) in req.teams.iter_mut().zip(&h.teams) {
        let Some(t) = slot else { continue };
        if t.owner_machine_or_cpu_code < 0 {
            return Err(RoundSetupError::CpuControlledTeam);
        }
        *out = Some(TeamSetupEntry {
            owner_machine_or_cpu_code: t.owner_machine_or_cpu_code,
            alliance_colour_index: t.alliance_colour_index,
            wins: t.wins,
            name: t.name.clone(),
            worms: core::array::from_fn(|i| {
                t.roster_worm_names.get(i).cloned().unwrap_or_default()
            }),
            number_of_worms: t.number_of_worms,
            handicap: t.handicap,
            non_playing_team_flag: t.non_playing_team_flag,
            special_team_weapon: t.special_team_weapon,
            gravestone_selection_raw: t.gravestone_selection_raw.into(),
            speech_from_data: t.builtin_speech_from_game_data != 0,
            voice_soundbank: t.voice_soundbank.clone(),
            fanfare: t.fanfare.clone(),
            replay_fanfare_flag_raw: t.replay_fanfare_flag_raw,
            save_index: t.save_index.into(),
            team_flag_palette: t.team_flag_palette.clone(),
            gravestone_palette: t.gravestone_palette.clone(),
            team_flag_pixels: t.team_flag_pixels.clone(),
            gravestone_pixels: t.gravestone_pixels.clone(),
        });
    }
    req.alliances.previous_round_count_or_legacy_selector =
        m.previous_round_count_or_legacy_selector;
    req.alliances.starting_alliance_index = m.starting_alliance_index.unwrap_or(0);
    req.alliances.worm_selection_mode = m.worm_selection_mode;
    for row in &m.alliances {
        let ammo = match &row.weapon_inventory_bytes {
            None => None,
            Some(b) if b.len() == 142 => Some(core::array::from_fn(|i| {
                i16::from_le_bytes([b[2 * i], b[2 * i + 1]])
            })),
            _ => return Err(StartError::InvalidRoster.into()),
        };
        req.alliances.rows.push((row.initial_team, ammo));
    }
    Ok(req)
}
