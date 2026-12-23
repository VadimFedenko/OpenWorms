// SPDX-License-Identifier: 0BSD
use super::*;

const CLI_USAGE: &str = "openworms.exe [--user-dir <folder>] [--game <folder>] [--graphics <id>] [--theme <folder-or-zip>] [--fps <n>] [--no-interpolation] [--background] [--pack <folder>] [--overrides <folder>] [--sound-pack <folder>] [--speech <bank-or-folder>] [--volume <0..100>] [--music-volume <0..100>] [--no-sound] [replay.WAgame]";

struct Options {
    theme: Option<PathBuf>,
    root_override: Option<PathBuf>,
    overrides: Option<PathBuf>,
    file: Option<PathBuf>,
}

fn parse_options(
    settings: &mut AppSettings,
    language: &Language,
    args: Vec<std::ffi::OsString>,
) -> Result<Options> {
    let value_required = |option| language.message("cli.option_value", &[("option", option)]);
    let mut args = args.into_iter();
    let mut theme = None;
    let mut root_override = None;
    let mut overrides = settings.resources.overrides.clone();
    let mut file = None;
    while let Some(arg) = args.next() {
        if arg == "--theme" {
            theme = Some(PathBuf::from(
                args.next().ok_or_else(|| value_required("--theme"))?,
            ));
        } else if arg == "--graphics" {
            settings.display.graphics = args
                .next()
                .ok_or_else(|| value_required("--graphics"))?
                .to_string_lossy()
                .into_owned();
        } else if arg == "--fps" {
            let value = args
                .next()
                .ok_or_else(|| value_required("--fps"))?
                .to_string_lossy()
                .parse::<u32>()?;
            if value > MAX_FPS {
                return Err(language.text("cli.fps_too_high").into());
            }
            settings.display.fps = Some(value);
        } else if arg == "--no-interpolation" {
            settings.display.interpolation = false;
        } else if arg == "--background" {
            settings.display.background = Some(true);
        } else if arg == "--no-sound" {
            settings.audio.enabled = false;
        } else if arg == "--volume" {
            settings.audio.volume = sound::parse_volume_percent(args.next(), language)?;
            settings.audio.replay_volume = Some(settings.audio.volume);
        } else if arg == "--music-volume" {
            settings.audio.music_volume = sound::parse_volume_percent(args.next(), language)?;
        } else if arg == "--speech" {
            settings.audio.speech = Some(
                args.next()
                    .ok_or_else(|| value_required("--speech"))?
                    .to_string_lossy()
                    .into_owned(),
            );
        } else if arg == "--sound-pack" {
            settings.audio.sound_pack = Some(PathBuf::from(
                args.next().ok_or_else(|| value_required("--sound-pack"))?,
            ));
        } else if arg == "--pack" {
            settings.display.pack = Some(PathBuf::from(
                args.next().ok_or_else(|| value_required("--pack"))?,
            ));
        } else if arg == "--overrides" {
            overrides = Some(PathBuf::from(
                args.next().ok_or_else(|| value_required("--overrides"))?,
            ));
        } else if arg == "--game" {
            root_override = Some(PathBuf::from(
                args.next().ok_or_else(|| value_required("--game"))?,
            ));
        } else if file.is_none() && !arg.to_string_lossy().starts_with("--") {
            file = Some(PathBuf::from(arg));
        } else {
            return Err(CLI_USAGE.into());
        }
    }
    Ok(Options {
        theme,
        root_override,
        overrides,
        file,
    })
}

fn original_game_near(executable: &Path) -> Option<PathBuf> {
    executable
        .parent()?
        .ancestors()
        .find(|root| has_graphics_at(root))
        .map(Path::to_path_buf)
}

fn resolve_game_folder(
    window: &Window,
    language: &Language,
    assets: &Assets,
    executable: &Path,
    configured: &GameFolder,
    override_folder: Option<PathBuf>,
) -> Option<PathBuf> {
    if override_folder.is_some() {
        return override_folder;
    }
    match configured {
        GameFolder::Configured(folder) => return Some(folder.clone()),
        GameFolder::Skipped => return None,
        GameFolder::Prompt => {}
    }
    if let Some(root) = original_game_near(executable) {
        return Some(root);
    }
    let folder = match platform::prompt_for_game_folder(window.handle, language) {
        Ok(Some(folder)) if !has_graphics_at(&folder) => {
            platform::alert(
                window.handle,
                &language.message(
                    "notice.legacy_source_invalid",
                    &[("path", &folder.to_string_lossy())],
                ),
                language,
            );
            return None;
        }
        Ok(picked) => picked,
        Err(error) => {
            platform::alert(
                window.handle,
                &language.message(
                    "notice.game_folder_picker_failed",
                    &[("error", &error.to_string())],
                ),
                language,
            );
            return None;
        }
    };
    if let Err(error) = assets.save_game_folder(folder.as_deref()) {
        platform::alert(
            window.handle,
            &language.message(
                "notice.game_folder_not_saved",
                &[
                    ("path", &assets.settings_path().to_string_lossy()),
                    ("error", &error.to_string()),
                ],
            ),
            language,
        );
    }
    folder
}

pub fn run() {
    let mut language = Arc::new(Language::default());
    if let Err(error) = run_with_language(&mut language) {
        platform::alert(
            std::ptr::null_mut(),
            &language.message("notice.startup_failed", &[("error", &error.to_string())]),
            &language,
        );
    }
}

fn run_with_language(selected_language: &mut Arc<Language>) -> Result<()> {
    let executable = env::current_exe()?;
    let mut args = env::args_os().skip(1);
    let mut explicit = None;
    let mut remaining = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--user-dir" {
            if explicit.is_some() {
                return Err(CLI_USAGE.into());
            }
            explicit = Some(std::path::absolute(args.next().ok_or(CLI_USAGE)?)?);
        } else {
            remaining.push(arg);
        }
    }
    let assets = explicit.map_or_else(|| Assets::for_executable(&executable), Assets::new);
    let migration = assets.migrate_settings();
    let mut settings = assets.load_settings()?;
    let language_id = &settings.interface.language;
    let language = assets
        .languages()
        .and_then(|catalogs| catalogs.load(language_id))
        .map_err(|error| {
            Language::english().message(
                "notice.language_load",
                &[("language", language_id), ("error", &error.to_string())],
            )
        })?;
    let language = Arc::new(language);
    *selected_language = language.clone();
    let controls = assets.controls_path();
    let old_controls = executable
        .parent()
        .map(|directory| directory.join("controls.cfg"));
    let controls = controls
        .is_file()
        .then_some(controls)
        .or_else(|| assets.previous_controls().filter(|path| path.is_file()))
        .or_else(|| old_controls.filter(|path| path.is_file()));
    let controls_error = |error: &str| {
        if let Some(path) = &controls {
            language.message(
                "notice.controls_load",
                &[("path", &path.to_string_lossy()), ("error", error)],
            )
        } else {
            error.to_owned()
        }
    };
    let control_source = controls
        .as_ref()
        .map(fs::read_to_string)
        .transpose()
        .map_err(|error| controls_error(&error.to_string()))?;
    let bindings = Arc::new(
        Bindings::from_source(control_source.as_deref())
            .map_err(|error| controls_error(&error.localized(&language)))?,
    );
    let Options {
        theme,
        root_override,
        overrides,
        file,
    } = parse_options(&mut settings, &language, remaining)?;
    let display = settings.display.clone();
    let folder = assets.root().join("Mods/Graphics");
    let openworms_desktop::style::Catalog {
        packs,
        issues: graphics_issues,
    } = openworms_desktop::style::catalog(&folder);
    let mut preferred_graphics = match theme.as_deref() {
        Some(path) => std::path::absolute(path)?.to_string_lossy().into_owned(),
        None => display.graphics.clone(),
    };
    let packs = Arc::new(packs);
    if settings.audio.enabled
        && let Some(folder) = &settings.audio.sound_pack
        && !folder.is_dir()
    {
        return Err(language
            .message(
                "notice.sound_folder",
                &[("path", &folder.to_string_lossy())],
            )
            .into());
    }
    let mut interpolation_enabled = display.interpolation;
    let mut window = Window::new(&language, display.window_width, display.window_height)?;
    if let Err(error) = migration {
        platform::alert(
            window.handle,
            &language.message(
                "notice.settings_migration",
                &[("error", &error.to_string())],
            ),
            &language,
        );
    } else if let Some(path) = assets.previous_settings_conflict() {
        platform::alert(
            window.handle,
            &language.message(
                "notice.settings_migration_conflict",
                &[("path", &path.to_string_lossy())],
            ),
            &language,
        );
    }
    if !graphics_issues.is_empty() {
        const SHOWN: usize = 6;
        let mut message = language.text("notice.graphics_packs_ignored").to_owned();
        for issue in graphics_issues.iter().take(SHOWN) {
            message.push_str("\n\n");
            message.push_str(issue);
        }
        if graphics_issues.len() > SHOWN {
            message.push_str("\n\n");
            message.push_str(&language.message(
                "notice.graphics_pack_more_errors",
                &[("count", &(graphics_issues.len() - SHOWN).to_string())],
            ));
        }
        window.show(None, &language);
        platform::alert(window.handle, &message, &language);
    }
    let root = resolve_game_folder(
        &window,
        &language,
        &assets,
        &executable,
        &settings.resources.game_folder,
        root_override,
    );
    // A folder for dialogs/capture is not a fallback for presentation assets.
    let root = root.as_deref().filter(|path| !path.as_os_str().is_empty());
    let overrides = overrides
        .as_deref()
        .filter(|path| !path.as_os_str().is_empty());
    let browse_root = assets.root();
    let mut sound_files = DataOverlay::new(root);
    if let Some(dir) = overrides {
        sound_files = sound_files.with_user_overrides(dir);
    }
    let mut graphics_files = sound_files.clone();
    if let Some(dir) = &display.pack {
        graphics_files = graphics_files.with_graphics_pack(dir);
    }
    let sound_enabled = settings.audio.enabled
        && (root.is_some()
            || theme.is_some()
            || overrides.is_some()
            || settings.audio.sound_pack.is_some()
            || settings.audio.speech.is_some());
    let mut replay_folder = settings.replay.browse_folder(root);
    // Only files selected in the viewer should update the Open dialog's folder.
    let mut remember_folder = false;
    let mut file = Some(file.unwrap_or_else(|| browse_root.join("Games/demo.WAgame")));
    let mut library = crate::library::Library::default();
    let folder = replay_folder
        .clone()
        .unwrap_or_else(|| browse_root.join("Games"));
    library.start(browse_root, &folder, root);
    let mut played = false;
    let mut prepared = None;
    while let Some(path) = file.take() {
        let load = |path: &Path| -> Result<(LoadedReplay, LandscapeArtwork)> {
            let limits = ow_setup::ReplayLimits::NATIVE;
            let bytes = limits.read(path)?;
            settings
                .load_replay_with_original_maps(&bytes, root)
                .map_err(|error| match error {
                    ow_setup::RoundSetupError::Format(e) => limits.describe_error(&e).into(),
                    other => other.into(),
                })
        };
        match prepared.take().map_or_else(|| load(&path), Ok) {
            Ok((game, art)) => {
                if remember_folder
                    && let Some(parent) = path.parent().filter(|dir| !dir.as_os_str().is_empty())
                    && replay_folder.as_deref() != Some(parent)
                {
                    report_save(assets.save_replay_folder(parent), &window, &language);
                    replay_folder = Some(parent.to_owned());
                }
                let sound = sound_enabled.then(|| {
                    sound::open_playback_audio(
                        &settings.audio,
                        sound_files.clone(),
                        &game.replay,
                        language.clone(),
                    )
                });
                let graphics = ViewerPresentation {
                    packs: packs.clone(),
                    overlay: graphics_files.clone(),
                    art,
                    background: display.background,
                };
                window.show(
                    Some((&path, &ReplayVersionBadge::caption(&game, &language))),
                    &language,
                );
                let mut session = Session::new(
                    game,
                    graphics,
                    language.clone(),
                    bindings.clone(),
                    &settings,
                    assets.clone(),
                    window.size(),
                )?;
                session.playback.set_hud_bindings(ow_scene::HudBindings {
                    chat_show: bindings
                        .display_hint(Command::ChatShow, false, &language)
                        .unwrap_or_default(),
                    chat_toggle_players: bindings.indexed_hints(
                        Command::ChatTogglePlayer,
                        false,
                        &language,
                    ),
                    weapon_groups: bindings.indexed_hints(Command::WeaponGroup, true, &language),
                });
                match sound {
                    Some(Ok((output, listener))) => {
                        session.sound = Some(output);
                        session.playback.replace_audio(Some(listener));
                        session.apply_volume();
                    }
                    Some(Err(error)) => {
                        session.viewer_notice =
                            language.message("notice.sound_unavailable", &[("error", &error)])
                    }
                    None => {}
                }
                session.replay_folder.clone_from(&replay_folder);
                session.start_graphics(&preferred_graphics);
                session.last = Instant::now();
                session.interpolation_enabled = interpolation_enabled;
                session.fps = display.fps.unwrap_or_else(|| window.display_refresh_rate());
                session.library = library;
                played = true;
                // Keep the current session until a library selection is playable.
                // Pass the prepared game forward so even large maps are loaded just once.
                let mut retry = None;
                file = loop {
                    let next = retry
                        .take()
                        .or_else(|| session.play(&mut window, browse_root, &assets));
                    let Some(candidate) = next else { break None };
                    match load(&candidate) {
                        Ok(loaded) => {
                            prepared = Some(loaded);
                            if session.library.selected {
                                session.library.accept_selection();
                            }
                            break Some(candidate);
                        }
                        Err(error) => {
                            let message = if error.is::<io::Error>() {
                                "Could not read this recording."
                            } else {
                                "This replay is not supported by the engine yet."
                            };
                            if session.library.selected {
                                retry = session.library.failed_load(message);
                            } else {
                                platform::information(window.handle, message, &language);
                                session.screen_redraw_pending = true;
                            }
                            session.last = Instant::now();
                        }
                    }
                };
                library = session.library;
                session.volume.save(&assets, &window, &language);
                settings.audio.replay_volume = Some(session.volume.level);
                interpolation_enabled = session.interpolation_enabled;
                if let Some(selected) = session.chosen_graphics {
                    preferred_graphics = selected;
                }
            }
            Err(error) => {
                platform::alert(
                    window.handle,
                    &language.message(
                        "notice.replay_open_failed",
                        &[
                            ("path", &path.to_string_lossy()),
                            ("error", &error.to_string()),
                        ],
                    ),
                    &language,
                );
                file = platform::choose_file(
                    window.handle,
                    replay_folder.as_deref().unwrap_or(Path::new("")),
                    platform::FileDialogPurpose::OpenReplay,
                    &language,
                );
            }
        }
        remember_folder = !std::mem::take(&mut library.selected);
    }
    if played {
        platform::association::offer(window.handle, &executable, &language);
    }
    Ok(())
}

fn apply_display_preferences(playback: &mut OwnedViewer, settings: &Display) {
    if playback.viewport().hud != settings.hud {
        playback.toggle_hud();
    }
    playback.set_chat_visible(settings.chat);
    playback.set_inventory_visible(settings.inventory);
    playback.set_worm_info(match settings.worm_info {
        WormLabels::Full => WormInfo::Full,
        WormLabels::Health => WormInfo::Health,
        WormLabels::HealthAndName => WormInfo::HealthAndName,
        WormLabels::Hidden => WormInfo::Hidden,
    });
    if !settings.worm_info_opaque {
        playback.toggle_worm_info_opacity();
    }
    if settings.team_status_autohide {
        playback.toggle_team_status_autohide();
    }
    playback.set_round_clock(settings.round_clock);
    if !settings.extra_info {
        playback.toggle_extra_info();
    }
}

impl Session {
    pub(super) fn new(
        mut game: LoadedReplay,
        presentation: ViewerPresentation,
        language: Arc<Language>,
        bindings: Arc<Bindings>,
        settings: &AppSettings,
        assets: Assets,
        window_size: (i32, i32),
    ) -> Result<Self> {
        let estimated_steps = ow_playback::estimated_positions(&game.replay);
        if presentation.overlay.base().is_some()
            && needs_original_foreground(&game.world, &presentation.art)
        {
            game.world.enable_terrain_paint_tracking();
        }
        let version_badge = ReplayVersionBadge::new(&game, &language);
        let mut playback = OwnedViewer::open_unrendered(game, END);
        playback.set_language(language.clone());
        apply_display_preferences(&mut playback, &settings.display);
        let (width, height) = window_size;
        if width > 0 && height > TOOLBAR_HEIGHT_PX {
            playback.adapt_view(width as usize, (height - TOOLBAR_HEIGHT_PX) as usize);
        }
        let replay_index = playback.start_replay_index(END, estimated_steps, spawn_index);
        Ok(Self {
            replay_index,
            assets,
            library: Default::default(),
            replay_folder: None,
            chosen_graphics: None,
            language,
            bindings,
            version_badge,
            saved_until: None,
            playback,
            presentation,
            sound: None,
            active_graphics_pack_index: None,
            background_visible: false,
            graphics_cursor: None,
            fps: 60,
            seek_step: settings.replay.seek_step_frames,
            capture: settings.capture.clone(),
            interpolation_enabled: true,
            timeline_steps: estimated_steps,
            timeline_exact: false,
            held_keys: Vec::new(),
            drag: None,
            pan_key: None,
            home_key: None,
            mouse: (-1, -1),
            volume: volume::PlayerVolume::new(settings),
            popup: None,
            help: false,
            help_scroll: 0,
            screen_redraw_pending: true,
            viewer_notice: String::new(),
            programs: Default::default(),
            ui_origin: Instant::now(),
            last: Instant::now(),
        })
    }
}
