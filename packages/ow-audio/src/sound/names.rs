// SPDX-License-Identifier: 0BSD

// Classic WAV stems. The numeric identifier belongs to the audio protocol.
pub(super) const SOUND_EFFECT_NAMES: [&str; 126] = {
    let mut names = [""; 126];
    let effects = [
        // Movement and speech
        (14, "Cough1"),
        (15, "Cough2"),
        (16, "Cough3"),
        (17, "Cough4"),
        (18, "Cough5"),
        (19, "Cough6"),
        (24, "Freeze"),
        (106, "FrozenWormImpact"),
        (27, "JetPackFinish"),
        (36, "JetPackLoop1"),
        (37, "JetPackLoop2"),
        (26, "JetPackStart"),
        (86, "NinjaRopeFire"),
        (87, "NinjaRopeImpact"),
        (67, "Teleport"),
        (8, "Twang1"),
        (9, "Twang2"),
        (10, "Twang3"),
        (11, "Twang4"),
        (12, "Twang5"),
        (13, "Twang6"),
        (25, "UnFreeze"),
        (47, "Walk-Compress"),
        (48, "Walk-Expand"),
        (60, "WormBurned"),
        (108, "WormImpact"),
        (35, "WormLanding"),
        (54, "WormPop"),
        (118, "WormSelect"),
        (63, "WormSpring"),
        // Interface and round
        (46, "CameraPan"),
        (124, "Collect"),
        (68, "Communicator"),
        (2, "CrowdPart1"),
        (3, "CrowdPart2"),
        (119, "CursorSelect"),
        (20, "DonorCardAppears"),
        (21, "DonorCardCollect"),
        (6, "FrenchAnthem"),
        (7, "IndianAnthem"),
        (116, "KeyClick"),
        (117, "KeyErase"),
        (121, "LoadingTick"),
        (1, "Morse"),
        (92, "PauseTick"),
        (45, "StartRound"),
        (94, "SuddenDeath"),
        (123, "TeamBounce"),
        (122, "TeamDrop"),
        (93, "TimerTick"),
        (120, "WarningBeep"),
        // Impacts and explosions
        (111, "BananaImpact"),
        (97, "BaseballBatImpact"),
        (110, "CrateImpact"),
        (115, "CratePop"),
        (109, "CrossImpact"),
        (100, "DragonBallImpact"),
        (85, "DrillImpact"),
        (69, "Explosion1"),
        (70, "Explosion2"),
        (71, "Explosion3"),
        (101, "FirePunchImpact"),
        (112, "GirderImpact"),
        (113, "GrenadeImpact"),
        (103, "HolyDonkeyImpact"),
        (105, "HolyGrenadeImpact"),
        (28, "LongbowImpact"),
        (107, "MineImpact"),
        (114, "OilDrumImpact"),
        (83, "Ricochet"),
        (64, "VaseSmash"),
        (33, "VikingAxeImpact"),
        // Creatures
        (49, "CowMoo"),
        (102, "HolyDonkey"),
        (38, "MoleBombDiggingLoop"),
        (40, "MoleBombSqueak"),
        (39, "MoleBombWalkLoop"),
        (65, "OldWoman"),
        (51, "PigeonCoo"),
        (61, "SalvationArmy"),
        (50, "SheepBaa"),
        (41, "SkunkGasLoop"),
        (43, "SkunkSqueak"),
        (42, "SkunkWalkLoop"),
        (76, "SuperSheepRelease"),
        (77, "SuperSheepWhoosh"),
        // Environment
        (44, "Armageddon"),
        (30, "NukeFlash"),
        (4, "NukePart1"),
        (5, "NukePart2"),
        (59, "Petrol"),
        (55, "Sizzle"),
        (56, "SnotPlop"),
        (57, "Splash"),
        (58, "Splish"),
        (32, "UnderWaterLoop"),
        // Weapons
        (52, "AirStrike"),
        (98, "BaseballBatJingle"),
        (96, "BaseballBatRelease"),
        (53, "BlowTorch"),
        (99, "DragonBallRelease"),
        (84, "Drill"),
        (22, "FlameThrowerAttack"),
        (23, "FlameThrowerLoop"),
        (66, "Fuse"),
        (82, "HandgunFire"),
        (104, "HolyGrenade"),
        (95, "KamikazeRelease"),
        (29, "LongbowRelease"),
        (62, "MagicBullet"),
        (88, "MineArm"),
        (90, "MineDud"),
        (89, "MineTick"),
        (79, "MinigunFire"),
        (126, "RocketPowerdown"),
        (74, "RocketPowerup"),
        (75, "RocketRelease"),
        (31, "ScalesOfJustice"),
        (80, "ShotgunFire"),
        (81, "ShotgunReload"),
        (125, "ThrowPowerdown"),
        (72, "ThrowPowerup"),
        (73, "ThrowRelease"),
        (78, "UziFire"),
        (34, "VikingAxeRelease"),
        (91, "WeaponHoming"),
    ];
    let mut i = 0;
    while i < effects.len() {
        let (id, name) = effects[i];
        assert!(names[id - 1].is_empty());
        names[id - 1] = name;
        i += 1;
    }
    assert!(i == names.len());
    names
};

const MUSIC_TRACK_NAMES: [&str; 13] = [
    "ingame-01-generic",
    "ingame-02-cavern",
    "ingame-03-jungle",
    "ingame-04-battlezone",
    "ingame-05-forest",
    "ingame-06-weird-alien-plan",
    "ingame-07-outerspace",
    "ingame-08-desert",
    "ingame-09-hell",
    "ingame-10-mech-workshop",
    "ingame-11-rain&surf",
    "suddendeath2-loop",
    "suddendeath1-loop",
];

// Category 0 is unused, and 21 and 54 have no loadable match sample.
pub(super) const SPEECH_SOUND_NAMES: [&[&str]; 57] = [
    &[],
    &["Amazing"],
    &["Boring"],
    &["Brilliant"],
    &["Bummer"],
    &["Bungee"],
    &["ByeBye"],
    &["Collect"],
    &["ComeOnThen"],
    &["Coward"],
    &["DragonPunch"],
    &["Drop"],
    &["Excellent"],
    &["Fatality"],
    &["Fire"],
    &["FireBall"],
    &["FirstBlood"],
    &["Flawless"],
    &["GoAway"],
    &["Grenade"],
    &["Hello"],
    &[],
    &["Hurry"],
    &["IllGetYou"],
    &["Incoming"],
    &["Jump1"],
    &["Jump2"],
    &["JustYouWait"],
    &["Kamikaze"],
    &["Laugh"],
    &["LeaveMeAlone"],
    &["Missed"],
    &["Nooo"],
    &["OhDear", "Oh Dear", "OhDeer"],
    &["OiNutter"],
    &["ooff1", "oof1"],
    &["ooff2", "oof2"],
    &["ooff3", "oof3"],
    &["ow1"],
    &["ow2"],
    &["ow3"],
    &["Oops"],
    &["Orders"],
    &["Ouch"],
    &["Perfect"],
    &["Revenge"],
    &["RunAway"],
    &["Stupid"],
    &["TakeCover", "TakeOver"],
    &["Traitor"],
    &["Uh-Oh", "UhOh"],
    &["Victory"],
    &["WatchThis"],
    &["WhatThe"],
    &[],
    &["YesSir"],
    &["YoullRegretThat"],
];

pub fn effect_name(id: i32) -> Option<&'static str> {
    SOUND_EFFECT_NAMES
        .get(usize::try_from(id).ok()?.checked_sub(1)?)
        .copied()
}

pub fn music_name(track: i32) -> Option<&'static str> {
    MUSIC_TRACK_NAMES
        .get(usize::try_from(track).ok()?.checked_sub(1)?)
        .copied()
}

pub fn speech_names(category: i32) -> Option<&'static [&'static str]> {
    SPEECH_SOUND_NAMES
        .get(usize::try_from(category).ok()?)
        .copied()
        .filter(|names| !names.is_empty())
}

/// Retail default speech bank for a W:A country ID.
pub fn default_voice_soundbank(country: u32) -> &'static str {
    match country {
        2 => "Hispanic",
        3 => "Australian",
        4 | 16 | 29 | 30 | 47 => "German",
        5 | 14 => "French",
        6 | 39 => "Portuguese",
        12 => "Danish-Pyrus",
        13 => "Finnish",
        15 | 42 => "Russian",
        17 => "Greek",
        19 => "Hungarian",
        23 | 24 | 49 => "American",
        25 => "Irish",
        27 => "Italian",
        33 | 40 | 45 => "Spanish",
        35 => "Dutch",
        37 => "Norwegian",
        38 => "Polish",
        44 => "Africaan",
        46 => "Swedish",
        _ => "English",
    }
}
