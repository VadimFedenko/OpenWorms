// SPDX-License-Identifier: 0BSD
//! Stock game setup only reads the recording. It is not a graphics loader.

use crate::{
    LandscapeArtwork, LoadedReplay, PreparedMatch, ReplayOpening, RoundMapResources,
    RoundSetupError,
    embedded_timings::{self, DEBRIS_SPRITE_ID},
    initialize_map_header, land, legacy_foreground, replay_request,
    stock_game_resources::{self, DEBRIS_CLOCK},
    stock_terrain_geometry::{self, IndexedTheme},
};
use ow_formats::{
    Replay,
    dir::WaDirArchive,
    maps::{MapSelector, map_selector},
    terrain_sync::{EmbeddedTerrain, read_terrain_sync},
};
use ow_sim::sync::Checksum;
use ow_sim::{
    RoundSpecification, RoundWorld,
    init::{
        HostConfigurationFlags, LegacyRubberWormPolicy, RoundInitialization, RoundSetupRequest,
        finalize_round_settings,
    },
    landgen::{
        FIRST_MASK_ONLY_TERRAIN_LOGIC, GeneratedLandscape, LandscapeBuildLimits, LandscapeInput,
        TerrainThemeGraphics, build_land_with_directory, placement::attempt_count, seeded_request,
        terrain_theme_directory,
    },
};
use std::sync::Arc;

/// Build from the replay and the stock simulation tables.
pub fn load_replay(
    bytes: &[u8],
    host: HostConfigurationFlags,
) -> Result<(LoadedReplay, LandscapeArtwork), RoundSetupError> {
    load_replay_with_map_source(bytes, host, |_| Ok(None))
}

/// Resolve an original map only for recordings that reference it by name.
pub fn load_replay_with_map_source(
    bytes: &[u8],
    host: HostConfigurationFlags,
    read_named: impl FnOnce(&[u8]) -> Result<Option<Vec<u8>>, RoundSetupError>,
) -> Result<(LoadedReplay, LandscapeArtwork), RoundSetupError> {
    prepare_replay(crate::ReplayLimits::NATIVE.parse(bytes)?, host, read_named)
}

/// Prepare an already decoded recording, including one decoded with host limits.
pub fn prepare_replay(
    replay: Replay,
    host: HostConfigurationFlags,
    read_named: impl FnOnce(&[u8]) -> Result<Option<Vec<u8>>, RoundSetupError>,
) -> Result<(LoadedReplay, LandscapeArtwork), RoundSetupError> {
    prepare_replay_with_indices(replay, host, read_named, Some(IndexedTheme::STOCK_DATA))
}

/// Prepare with the stock index table supplied by the host rather than linked in.
/// Pass None to learn whether this replay needs the table. If requested, supply
/// the unchanged classes.deflate from the same build, not replay-provided data.
pub fn prepare_replay_with_indices(
    replay: Replay,
    host: HostConfigurationFlags,
    read_named: impl FnOnce(&[u8]) -> Result<Option<Vec<u8>>, RoundSetupError>,
    stock_indices: Option<&[u8]>,
) -> Result<(LoadedReplay, LandscapeArtwork), RoundSetupError> {
    let mut request = replay_request(&replay, host)?;
    let map_resources = if let Some(terrain) = read_terrain_sync(&replay.header.trailing)? {
        RoundMapResources::TerrainSync(Arc::new(terrain))
    } else if request.map.kind == -2
        && let Some(image) = read_named(ow_types::bytes_before_nul(&request.map.name))?
    {
        RoundMapResources::NamedImage(image.into())
    } else {
        RoundMapResources::Stock
    };
    let start = |request: &RoundSetupRequest| {
        let prepared = prepare(request, &replay.map_data, &map_resources, stock_indices)?;
        start_replay(prepared, &map_resources)
    };
    let (mut world, mut frame_zero_checksum, mut art) = start(&request)?;

    // Stock schemes can use the same bytes as historical RubberWorm overrides.
    // In auto mode only, try a fresh stock world on an opening mismatch.
    // Never patch the checksum or the world: keep the original diagnostics unless
    // the stock world independently reproduces the recorded opening checksum.
    if request.host.legacy_rubberworm == LegacyRubberWormPolicy::FromReplay
        && world
            .state()
            .round_initialization
            .rules
            .version
            .uses_rubberworm()
        && let Some(recorded) = opening_checksum(&replay, &world, frame_zero_checksum)
        && recorded != frame_zero_checksum
    {
        request.host.legacy_rubberworm = LegacyRubberWormPolicy::Off;
        match start(&request) {
            Ok((stock, checksum, stock_art)) if checksum == recorded => {
                (world, frame_zero_checksum, art) = (stock, checksum, stock_art);
            }
            Err(RoundSetupError::StockIndicesRequired) => {
                return Err(RoundSetupError::StockIndicesRequired);
            }
            _ => {}
        }
    }
    Ok((
        LoadedReplay {
            replay,
            world,
            frame_zero_checksum,
            map_resources,
        },
        art,
    ))
}

impl LoadedReplay {
    /// Reuse these inputs with this recording's map descriptor for another round.
    pub fn map_resources(&self) -> &RoundMapResources {
        &self.map_resources
    }

    /// Do not advertise a guessed profile on empty or mismatched recordings.
    pub fn rubberworm_detected(&self) -> bool {
        self.world
            .state()
            .round_initialization
            .rules
            .version
            .uses_rubberworm()
            && !self.replay.replay_events.is_empty()
            && (!ReplayOpening::new(&self.world).required
                || opening_checksum(&self.replay, &self.world, self.frame_zero_checksum)
                    == Some(self.frame_zero_checksum))
    }
}

fn opening_checksum(replay: &Replay, world: &RoundWorld, computed: Checksum) -> Option<Checksum> {
    let opening = ReplayOpening::new(world);
    if !opening.required {
        return None;
    }
    let mut records = replay.replay_events.iter();
    let first = records
        .by_ref()
        .take_while(|c| opening.allowed_before_start(c))
        .find(|c| c.engine_message_code == 9)?;
    let recorded = Checksum(first.word(0)?.cast_unsigned());
    // A peer can confirm the original checksum in the same submission (0x6B).
    let implicit = replay
        .header
        .requires_implicit_replay_frames(replay.replay_container_version);
    if recorded != computed
        && records
            .take_while(|c| {
                c.engine_message_code != 2
                    && !(implicit && matches!(c.engine_message_code, 0 | 8 | 108))
            })
            .any(|c| {
                c.engine_message_code == 107 && c.zero_padded_word(0).cast_unsigned() == computed.0
            })
    {
        return Some(computed);
    }
    Some(recorded)
}

fn start_replay(
    prepared: PreparedMatch,
    map_resources: &RoundMapResources,
) -> Result<(RoundWorld, Checksum, LandscapeArtwork), RoundSetupError> {
    let embedded = match map_resources {
        RoundMapResources::TerrainSync(terrain) => Some(Arc::clone(terrain)),
        _ => None,
    };
    let land = &prepared.spec.land;
    let art = LandscapeArtwork {
        palette: land.palette.clone(),
        terrain_theme_directory: land.terrain_theme_directory.clone(),
        water_graphics_directory: land.water_graphics_directory.clone(),
        foreground_palette_offset: prepared.foreground_palette_offset,
        themed: prepared.themed,
        embedded,
    };
    let world = RoundWorld::start(prepared.spec)?;
    let checksum = world.checksum().map_err(RoundSetupError::Faulted)?;
    Ok((world, checksum, art))
}

/// Prepare a new match whose map needs no resources beyond the descriptor and stock data.
pub fn prepare_match(
    request: &RoundSetupRequest,
    map_descriptor_bytes: &[u8],
) -> Result<RoundSpecification, RoundSetupError> {
    prepare_match_with_resources(request, map_descriptor_bytes, &RoundMapResources::Stock)
}

/// Prepare a new match with the map's resolved inputs, using the same builder as replay setup.
/// If reusing a recording's map, pass its descriptor and [LoadedReplay::map_resources].
pub fn prepare_match_with_resources(
    request: &RoundSetupRequest,
    map_descriptor_bytes: &[u8],
    map_resources: &RoundMapResources,
) -> Result<RoundSpecification, RoundSetupError> {
    Ok(prepare(
        request,
        map_descriptor_bytes,
        map_resources,
        Some(IndexedTheme::STOCK_DATA),
    )?
    .spec)
}

/// A stock theme is functional geometry. An embedded theme is part of the map,
/// while stock indexed themes reproduce the checksum of old versions.
struct Terrain<'a> {
    logic: i32,
    embedded: Option<WaDirArchive<'a>>,
    stock_indices: Option<&'a [u8]>,
    indexed: Option<IndexedTheme>,
    stock_themed: bool,
    named: bool,
}

impl Terrain<'_> {
    fn indexed(&mut self, directory: &str) -> Result<&IndexedTheme, RoundSetupError> {
        if self.indexed.is_none() {
            self.indexed = Some(IndexedTheme::load(
                directory,
                self.logic,
                self.stock_indices,
            )?);
        }
        Ok(self.indexed.as_ref().expect("loaded terrain indices"))
    }

    fn build(
        &mut self,
        directory: &str,
        classic: bool,
        quota: u16,
        palette: Vec<[u8; 3]>,
        with_decorations: bool,
    ) -> Result<TerrainThemeGraphics, RoundSetupError> {
        if let Some(archive) = &self.embedded {
            return land::archive_theme(archive, classic, quota, palette);
        }
        if self.logic < FIRST_MASK_ONLY_TERRAIN_LOGIC || self.named {
            self.stock_themed = self.named;
            return self.indexed(directory)?.build(classic, quota != 0, palette);
        }
        let with_decorations = classic && with_decorations;
        let data = stock_terrain_geometry::surface(directory, with_decorations)
            .ok_or_else(|| RoundSetupError::InvalidResource(directory.into()))?;
        self.stock_themed = classic
            || quota != 0
            || stock_terrain_geometry::colour_map_uses_debris(directory, &palette);
        Ok(data.build(classic, quota != 0, palette))
    }
}

fn prepare(
    request: &RoundSetupRequest,
    map_descriptor_bytes: &[u8],
    map_resources: &RoundMapResources,
    stock_indices: Option<&[u8]>,
) -> Result<PreparedMatch, RoundSetupError> {
    let mut pre = initialize_map_header(request, map_descriptor_bytes)?;
    let (embedded, named_image) = match map_resources {
        RoundMapResources::Stock => (None, None),
        RoundMapResources::NamedImage(image) if pre.map.kind == -2 => (None, Some(image.as_ref())),
        RoundMapResources::TerrainSync(terrain) => (Some(terrain.as_ref()), None),
        RoundMapResources::NamedImage(_) => return Err(RoundSetupError::InvalidMap),
    };
    let logic = pre.rules.version.logic.0;
    let mut terrain = Terrain {
        stock_indices,
        logic,
        embedded: embedded
            .map(|theme| WaDirArchive::parse(&theme.level_dir))
            .transpose()?,
        indexed: None,
        stock_themed: false,
        named: named_image.is_some(),
    };
    let mut land = build_replay_land(
        &pre,
        map_descriptor_bytes,
        embedded,
        named_image,
        |directory, classic, quota, palette, decorations| {
            terrain.build(directory, classic, quota, palette, decorations)
        },
    )?;
    let mut resources = stock_game_resources::stock_game_resources(logic)?;
    if let Some(water) = embedded.and_then(|theme| theme.water_dir.as_deref()) {
        land.water_graphics_directory
            .clone_from(&land.terrain_theme_directory);
        embedded_timings::use_embedded_water_timings(water, logic, &mut resources.sprite_timings)?;
    }
    finalize_round_settings(&mut pre, &land);
    for (flag, team) in pre
        .russian_voice_pack
        .iter_mut()
        .zip(request.teams.iter().flatten())
    {
        *flag = usize::try_from(team.owner_machine_or_cpu_code)
            .ok()
            .and_then(|i| request.players.get(i))
            .and_then(Option::as_ref)
            .is_some_and(|p| matches!(p.voice_pack_country, 15 | 42));
    }
    let (foreground_palette_offset, themed) =
        if logic < FIRST_MASK_ONLY_TERRAIN_LOGIC || embedded.is_some() {
            legacy_foreground::bind_indexed(&mut land, logic, |directory, bank| {
                if let Some(archive) = &terrain.embedded {
                    Ok((
                        bank.image(archive, "soil.img")?,
                        bank.image(archive, "grass.img")?,
                    ))
                } else {
                    terrain
                        .indexed(directory)?
                        .soil_and_grass(|rgb| bank.index(rgb))
                }
            })?
        } else {
            (0, terrain.stock_themed)
        };
    if themed {
        if let Some(theme) = embedded {
            embedded_timings::use_embedded_debris_timing(
                &theme.level_dir,
                &mut resources.sprite_timings,
            )?;
        } else {
            resources.sprite_timings[DEBRIS_SPRITE_ID] = Some(DEBRIS_CLOCK);
        }
    }
    Ok(PreparedMatch {
        spec: RoundSpecification {
            round_initialization: pre,
            land,
            round_game_resources: resources,
        },
        themed,
        foreground_palette_offset,
    })
}

fn build_replay_land(
    pre: &RoundInitialization,
    map_descriptor_bytes: &[u8],
    embedded: Option<&EmbeddedTerrain>,
    named_image: Option<&[u8]>,
    load_theme: impl FnOnce(
        &str,
        bool,
        u16,
        Vec<[u8; 3]>,
        bool,
    ) -> Result<TerrainThemeGraphics, RoundSetupError>,
) -> Result<GeneratedLandscape, RoundSetupError> {
    let logic = pre.rules.version.logic.0;
    Ok(match (map_selector(map_descriptor_bytes)?, embedded) {
        (MapSelector::Seeded(_), None) => {
            let (request, ending_seed) = seeded_request(pre.map.seed, logic);
            let directory = terrain_theme_directory(request.terrain_theme_index, false, "Data")?;
            let decorations = attempt_count(request.terrain_decoration_density_percent) > 0;
            let theme = load_theme(&directory, true, 18, Vec::new(), decorations)?;
            let mut land = build_land_with_directory(
                LandscapeInput::Generated(request),
                LandscapeBuildLimits::default(),
                &theme,
                "Data",
                directory,
            )?;
            land.setup_random_seed = ending_seed;
            land
        }
        (MapSelector::Named { name, seed }, None) => {
            let name = String::from_utf8_lossy(ow_types::bytes_before_nul(name));
            let bytes = named_image.ok_or_else(|| {
                RoundSetupError::NamedLandscapeRequired(name.clone().into_owned())
            })?;
            let mut palette = Vec::new();
            let img = ow_formats::img::decode_img_picture(
                bytes,
                ow_formats::img::PixelRowAlignment::None,
                |rgb| land::register(&mut palette, rgb),
            )?
            .image;
            if img.bits_per_pixel != 8 {
                return Err(RoundSetupError::InvalidResource(format!(
                    "named map {name} must be an 8-bit IMG"
                )));
            }
            let picture = land::indexed_terrain_picture(img);
            let directory = terrain_theme_directory(21, true, "Data")?;
            let theme = load_theme(&directory, false, 18, palette, false)?;
            build_land_with_directory(
                LandscapeInput::Named {
                    name: &name,
                    picture: &picture,
                    setup_random_seed: seed,
                },
                pre.landscape_build_constraints(),
                &theme,
                "Data",
                directory,
            )?
        }
        (MapSelector::Theme(_), _) => {
            let (map, directory) = land::themed_descriptor(map_descriptor_bytes, embedded)?;
            let decorations = attempt_count(map.header.object_percentage) > 0;
            land::build_theme_map(
                map,
                directory,
                pre.setup_random_seed,
                pre.landscape_build_constraints(),
                |directory, classic, quota, palette| {
                    load_theme(directory, classic, quota, palette, decorations)
                },
            )?
        }
        _ => return Err(RoundSetupError::UnsupportedMap),
    })
}

pub struct IndexedForeground {
    pub initial: Arc<ow_sim::landgen::Picture>,
    pub material: Arc<ow_sim::landgen::TerrainMaterial>,
    pub palette: Vec<[u8; 3]>,
    pub level: Option<Arc<[u8]>>,
}

/// Redraw a stock map with its historical palette. The output is presentation
/// only; it is never submitted to RoundWorld or its checksum verifier.
pub fn indexed_stock_artwork(
    replay: &Replay,
    initial: &RoundWorld,
    read_theme: impl FnOnce(&str) -> std::io::Result<Vec<u8>>,
) -> Result<IndexedForeground, RoundSetupError> {
    let pre = &initial.state().round_initialization;
    let mut level = None;
    let mut land = build_replay_land(
        pre,
        &replay.map_data,
        None,
        None,
        |directory, classic, quota, palette, _| {
            let bytes = read_theme(directory).map_err(|error| {
                RoundSetupError::InvalidResource(format!(r"{directory}\Level.dir: {error}"))
            })?;
            let theme =
                land::archive_theme(&WaDirArchive::parse(&bytes)?, classic, quota, palette)?;
            level = Some(Arc::from(bytes));
            Ok(theme)
        },
    )?;
    let palette = std::mem::take(&mut land.palette);
    let mut visual =
        ow_sim::state::Landscape::new(land, pre.rules.version.legacy_build_165_compatibility)?;
    let canonical = &initial.state().landscape;
    // The binary roof is added after texturing, not part of the coloured pixels.
    if initial.state().has_cavern_ceiling_or_indestructible_border {
        visual.border(pre.map_indestructible_border);
    }
    if visual.collision_mask != canonical.collision_mask
        || visual.render_visibility_mask != canonical.render_visibility_mask
    {
        return Err(RoundSetupError::InvalidResource(
            "Legacy terrain geometry differs from the replay".into(),
        ));
    }
    Ok(IndexedForeground {
        initial: visual.art,
        material: visual.material,
        palette,
        level,
    })
}
/// Terrain-only path for replay thumbnails. Never place teams or start a round.
pub fn preview_landscape(
    replay: &Replay,
    root: &std::path::Path,
) -> Result<GeneratedLandscape, RoundSetupError> {
    let request = replay_request(replay, Default::default())?;
    let pre = initialize_map_header(&request, &replay.map_data)?;
    let terrain = read_terrain_sync(&replay.header.trailing)?;
    let named = if request.map.kind == -2 {
        std::fs::read(root.join(crate::named_map_path(&request.map.name)?)).ok()
    } else {
        None
    };
    build_replay_land(
        &pre,
        &replay.map_data,
        terrain.as_ref(),
        named.as_deref(),
        |directory, classic, quota, palette, _| {
            let file;
            let bytes = if let Some(t) = &terrain {
                t.level_dir.as_slice()
            } else {
                file = std::fs::read(root.join(directory).join("Level.dir"))
                    .map_err(|e| RoundSetupError::InvalidResource(e.to_string()))?;
                &file
            };
            land::archive_theme(&WaDirArchive::parse(bytes)?, classic, quota, palette)
        },
    )
}
