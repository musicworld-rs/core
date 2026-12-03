use mw_core::gameplay::{calc_original_score, Judgment, NoteKind, PlayMode};
use mw_core::save::SaveData;
use mw_core::{GameState, MusicWorldGame, Renderer, TouchAction};
use mw_pxo::songs::{load_chart, Difficulty};
use mw_pxo::PxoFile;
use std::path::Path;

const DEV_PXO: &str =
    r"C:\Users\blade\Desktop\MusicWorldEXP\Music-World\Music World\PXO\uncompressed.pxo";

#[test]
fn verify_original_scoring_formula() {
    // Base 10 (Tap), display scale x10, combo 1
    assert_eq!(calc_original_score(Judgment::Good, 1, 1, false, false), 100);
    assert_eq!(calc_original_score(Judgment::Great, 1, 1, false, false), 200);
    // Perfect at combo 1: (2*10 + 0) * (max(0, 1-10)/20 + 2) * 10 = 400
    assert_eq!(calc_original_score(Judgment::Perfect, 1, 1, false, false), 400);
    // Fever x2 doubles score; Crazy x2 doubles again
    assert_eq!(calc_original_score(Judgment::Perfect, 1, 1, true, false), 800);
    assert_eq!(calc_original_score(Judgment::Perfect, 1, 1, true, true), 1600);
    // Perfect at combo 30: cb=15, (20+15) * ((30-10)/20 + 2) * 10 = 1050
    assert_eq!(calc_original_score(Judgment::Perfect, 1, 30, false, false), 1050);
    // Consecutive Tap base = 15, Drag base = 20
    assert_eq!(calc_original_score(Judgment::Good, 2, 4, false, false), 170);
    assert_eq!(calc_original_score(Judgment::Great, 4, 4, false, false), 420);
    assert_eq!(calc_original_score(Judgment::Miss, 1, 10, false, false), 0);
}

#[test]
fn verify_save_data_binary_roundtrip() {
    let mut save = SaveData::default();
    save.sync_idx = 4; // +100ms
    save.sound_on = false;
    save.story_unlocked_stage = 5;
    save.tutorial_seen = true;
    save.freeplay_unlocked = true;
    save.hard_unlocked = true;
    save.crazy_unlocked = true;
    save.high_scores[0][0] = 123_456;
    save.high_scores[9][2] = 987_654;
    save.dj_scores[2][1] = 45_678;
    save.crazy_scores[3] = 77_777;

    let bytes = save.to_bytes();
    assert_eq!(bytes.len(), 4096);
    // Check original LG MusicWorld.txt header words
    let word = |idx: usize| -> i32 {
        i32::from_le_bytes(bytes[idx * 4..idx * 4 + 4].try_into().unwrap())
    };
    assert_eq!(word(0), 171);
    assert_eq!(word(9), 4);
    assert_eq!(word(10), 0);
    assert_eq!(word(11), 2);
    assert_eq!(word(12), 2);
    assert_eq!(word(13), 2);

    let decoded = SaveData::from_bytes(&bytes);
    assert_eq!(decoded.sync_idx, 4);
    assert!(!decoded.sound_on);
    assert_eq!(decoded.story_unlocked_stage, 5);
    assert!(decoded.tutorial_seen);
    assert!(decoded.freeplay_unlocked);
    assert!(decoded.hard_unlocked);
    assert!(decoded.crazy_unlocked);
    assert_eq!(decoded.high_scores[0][0], 123_456);
    assert_eq!(decoded.high_scores[9][2], 987_654);
    assert_eq!(decoded.dj_scores[2][1], 45_678);
    assert_eq!(decoded.crazy_scores[3], 77_777);
}

#[test]
fn verify_all_30_beatmaps_and_render_pipeline() {
    if !Path::new(DEV_PXO).exists() {
        eprintln!("Skipping local PXO core test (bring your own uncompressed.pxo)");
        return;
    }
    let pxo = PxoFile::open(DEV_PXO).expect("open pxo");
    let mut game = MusicWorldGame::new(pxo).expect("init game");
    let mut r = Renderer::new();

    // Verify all 30 beatmaps parse cleanly
    for song in game.songs {
        for diff in Difficulty::ALL {
            let chart = load_chart(game.assets.pxo(), song, diff, 0).expect("load chart");
            let playable = chart.events.iter().filter(|e| e.is_playable()).count();
            assert!(
                playable > 5,
                "Song {} {:?} had too few notes: {}",
                song.track.name(),
                diff,
                playable
            );
        }
    }

    // 1. Splash -> Title -> MainMenu -> GameMode -> Difficulty -> Instructions (1/5..5/5) -> IntroCutscene -> WorldMap -> Gameplay
    game.update(600.0, None);
    game.render(&mut r);
    assert_eq!(game.state, GameState::Splash);
    assert!(r.fb.iter().any(|&p| p != 0xFFFF), "splash logo should draw");

    game.update(2000.0, None);
    assert_eq!(game.state, GameState::Title);
    game.render(&mut r);
    assert!(r.fb.iter().any(|&p| p != 0));

    // Tap title -> MainMenu
    game.on_touch(TouchAction::Down, 120, 350);
    game.on_touch(TouchAction::Up, 120, 350);
    assert_eq!(game.state, GameState::MainMenu);
    game.update(250.0, None);
    game.render(&mut r);

    // Tap Play -> GameMode
    game.on_touch(TouchAction::Up, 120, 105);
    assert_eq!(game.state, GameState::GameMode);
    game.render(&mut r);

    // Tap Story Mode circle (60, 137) -> Difficulty
    game.on_touch(TouchAction::Up, 60, 137);
    assert_eq!(game.state, GameState::Difficulty);
    game.render(&mut r);

    // Tap Easy circle (60, 140) -> Instructions (first run)
    game.on_touch(TouchAction::Up, 60, 140);
    assert_eq!(game.state, GameState::Instructions);
    for page in 0..4 {
        game.render(&mut r);
        assert!(r.fb.iter().any(|&p| p != 0), "inst page {} blank", page);
        // Right arrow at (222, 54)
        game.on_touch(TouchAction::Up, 222, 54);
    }
    game.render(&mut r);
    // Tap START on page 5/5 (120, 378) -> IntroCutscene
    game.on_touch(TouchAction::Up, 120, 378);
    assert_eq!(game.state, GameState::IntroCutscene);
    game.render(&mut r);

    // Tap IntroCutscene -> WorldMap
    game.on_touch(TouchAction::Up, 120, 200);
    assert_eq!(game.state, GameState::WorldMap);
    game.render(&mut r);
    assert!(r.fb.iter().any(|&p| p != 0));

    // Tap checkmark START (223, 383) -> Story Gameplay (Stage 1)
    game.on_touch(TouchAction::Up, 223, 383);
    assert_eq!(game.state, GameState::Gameplay);

    // Verify Note 1 exact target Y=127 (oracle-verified) and early-tap immediate miss!
    let (n1_time, n1_x, n1_y) = {
        let sess = game.session().expect("stage 1 session");
        assert_eq!(sess.notes[0].x, 60);
        assert_eq!(sess.notes[0].y, 127);
        (sess.notes[0].event.time_ms as f64, sess.notes[0].x, sess.notes[0].y)
    };
    // Advance to 500ms before Note 1 (still mid-flight!) and tap where the flying Tuney currently is
    game.update(16.0, Some(n1_time - 500.0));
    game.render(&mut r);
    assert!(r.fb.iter().any(|&p| p != 0));
    // Flying Tuney at p = 1 - 500/1150 ≈ 0.565 -> y ≈ 127 + 273*(0.435)^2 ≈ 179
    game.on_touch(TouchAction::Down, n1_x, 179);
    game.on_touch(TouchAction::Up, n1_x, 179);
    {
        let sess = game.session().unwrap();
        assert_eq!(sess.miss, 1, "tapping a flying Tuney too early must trigger an immediate early MISS");
        assert!(sess.crowd_cry_ms > 0, "early miss must make bottom crowd cry");
    }

    // Advance to Note 2 exact beat and tap on-time -> must award score & cheer crowd!
    let (n2_time, n2_x, n2_y) = {
        let sess = game.session().unwrap();
        (sess.notes[1].event.time_ms as f64, sess.notes[1].x, sess.notes[1].y)
    };
    game.update(16.0, Some(n2_time));
    game.on_touch(TouchAction::Down, n2_x, n2_y);
    game.on_touch(TouchAction::Up, n2_x, n2_y);
    {
        let sess = game.session().unwrap();
        assert!(sess.score > 100, "on-time tap on Note 2 should award points");
        assert!(sess.crowd_cheer_ms > 0, "hit should make crowd cheer");
    }
    let _ = n1_y;

    // Also smoke-render JukeBox, Settings, HighScore, and WorldUnlockCutscene
    for st in [
        GameState::JukeBox,
        GameState::Settings,
        GameState::HighScore,
        GameState::WorldUnlockCutscene,
    ] {
        game.state = st;
        game.render(&mut r);
        assert!(r.fb.iter().any(|&p| p != 0), "state {:?} rendered blank", st);
    }

    // Verify all 4 Boss Stages (3: Flowercula, 6: Kongga, 9: Space Invader, 10: Prince Shutter)
    assert_eq!(game.assets.boss_flowercula.len(), 33);
    assert_eq!(game.assets.boss_kongga.len(), 27);
    assert_eq!(game.assets.boss_invader_heads.len(), 11);
    assert_eq!(game.assets.boss_invader_parts.len(), 33);
    assert_eq!(game.assets.boss_shutter_parts.len(), 34);
    assert_eq!(game.assets.boss_shutter_gas.len(), 6);

    let dump_dir = std::env::var("MW_DUMP_BOSSES_DIR").ok();
    let dump_ppm = |r: &Renderer, name: &str| {
        if let Some(dir) = &dump_dir {
            let _ = std::fs::create_dir_all(dir);
            let mut ppm = Vec::with_capacity(240 * 400 * 3 + 32);
            ppm.extend_from_slice(b"P6\n240 400\n255\n");
            for &px in &r.fb {
                let r5 = ((px >> 11) & 0x1F) as u8;
                let g6 = ((px >> 5) & 0x3F) as u8;
                let b5 = (px & 0x1F) as u8;
                ppm.push((r5 << 3) | (r5 >> 2));
                ppm.push((g6 << 2) | (g6 >> 4));
                ppm.push((b5 << 3) | (b5 >> 2));
            }
            let _ = std::fs::write(format!("{dir}/{name}.ppm"), ppm);
        }
    };

    // Dump Story Stage 1 (seamless 7x10 interlocking jigsaw grid + flying note!)
    game.state = GameState::WorldMap;
    game.on_touch(TouchAction::Up, 223, 383);
    game.update(16.0, Some(n1_time - 420.0));
    game.render(&mut r);
    dump_ppm(&r, "rust_mode_story");

    // Cycle stages on WorldMap via top-right arrow (200, 60)
    let mut current_stage = 0usize;
    for &(boss_stage, bname) in &[
        (2usize, "flowercula"),
        (5, "kongga"),
        (8, "invader"),
        (9, "shutter"),
    ] {
        game.state = GameState::WorldMap;
        while current_stage != boss_stage {
            game.on_touch(TouchAction::Up, 200, 60);
            current_stage = (current_stage + 1) % 10;
        }
        game.on_touch(TouchAction::Up, 223, 383); // START
        assert_eq!(game.state, GameState::Gameplay);
        {
            let sess = game.session().expect("boss session");
            assert!(sess.boss.is_some(), "Stage {} should have a boss", boss_stage + 1);
            assert!(
                sess.notes.iter().any(|n| matches!(
                    n.kind,
                    NoteKind::Tap { .. } | NoteKind::Drag { .. } | NoteKind::Consecutive { .. }
                )),
                "Boss stage {} should contain notes",
                boss_stage + 1
            );
        }
        // Advance past warning banner into clean Idle boss frame (t=3600ms)
        game.update(3600.0, Some(3600.0));
        game.render(&mut r);
        assert!(r.fb.iter().any(|&p| p != 0));
        dump_ppm(&r, &format!("rust_boss{boss_stage}_{bname}"));
    }

    // 2. Verify DJ Mode (5-lane vertical scrolling + lane hit + 6 non-boss Song Select)
    game.state = GameState::GameMode;
    game.on_touch(TouchAction::Up, 60, 260); // DJ Mode
    assert_eq!(game.state, GameState::Difficulty);
    game.on_touch(TouchAction::Up, 180, 140); // Normal
    assert_eq!(game.state, GameState::SongSelect);
    game.render(&mut r);
    dump_ppm(&r, "rust_select_dj0");
    game.on_touch(TouchAction::Up, 120, 343); // START
    assert_eq!(game.state, GameState::Gameplay);
    let first_note_info = {
        let sess = game.session().expect("dj session");
        assert_eq!(sess.mode, PlayMode::DjMode);
        (sess.notes[0].event.time_ms as f64, sess.notes[0].lane)
    };
    game.update(16.0, Some(first_note_info.0 - 350.0));
    game.render(&mut r);
    dump_ppm(&r, "rust_mode_dj");
    game.update(16.0, Some(first_note_info.0));
    game.on_dj_lane_key(first_note_info.1);
    assert!(
        game.session().unwrap().score > 0,
        "DJ lane hit on exact beat should award points"
    );

    // 3. Verify Crazy Mode (all 10 Song Select boss silhouettes + Hard seamless jigsaw gameplay!)
    game.state = GameState::GameMode;
    game.on_touch(TouchAction::Up, 180, 260); // Crazy Mode -> SongSelect (starts at song 0)
    assert_eq!(game.state, GameState::SongSelect);
    for s in 0..10usize {
        if matches!(s, 2 | 5 | 8 | 9) {
            game.render(&mut r);
            dump_ppm(&r, &format!("rust_select_boss{s}"));
        }
        game.on_touch(TouchAction::Up, 218, 182); // Next song -> wraps back to 0 after 10 taps!
    }
    game.on_touch(TouchAction::Up, 120, 343); // START song 0 in Crazy Mode!
    assert_eq!(game.state, GameState::Gameplay);
    let sess = game.session().expect("crazy session");
    assert_eq!(sess.mode, PlayMode::Crazy);
    assert_eq!(sess.chart.difficulty, Difficulty::Hard);
    game.update(16.0, Some(8000.0));
    game.render(&mut r);
    dump_ppm(&r, "rust_mode_crazy");
    assert!(r.fb.iter().any(|&p| p != 0));
}

#[test]
fn verify_oracle_mechanics_timing_big_blue_drag_and_boss() {
    use mw_core::gameplay::{BossState, GameplaySession, MissAnim};
    use mw_pxo::songs::load_song_table;

    if !Path::new(DEV_PXO).exists() {
        return;
    }
    let pxo = PxoFile::open(DEV_PXO).expect("open pxo");
    let songs = load_song_table(&pxo).expect("songs");

    // 1. Exact tight timing & Early-Tap Electrocuted Skull Death on Song 0 (Easy)
    let chart0 = load_chart(&pxo, songs[0], Difficulty::Easy, 0).expect("chart 0");
    let (mut sess, _) = GameplaySession::new(PlayMode::Story, chart0);
    let n0_t = sess.notes[0].event.time_ms as f64;
    let (n0_x, n0_y) = (sess.notes[0].x, sess.notes[0].y);
    // Tap 260ms early -> must trigger immediate Electrocuted Skull Miss!
    sess.update(16.0, Some(n0_t - 260.0));
    let p = 1.0 - (260.0f32 / 1100.0);
    let cur_y = n0_y + ((400 - n0_y) as f32 * (1.0 - p) * (1.0 - p)) as i32;
    sess.on_touch_down(n0_x, cur_y);
    sess.on_touch_up();
    assert_eq!(sess.miss, 1, "260ms early tap must be an immediate miss");
    assert_eq!(
        sess.judgments.last().unwrap().miss_anim,
        MissAnim::Electrocuted,
        "early tap must play the electrocuted skull death animation"
    );

    // 2. Blue Tuney (variant 4/5) swipe gesture via TouchAction::Move!
    let blue_idx = sess
        .notes
        .iter()
        .position(|n| matches!(n.kind, NoteKind::Tap { variant } if variant >= 4))
        .expect("Song 0 has Blue Tuney notes");
    let bt = sess.notes[blue_idx].event.time_ms as f64;
    let (bx, by) = (sess.notes[blue_idx].x, sess.notes[blue_idx].y);
    sess.hp = 24;
    sess.update(16.0, Some(bt - 20.0));
    // Start finger outside Blue Tuney, then swipe across it!
    sess.on_touch_down(bx - 70, by);
    sess.on_touch_move(bx - 20, by);
    sess.on_touch_move(bx, by);
    sess.on_touch_up();
    assert!(
        sess.notes[blue_idx].hit,
        "swiping across a Blue Tuney on-beat must register a hit"
    );

    // 3. Big Yellow Consecutive 3-Tap (type=2 sub=6,7,8) & Curved Drag (type=4) on Song 1 (Picnic)
    let chart1 = load_chart(&pxo, songs[1], Difficulty::Easy, 0).expect("chart 1");
    let (mut sess1, _) = GameplaySession::new(PlayMode::Story, chart1);
    let consec_idx = sess1
        .notes
        .iter()
        .position(|n| matches!(n.kind, NoteKind::Consecutive { step: 1 }))
        .expect("Song 1 has Big Yellow Consecutive 3-tap");
    for step_off in 0..3 {
        let ni = consec_idx + step_off;
        let nt = sess1.notes[ni].event.time_ms as f64;
        let (nx, ny) = (sess1.notes[ni].x, sess1.notes[ni].y);
        sess1.hp = 24;
        sess1.update(16.0, Some(nt));
        sess1.on_touch_down(nx, ny);
        sess1.on_touch_up();
        assert!(
            sess1.notes[ni].hit,
            "Big Yellow Consecutive step {} must be cleanly clickable!",
            step_off + 1
        );
    }

    // Curved Drag note on Song 1
    let chart1b = load_chart(&pxo, songs[1], Difficulty::Easy, 0).expect("chart 1b");
    let (mut sess1b, _) = GameplaySession::new(PlayMode::Story, chart1b);
    let drag_idx = sess1b
        .notes
        .iter()
        .position(|n| matches!(n.kind, NoteKind::Drag { .. }))
        .expect("Song 1 has Drag note");
    let (dt0, dx0, dy0, dt1, dx1, dy1) = match sess1b.notes[drag_idx].kind {
        NoteKind::Drag { end_time_ms, end_x, end_y, .. } => (
            sess1b.notes[drag_idx].event.time_ms as f64,
            sess1b.notes[drag_idx].x,
            sess1b.notes[drag_idx].y,
            end_time_ms as f64,
            end_x,
            end_y,
        ),
        _ => unreachable!(),
    };
    sess1b.hp = 24;
    sess1b.update(16.0, Some(dt0));
    sess1b.on_touch_down(dx0, dy0);
    assert!(sess1b.notes[drag_idx].holding, "Drag note must latch on start");
    sess1b.update(16.0, Some((dt0 + dt1) * 0.5));
    sess1b.on_touch_move((dx0 + dx1) / 2, (dy0 + dy1) / 2 - 28);
    sess1b.update(16.0, Some(dt1));
    sess1b.on_touch_move(dx1, dy1);
    sess1b.on_touch_up();
    assert!(sess1b.notes[drag_idx].hit, "Dragging along curved arch must complete cleanly");

    // 4. 1:1 Flowercula Boss Telegraph (sub=10) & Attack (sub=11) + Rotating Light expiry!
    let chart2 = load_chart(&pxo, songs[2], Difficulty::Easy, 0).expect("chart 2");
    let (mut sess2, _) = GameplaySession::new(PlayMode::Story, chart2);
    assert!(sess2.boss.as_ref().unwrap().warning_banner_ms > 0);
    sess2.update(2000.0, Some(2000.0));
    assert_eq!(
        sess2.boss.as_ref().unwrap().warning_banner_ms,
        0,
        "Rotating warning siren must clear before Note 1 launches"
    );
    let tele_t = sess2
        .boss
        .as_ref()
        .unwrap()
        .attack_events
        .iter()
        .find(|&&(_, sub)| sub == 10)
        .map(|&(t, _)| t)
        .expect("Flowercula has sub=10 Telegraph event");
    sess2.hp = 24;
    sess2.update(16.0, Some(tele_t as f64 + 10.0));
    assert_eq!(
        sess2.boss.as_ref().unwrap().state,
        BossState::Telegraph,
        "type=8 sub=10 must trigger Flowercula Telegraph (glinting crosshair eyes)"
    );
}
