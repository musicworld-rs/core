use mw_core::boss::BossController;
use mw_core::gameplay::{
    calc_hp_gain, calc_original_score_tier, euclid_dist, sin_deg_100, GameplaySession, ObjSlot,
    PlayMode, SongGrade, FLIGHT_DURATION_TICKS, HIT_TARGET_TICK,
};
use mw_core::renderer::{blend_rgb565, BlendMode};
use mw_core::save::{HighScoreRecord, SAVE_FILE_BYTES, SAVE_MAGIC};
use mw_core::{
    GameState, MusicWorldGame, Renderer, SaveData, TouchAction, SCREEN_HEIGHT, SCREEN_WIDTH,
};
use mw_pxo::songs::{load_chart_with_sync_idx, load_song_table, Difficulty};
use mw_pxo::PxoFile;
use std::path::{Path, PathBuf};

/// Tap a menu button the way the real game takes it (`0x19da6`): wait for the entry animation to
/// reach idle, tap, then run the exit animation (steps 5..=8) until the screen changes.
fn menu_tap(game: &mut MusicWorldGame, x: i32, y: i32) {
    for _ in 0..8 {
        game.step_logic_tick();
    }
    let before = game.state;
    game.on_touch(TouchAction::Up, x, y);
    for _ in 0..12 {
        if game.state != before {
            break;
        }
        game.step_logic_tick();
    }
}

fn find_local_pxo() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MW_TEST_PXO") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let rel = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Music-World/Music World/PXO/uncompressed.pxo");
    if rel.is_file() {
        return Some(rel);
    }
    let rel_comp = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Music-World/Music World/PXO/MusicWorld.pxo");
    rel_comp.is_file().then_some(rel_comp)
}

#[test]
fn verify_draw_image_ex_blend_modes_exact() {
    let white = 0xFFFFu16;
    let black = 0x0000u16;
    let red = 0xF800u16;
    let blue = 0x001Fu16;

    assert_eq!(blend_rgb565(red, blue, BlendMode::Opaque), red);
    assert_eq!(blend_rgb565(white, black, BlendMode::Src50Dst50), 0x7BEF);
    assert_eq!(blend_rgb565(white, black, BlendMode::Src25Dst75), 0x39E7);
    assert_eq!(
        blend_rgb565(white, black, BlendMode::Src75Dst25),
        0x7BEF + 0x39E7
    );
    assert_eq!(blend_rgb565(red, blue, BlendMode::InvertSrc), !red);
    assert_eq!(blend_rgb565(red, blue, BlendMode::Xor), red ^ blue);
    assert_eq!(blend_rgb565(red, blue, BlendMode::Lighten), red | blue);
}

#[test]
fn verify_exact_scoring_hp_and_rank_formulas() {
    // Score tier 0 (Great/Good): B + c/2
    assert_eq!(calc_original_score_tier(0, 1, 0), 10);
    assert_eq!(calc_original_score_tier(0, 1, 8), 14);
    assert_eq!(calc_original_score_tier(0, 2, 10), 20);
    assert_eq!(calc_original_score_tier(0, 4, 10), 25);

    // Score tier 1 (Perfect): 2*B + c/2
    assert_eq!(calc_original_score_tier(1, 1, 0), 20);
    assert_eq!(calc_original_score_tier(1, 1, 10), 25);
    assert_eq!(calc_original_score_tier(1, 2, 10), 35);
    assert_eq!(calc_original_score_tier(1, 4, 10), 45);

    // Score tier 2 (Fever): (2*B + c/2) * ((c - 10)/20 + 2)
    assert_eq!(calc_original_score_tier(2, 1, 10), 25 * 2); // 50
    assert_eq!(calc_original_score_tier(2, 1, 30), 35 * 3); // 105
    assert_eq!(calc_original_score_tier(2, 4, 50), 65 * 4); // 260

    // Exact HP gain (`0x0d82a`): (((Max(2, combo) - 2) * 5) / 3 + 5) / 10
    assert_eq!(calc_hp_gain(1), 0);
    assert_eq!(calc_hp_gain(4), 0);
    assert_eq!(calc_hp_gain(5), 1);
    assert_eq!(calc_hp_gain(11), 2);
    assert_eq!(calc_hp_gain(17), 3);

    // Exact Rank thresholds (`0x0ab62`): purely accuracy_pct!
    assert_eq!(SongGrade::from_accuracy(100), SongGrade::S);
    assert_eq!(SongGrade::from_accuracy(95), SongGrade::S);
    assert_eq!(SongGrade::from_accuracy(94), SongGrade::A);
    assert_eq!(SongGrade::from_accuracy(85), SongGrade::A);
    assert_eq!(SongGrade::from_accuracy(75), SongGrade::B);
    assert_eq!(SongGrade::from_accuracy(65), SongGrade::C);
    assert_eq!(SongGrade::from_accuracy(55), SongGrade::D);
    assert_eq!(SongGrade::from_accuracy(45), SongGrade::E);
    assert_eq!(SongGrade::from_accuracy(44), SongGrade::F);
    assert_eq!(SongGrade::from_accuracy(0), SongGrade::F);

    // SinDeg100 & EuclidDist sanity
    assert_eq!(sin_deg_100(0), 0);
    assert_eq!(sin_deg_100(90), 100);
    assert_eq!(sin_deg_100(180), 0);
    assert_eq!(sin_deg_100(270), -100);
    assert_eq!(euclid_dist(0, 0, 3, 4), 5);
}

#[test]
fn verify_save_format_1to1_and_unlock_predicates() {
    let mut save = SaveData::default();
    // Fresh save locks:
    assert!(save.is_freeplay_locked());
    assert!(save.is_crazy_locked());
    assert!(!save.is_diff_locked(PlayMode::Story, 0));
    assert!(!save.is_diff_locked(PlayMode::Story, 1));
    assert!(save.is_diff_locked(PlayMode::Story, 2)); // Hard locked
    assert!(save.is_diff_locked(PlayMode::Crazy, 0));
    assert!(save.is_song_locked(PlayMode::FreePlay, 0, 0));
    assert!(!save.is_song_locked(PlayMode::DjMode, 0, 0));

    // --unlock-all bypasses all locks without mutating save words!
    save.unlock_all = true;
    assert!(!save.is_freeplay_locked());
    assert!(!save.is_crazy_locked());
    assert!(!save.is_diff_locked(PlayMode::Story, 2));
    assert!(!save.is_diff_locked(PlayMode::Crazy, 2));
    assert!(!save.is_song_locked(PlayMode::FreePlay, 0, 9));
    save.unlock_all = false;

    // Clear Stage 1 Easy -> unlocks FreePlay + FreePlay Stage 1 Easy ONLY
    save.submit_record(
        PlayMode::Story,
        0,
        0,
        HighScoreRecord {
            stat0: 5,
            stat1: 40,
            stat2: 45,
            stat3: 30,
            high_score: 12_345,
            rank: 0,
        },
    );
    assert!(!save.is_freeplay_locked());
    assert!(!save.is_song_locked(PlayMode::FreePlay, 0, 0));
    assert!(save.is_song_locked(PlayMode::FreePlay, 0, 1));
    assert!(save.is_crazy_locked());

    // Clear Stage 10 Normal -> unlocks Hard, Crazy, and Crazy Normal!
    save.submit_record(
        PlayMode::Story,
        1,
        9,
        HighScoreRecord {
            stat0: 10,
            stat1: 60,
            stat2: 70,
            stat3: 40,
            high_score: 54_321,
            rank: 1,
        },
    );
    assert!(!save.is_crazy_locked());
    assert!(!save.is_diff_locked(PlayMode::Story, 2));
    assert!(!save.is_diff_locked(PlayMode::Crazy, 1));
    assert!(save.is_diff_locked(PlayMode::Crazy, 0)); // Crazy Easy still requires Story Stage 10 Easy!

    // Binary round-trip at exact MusicWorld.txt word offsets (`0x0173ac40`)
    save.volume = 4;
    save.vibration = false;
    save.note_sync_idx = 3;
    save.sound_sync_idx = 1;
    save.tutorial_seen = true;
    save.save_story_progress(1, 4);

    let bytes = save.to_bytes();
    assert_eq!(bytes.len(), SAVE_FILE_BYTES);
    assert_eq!(
        u32::from_le_bytes(bytes[0..4].try_into().unwrap()),
        SAVE_MAGIC
    );
    // Word 0x21 + 4 = word 0x25 (byte 0x94): Easy Song 0 high_score
    let w25 = u32::from_le_bytes(bytes[0x25 * 4..0x26 * 4].try_into().unwrap());
    assert_eq!(w25, 12_345);

    let decoded = SaveData::from_bytes(&bytes);
    assert_eq!(decoded.volume, 4);
    assert!(!decoded.vibration);
    assert_eq!(decoded.note_sync_idx, 3);
    assert_eq!(decoded.sound_sync_idx, 1);
    assert!(decoded.tutorial_seen);
    assert_eq!(decoded.story_continue_diff, 1);
    assert_eq!(decoded.story_continue_stage, 5);
    assert_eq!(decoded.story_records[0][0].high_score, 12_345);
    assert_eq!(decoded.story_records[1][9].high_score, 54_321);
    assert_eq!(decoded.story_records[1][9].rank, 1);
}

#[test]
fn verify_parabolic_physics_and_all_note_mechanics() {
    let Some(pxo_path) = find_local_pxo() else {
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("open local PXO");
    let songs = load_song_table(&pxo).expect("load song table");
    let chart = load_chart_with_sync_idx(&pxo, songs[0], Difficulty::Easy, 2).expect("load song 0");

    // 1. Parabolic trajectory symmetry: y(0) == 400, apex at t = 21, y(43) == 400
    let s = ObjSlot {
        obj_type: 1,
        x: 60.0,
        start_y: 400.0,
        duration: FLIGHT_DURATION_TICKS,
        t_hit: HIT_TARGET_TICK,
        gravity: 11.79,
        ..ObjSlot::default()
    };
    assert!((s.note_y_at(0) - 400.0).abs() < 0.01);
    assert!((s.note_y_at(43) - 400.0).abs() < 0.01);
    assert!(s.note_y_at(21) < 150.0);

    // 2. Early-Electrocute (`age < 18`) triggers 0x19 (-25 HP) and despawns note
    let (mut sess, _) = GameplaySession::new(PlayMode::FreePlay, chart.clone());
    assert_eq!(sess.score, 100);
    assert_eq!(sess.display_hp, 200);

    // Step until first Tap Tuney spawns in slots 10..55
    let mut tap_slot = None;
    let mut cmds = Vec::new();
    for _ in 0..200 {
        sess.step_logic_tick(None, &mut cmds);
        if let Some(idx) = (10..55).find(|&i| sess.slots[i].obj_type == 1) {
            tap_slot = Some(idx);
            break;
        }
    }
    let idx = tap_slot.expect("first tap tuney should spawn");
    // Advance to age = 8 (< 18 -> Early Electrocute!)
    while sess.slots[idx].age < 8 {
        sess.step_logic_tick(None, &mut cmds);
    }
    let nx = sess.slots[idx].x as i32;
    let ny = sess.slots[idx].cur_y() as i32;
    sess.on_pointer_down(nx, ny);
    sess.on_pointer_up();
    assert_eq!(sess.slots[idx].obj_type, 0, "early tap must despawn note");
    assert_eq!(sess.target_hp, 175, "early electrocute must deduct 25 HP");
    assert!(
        (55..65).any(|i| sess.slots[i].obj_type == 0x19),
        "must spawn 0x19 ELECTROCUTE_DEATH_2"
    );

    // 3. Perfect hit at exact `age == 21` awards score & advances puzzle
    let (mut sess2, _) = GameplaySession::new(PlayMode::FreePlay, chart);
    let mut tap_slot2 = None;
    for _ in 0..200 {
        sess2.step_logic_tick(None, &mut cmds);
        if let Some(i) = (10..55).find(|&i| sess2.slots[i].obj_type == 1) {
            tap_slot2 = Some(i);
            break;
        }
    }
    let idx2 = tap_slot2.unwrap();
    while sess2.slots[idx2].age < HIT_TARGET_TICK {
        sess2.step_logic_tick(None, &mut cmds);
    }
    let nx2 = sess2.slots[idx2].x as i32;
    let ny2 = sess2.slots[idx2].cur_y() as i32;
    sess2.on_pointer_down(nx2, ny2);
    sess2.on_pointer_up();
    assert_eq!(sess2.cnt_perfect, 1);
    assert_eq!(sess2.score, 120); // 100 start + 2*10 = 120!
    assert_eq!(sess2.total_notes_hit, 1);

    // 4. Big Tuney (`type=2`) single-object 3-bounce shrinking + BLUE_BIG_8 (`0x10`) splash!
    let chart_big =
        load_chart_with_sync_idx(&pxo, songs[1], Difficulty::Easy, 2).expect("load song 1");
    let (mut sess_b, _) = GameplaySession::new(PlayMode::FreePlay, chart_big);
    sess_b.god_mode = true;
    let mut big_slot = None;
    for _ in 0..1600 {
        sess_b.step_logic_tick(None, &mut cmds);
        if let Some(i) = (10..55).find(|&i| sess_b.slots[i].obj_type == 2) {
            big_slot = Some(i);
            break;
        }
    }
    let bi = big_slot.expect("song 1 must contain a Big Tuney (type=2)");
    assert_eq!(sess_b.slots[bi].required_hits, 2);
    for tap_num in 0..3 {
        while sess_b.slots[bi].age < HIT_TARGET_TICK {
            sess_b.step_logic_tick(None, &mut cmds);
        }
        let bx = sess_b.slots[bi].x as i32;
        let by = sess_b.slots[bi].cur_y() as i32;
        sess_b.on_pointer_down(bx, by);
        sess_b.on_pointer_up();
        if tap_num < 2 {
            assert_eq!(
                sess_b.slots[bi].obj_type, 2,
                "Big Tuney stays alive on tap {tap_num}"
            );
            assert_eq!(sess_b.slots[bi].hit_count, tap_num + 1);
            assert!(
                (0..10).any(|i| sess_b.slots[i].obj_type == 0x10),
                "mid-hit must spawn BLUE_BIG_8 (0x10) splash!"
            );
        } else {
            assert_eq!(sess_b.slots[bi].obj_type, 0, "Big Tuney pops on 3rd tap!");
        }
    }

    // 5. Bonus Scratch (`type=3`) grab + 24 rubs -> BONUS_BURST_4 (`0x15`) + score!
    let chart_s3 = load_chart_with_sync_idx(&pxo, songs[0], Difficulty::Normal, 2)
        .expect("load song 0 normal");
    let (mut sess_s, _) = GameplaySession::new(PlayMode::FreePlay, chart_s3.clone());
    sess_s.god_mode = true;
    let mut scratch_slot = None;
    for _ in 0..2000 {
        sess_s.step_logic_tick(None, &mut cmds);
        if let Some(i) = (10..55).find(|&i| sess_s.slots[i].obj_type == 3) {
            scratch_slot = Some(i);
            break;
        }
    }
    if let Some(si) = scratch_slot {
        while sess_s.slots[si].age < HIT_TARGET_TICK {
            sess_s.step_logic_tick(None, &mut cmds);
        }
        let sx = sess_s.slots[si].x as i32;
        let sy = sess_s.slots[si].cur_y() as i32;
        let score_before = sess_s.score;
        sess_s.on_pointer_down(sx, sy);
        assert_eq!(
            sess_s.active_hold_slot,
            Some(si),
            "Scratch must grab on TouchDown"
        );
        for rub in 0..30 {
            let rx = if rub % 2 == 0 { 60 } else { 180 };
            sess_s.on_pointer_move(rx, sy);
            if sess_s.slots[si].obj_type == 0 {
                break;
            }
        }
        sess_s.on_pointer_up();
        assert_eq!(
            sess_s.slots[si].obj_type, 0,
            "Scratch must pop after 24 rubs"
        );
        assert!(
            sess_s.score > score_before + 100,
            "Scratch pop must award bonus score"
        );
        assert!(
            (0..10).any(|i| sess_s.slots[i].obj_type == 0x15),
            "must spawn BONUS_BURST_4"
        );
    }

    // 6. Drag (`type=4`) grab + follow arch within 80px -> completes cleanly!
    let (mut sess_d, _) = GameplaySession::new(PlayMode::FreePlay, chart_s3);
    sess_d.god_mode = true;
    let mut drag_slot = None;
    for _ in 0..2000 {
        sess_d.step_logic_tick(None, &mut cmds);
        if let Some(i) = (10..55).find(|&i| sess_d.slots[i].obj_type == 4) {
            drag_slot = Some(i);
            break;
        }
    }
    let di = drag_slot.expect("song 0 normal must contain a Drag note (type=4)");
    while sess_d.slots[di].age < HIT_TARGET_TICK {
        sess_d.step_logic_tick(None, &mut cmds);
    }
    let dx0 = sess_d.slots[di].x as i32;
    let dy0 = sess_d.slots[di].cur_y() as i32;
    sess_d.on_pointer_down(dx0, dy0);
    assert_eq!(
        sess_d.active_hold_slot,
        Some(di),
        "Drag must latch on TouchDown"
    );
    let perf_before = sess_d.cnt_perfect;
    for _ in 0..100 {
        if sess_d.slots[di].obj_type == 0 {
            break;
        }
        let fx = sess_d.slots[di].drag_x(false) as i32;
        let fy = sess_d.slots[di].drag_y(false) as i32;
        sess_d.on_pointer_move(fx, fy);
        sess_d.step_logic_tick(None, &mut cmds);
    }
    sess_d.on_pointer_up();
    assert_eq!(
        sess_d.slots[di].obj_type, 0,
        "Drag must complete along arch"
    );
    assert_eq!(
        sess_d.cnt_perfect,
        perf_before + 1,
        "Drag completion must award Perfect"
    );
}

#[test]
fn verify_all_four_bosses_state_machines_and_rendering() {
    let Some(pxo_path) = find_local_pxo() else {
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("open local PXO");
    let mut game = MusicWorldGame::new(pxo).expect("init game");
    let mut renderer = Renderer::new();

    for &song_idx in &[2usize, 5, 8, 9] {
        // Test Boss Warning Siren + Boss Comic reveal (`0x112f2` + `0x0fec4`)
        game.selected_song = song_idx;
        game.enter_state(GameState::BossIntro);
        for _ in 0..3 {
            game.step_logic_tick();
            game.render(&mut renderer);
        }
        assert!(
            renderer.fb.iter().any(|&p| p != 0),
            "Boss Siren must render"
        );

        for _ in 0..30 {
            game.step_logic_tick();
        }
        game.render(&mut renderer);
        assert!(
            renderer.fb.iter().any(|&p| p != 0),
            "Boss Comic must render"
        );

        // Test all 5 boss states (Idle Ph1/2/3, Hit, Windup, Laugh, Active Attack)
        game.start_song(PlayMode::Story, song_idx, Difficulty::Easy);
        for state in [0, 1, 2, 3, 4] {
            if let Some(sess) = game.session_mut() {
                sess.boss = BossController::new(song_idx);
                sess.boss.n_state = state;
                sess.boss.frame_cnt = if state == 0 { 16 } else { 10 };
                sess.boss.attack_pattern = 2;
                sess.elapsed_cs = sess.duration_cs * 9 / 10; // Phase 3 Rage
            }
            game.render(&mut renderer);
            assert!(
                renderer.fb.iter().any(|&p| p != 0),
                "Boss song {song_idx} state {state} must render pixels"
            );
        }
    }

    // Verify Flowercula State 4 requires multiple slaps (~5), never 1 high-poll-rate swipe
    let mut fc = BossController::new(2);
    let mut actions = mw_core::boss::BossActions::default();
    fc.set_state(4, 2, 0, &mut actions);
    assert_eq!(fc.n_state, 4);
    // Simulate 1 high-poll-rate swipe across the screen (1px steps from x=40 to x=180 = 140px)
    for x in 41..=180 {
        fc.handle_flowercula_swipe(x - 1, x, 2, 0);
    }
    assert_eq!(
        fc.n_state, 4,
        "a single swipe must not defeat Flowercula even at high mouse polling rates"
    );
    // 4 more slaps back-and-forth (total 5 slaps) should defeat Flowercula -> State 1
    for slap in 0..4 {
        if slap % 2 == 0 {
            for x in (40..180).rev() {
                fc.handle_flowercula_swipe(x + 1, x, 2, 0);
            }
        } else {
            for x in 41..=180 {
                fc.handle_flowercula_swipe(x - 1, x, 2, 0);
            }
        }
    }
    assert_eq!(
        fc.n_state, 1,
        "5 slaps across Flowercula must clear State 4 into Hit (State 1)"
    );
}

#[test]
fn verify_full_ui_navigation_and_optional_parity_dump() {
    let Some(pxo_path) = find_local_pxo() else {
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("open local PXO");
    let mut game = MusicWorldGame::new(pxo).expect("init game");
    game.set_unlock_all(true);
    let mut renderer = Renderer::new();

    let out_dir = std::env::var("MW_PARITY_OUT").ok();

    let save_ppm = |name: &str, fb: &[u16]| {
        if let Some(ref dir) = out_dir {
            let _ = std::fs::create_dir_all(dir);
            let path = Path::new(dir).join(format!("{name}.ppm"));
            let mut buf = Vec::with_capacity(32 + SCREEN_WIDTH * SCREEN_HEIGHT * 3);
            buf.extend_from_slice(
                format!("P6\n{} {}\n255\n", SCREEN_WIDTH, SCREEN_HEIGHT).as_bytes(),
            );
            for &px in fb {
                let r5 = ((px >> 11) & 0x1F) as u8;
                let g6 = ((px >> 5) & 0x3F) as u8;
                let b5 = (px & 0x1F) as u8;
                buf.push((r5 << 3) | (r5 >> 2));
                buf.push((g6 << 2) | (g6 >> 4));
                buf.push((b5 << 3) | (b5 >> 2));
            }
            let _ = std::fs::write(path, buf);
        }
    };

    // Splash -> Title -> MainMenu -> GameMode -> Difficulty -> SongSelect
    game.state_frame = 5;
    game.render(&mut renderer);
    save_ppm("01_splash", &renderer.fb);

    game.enter_state(GameState::Title);
    for _ in 0..8 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("02_title", &renderer.fb);

    game.enter_state(GameState::MainMenu);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("03_main_menu", &renderer.fb);

    game.enter_state(GameState::GameMode);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("04_game_mode", &renderer.fb);

    // Also test fresh locked GameMode
    game.set_unlock_all(false);
    game.render(&mut renderer);
    save_ppm("04b_game_mode_locked", &renderer.fb);
    game.set_unlock_all(true);

    game.play_mode = PlayMode::FreePlay;
    game.enter_state(GameState::Difficulty);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("05_difficulty", &renderer.fb);

    game.selected_diff = Difficulty::Easy;
    game.selected_song = 0;
    game.enter_state(GameState::SongSelect);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("06_song_select_s1", &renderer.fb);

    game.selected_song = 2;
    game.render(&mut renderer);
    save_ppm("06b_song_select_s3_flowercula", &renderer.fb);

    game.enter_state(GameState::JukeBox);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("07_jukebox", &renderer.fb);

    game.enter_state(GameState::Settings);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("08_settings", &renderer.fb);

    game.enter_state(GameState::Instructions);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("09_instructions_p1", &renderer.fb);

    // Boss Siren & Boss Gameplay renders for all 4 bosses
    game.selected_song = 2;
    game.enter_state(GameState::BossIntro);
    game.state_frame = 2;
    game.render(&mut renderer);
    save_ppm("10_boss_siren", &renderer.fb);

    game.state_frame = 40;
    game.render(&mut renderer);
    save_ppm("11_boss_comic_flowercula", &renderer.fb);

    // Gameplay renders: Normal Puzzle, DJ Mode, and all 4 Bosses
    game.start_song(PlayMode::FreePlay, 0, Difficulty::Easy);
    for _ in 0..120 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("12_gameplay_s1_puzzle", &renderer.fb);

    game.start_song(PlayMode::DjMode, 0, Difficulty::Easy);
    for _ in 0..120 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("13_gameplay_dj_mode", &renderer.fb);

    for &(si, name) in &[
        (2usize, "14_boss_flowercula"),
        (5, "15_boss_kongga"),
        (8, "16_boss_invader"),
        (9, "17_boss_shutter"),
    ] {
        game.start_song(PlayMode::Story, si, Difficulty::Easy);
        for _ in 0..20 {
            game.step_logic_tick();
        }
        game.render(&mut renderer);
        save_ppm(name, &renderer.fb);
    }

    // Touch sanity on Title -> MainMenu
    game.enter_state(GameState::Title);
    game.on_touch(TouchAction::Up, 120, 200);
    assert_eq!(game.state, GameState::MainMenu);
}

#[test]
fn verify_all_menus_parity_dump() {
    let Ok(dir) = std::env::var("MW_MENU_PARITY_OUT") else {
        return;
    };
    let Some(pxo_path) = find_local_pxo() else {
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("open local PXO");
    let mut game = MusicWorldGame::new(pxo).expect("init game");
    let mut renderer = Renderer::new();

    let save_ppm = |name: &str, fb: &[u16]| {
        let _ = std::fs::create_dir_all(&dir);
        let path = Path::new(&dir).join(format!("{name}.ppm"));
        let mut buf = Vec::with_capacity(32 + SCREEN_WIDTH * SCREEN_HEIGHT * 3);
        buf.extend_from_slice(format!("P6\n{} {}\n255\n", SCREEN_WIDTH, SCREEN_HEIGHT).as_bytes());
        for &px in fb {
            let r5 = ((px >> 11) & 0x1F) as u8;
            let g6 = ((px >> 5) & 0x3F) as u8;
            let b5 = (px & 0x1F) as u8;
            buf.push((r5 << 3) | (r5 >> 2));
            buf.push((g6 << 2) | (g6 >> 4));
            buf.push((b5 << 3) | (b5 >> 2));
        }
        let _ = std::fs::write(path, buf);
    };

    // 1. Splash LG & Com2uS
    game.state_frame = 5;
    game.render(&mut renderer);
    save_ppm("m01_splash_lg", &renderer.fb);
    game.state_frame = 25;
    game.render(&mut renderer);
    save_ppm("m01b_splash_com2us", &renderer.fb);

    // 2. Title
    game.enter_state(GameState::Title);
    for _ in 0..8 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m02_title", &renderer.fb);

    // 3. Main Menu
    game.enter_state(GameState::MainMenu);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m03_main_menu", &renderer.fb);

    // 4. Story Continue
    game.enter_state(GameState::StoryContinue);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m04_story_continue", &renderer.fb);

    // 5. Game Mode (locked & unlocked)
    game.set_unlock_all(false);
    game.enter_state(GameState::GameMode);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m05_gamemode_locked", &renderer.fb);

    game.set_unlock_all(true);
    game.render(&mut renderer);
    save_ppm("m05b_gamemode_unlocked", &renderer.fb);

    // 6. Difficulty (locked Hard vs unlocked)
    game.set_unlock_all(false);
    game.play_mode = PlayMode::Story;
    game.enter_state(GameState::Difficulty);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m06_diff_locked", &renderer.fb);

    game.set_unlock_all(true);
    game.render(&mut renderer);
    save_ppm("m06b_diff_unlocked", &renderer.fb);

    // 7. Song Select (FreePlay locked, FreePlay unlocked s0/s2, DJ Mode)
    game.set_unlock_all(false);
    game.play_mode = PlayMode::FreePlay;
    game.selected_diff = Difficulty::Easy;
    game.selected_song = 0;
    game.enter_state(GameState::SongSelect);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m07_songselect_locked", &renderer.fb);

    game.set_unlock_all(true);
    // Match the record the oracle persisted from the Result capture (Good 5, Perfect 40, Combo 45, Max 30)
    game.save.submit_record(
        PlayMode::Story,
        0,
        0,
        HighScoreRecord {
            stat0: 5,
            stat1: 40,
            stat2: 45,
            stat3: 30,
            high_score: 12345,
            rank: 1,
        },
    );
    game.render(&mut renderer);
    save_ppm("m07b_songselect_s1", &renderer.fb);

    game.selected_song = 2;
    game.render(&mut renderer);
    save_ppm("m07c_songselect_s3", &renderer.fb);

    game.play_mode = PlayMode::DjMode;
    game.selected_song = 0;
    game.enter_state(GameState::SongSelect);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m07d_songselect_dj", &renderer.fb);

    // 8. JukeBox
    game.enter_state(GameState::JukeBox);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m08_jukebox", &renderer.fb);

    // 9. Settings (Row 1 Vibration, Row 2 Note Sync, Row 3 Sound Sync)
    game.enter_state(GameState::Settings);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m09_settings_r1", &renderer.fb);

    game.on_touch(TouchAction::Up, 120, 180);
    game.step_logic_tick();
    game.render(&mut renderer);
    save_ppm("m09b_settings_r2", &renderer.fb);

    game.on_touch(TouchAction::Up, 120, 270);
    game.step_logic_tick();
    game.render(&mut renderer);
    save_ppm("m09c_settings_r3", &renderer.fb);

    // 10. Instructions (All 6 pages!)
    game.enter_state(GameState::Instructions);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    for p in 0..6 {
        game.step_logic_tick();
        game.render(&mut renderer);
        save_ppm(&format!("m10_inst_p{}", p + 1), &renderer.fb);
        if p < 5 {
            game.on_touch(TouchAction::Up, 222, 54);
        }
    }

    // 11. High Scores (Mode, Diff, Viewer)
    game.enter_state(GameState::HighScoreMode);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m11_hs_mode", &renderer.fb);

    game.enter_state(GameState::HighScoreDiff);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m11b_hs_diff", &renderer.fb);

    game.enter_state(GameState::HighScore);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m11c_hs_view", &renderer.fb);

    // 12. Pause Overlay
    game.start_song(PlayMode::FreePlay, 0, Difficulty::Easy);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.toggle_pause();
    game.render(&mut renderer);
    save_ppm("m12_pause", &renderer.fb);

    // 13. World Map & Boss Siren
    game.selected_song = 0;
    game.enter_state(GameState::WorldMap);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m13_world_map", &renderer.fb);

    // 14. Intro Cutscene (Orchestra, Comic 1, Comic 2)
    game.enter_state(GameState::IntroCutscene);
    game.state_frame = 60;
    game.render(&mut renderer);
    save_ppm("m14_intro_orch", &renderer.fb);
    game.state_frame = 240; // phase 80 -> Comic 1 (3 panels)
    game.render(&mut renderer);
    save_ppm("m14b_intro_comic1", &renderer.fb);
    game.state_frame = 330; // phase 110 -> Comic 2 (all panels)
    game.render(&mut renderer);
    save_ppm("m14c_intro_comic2", &renderer.fb);

    // 15. Result Screen & Game Over
    game.start_song(PlayMode::FreePlay, 0, Difficulty::Easy);
    if let Some(sess) = game.session_mut() {
        sess.cnt_perfect = 40;
        sess.cnt_great_good = 5;
        sess.total_hit_combo_pts = 45;
        sess.total_notes_hit = 45;
        sess.max_combo = 30;
        sess.score = 12345;
        sess.finished = true;
    }
    game.step_logic_tick(); // transitions to Result (cleared)
    for _ in 0..45 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m15_result_clear", &renderer.fb);

    game.start_song(PlayMode::FreePlay, 0, Difficulty::Easy);
    if let Some(sess) = game.session_mut() {
        sess.display_hp = 0;
        sess.target_hp = 0;
        sess.failed = true;
    }
    game.step_logic_tick(); // transitions to Result (failed = Game Over)
    for _ in 0..15 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("m15b_gameover", &renderer.fb);
}

#[test]
fn verify_pause_button_click_stays_paused() {
    let Some(pxo_path) = find_local_pxo() else {
        eprintln!("Skipping verify_pause_button_click_stays_paused: no local MusicWorld.pxo");
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("load local PXO");
    let mut game = MusicWorldGame::new(pxo).expect("init game");
    game.start_song(PlayMode::FreePlay, 0, Difficulty::Easy);
    assert!(!game.session().unwrap().paused);

    // Complete tap (Down + Up) on bottom-left Pause button (17, 383) must open Pause and stay paused.
    game.on_touch(TouchAction::Down, 17, 383);
    assert!(
        !game.session().unwrap().paused,
        "Pause should trigger on release so TouchUp does not immediately unpause"
    );
    game.on_touch(TouchAction::Up, 17, 383);
    assert!(
        game.session().unwrap().paused,
        "Pause menu must remain open after releasing the Pause button"
    );

    // A second tap on the bottom-left Back/Pause button cleanly resumes.
    game.on_touch(TouchAction::Down, 17, 383);
    game.on_touch(TouchAction::Up, 17, 383);
    assert!(
        !game.session().unwrap().paused,
        "Second tap should resume gameplay"
    );
}

#[test]
fn verify_story_mode_world_clear_and_unlocks() {
    let Some(pxo_path) = find_local_pxo() else {
        eprintln!("Skipping verify_story_mode_world_clear_and_unlocks: no local MusicWorld.pxo");
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("load local PXO");
    let mut game = MusicWorldGame::new(pxo).expect("init game");
    let mut renderer = Renderer::new();

    let dump_dir = std::env::var("MW_DUMP_STORY_DIR").ok();
    if let Some(ref dir) = dump_dir {
        let _ = std::fs::create_dir_all(dir);
    }
    let save_ppm = |name: &str, fb: &[u16]| {
        if let Some(ref dir) = dump_dir {
            let path = format!("{dir}/{name}.ppm");
            let mut buf = format!("P6\n{} {}\n255\n", SCREEN_WIDTH, SCREEN_HEIGHT).into_bytes();
            buf.reserve(SCREEN_WIDTH * SCREEN_HEIGHT * 3);
            for &c in fb {
                let r = (((c >> 11) & 0x1F) * 255 / 31) as u8;
                let g = (((c >> 5) & 0x3F) * 255 / 63) as u8;
                let b = ((c & 0x1F) * 255 / 31) as u8;
                buf.extend_from_slice(&[r, g, b]);
            }
            std::fs::write(&path, buf).expect("write story verify ppm");
        }
    };

    let clear_current_stage = |game: &mut MusicWorldGame| {
        if let Some(sess) = game.session_mut() {
            sess.cnt_perfect = 40;
            sess.cnt_great_good = 5;
            sess.total_hit_combo_pts = 45;
            sess.total_notes_hit = 45;
            sess.max_combo = 30;
            sess.score = 12345;
            sess.finished = true;
        }
        game.step_logic_tick(); // transitions to Result
        assert_eq!(game.state, GameState::Result);
        for _ in 0..42 {
            game.step_logic_tick();
        }
    };

    // 1. Fresh Story start (song 0, 0 worlds cleared): all 4 dark overlays drawn (`0x0fdfe(400, 0)`).
    game.play_mode = PlayMode::Story;
    game.selected_diff = Difficulty::Easy;
    game.selected_song = 0;
    game.enter_state(GameState::WorldMap);
    for _ in 0..10 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    let fb_w0_dark = renderer.fb.clone();
    save_ppm("01_world_map_0_cleared", &fb_w0_dark);

    // Tapping locked worlds (Jungle, Future City, Dark Moon) or top bar must NOT skip ahead (`0x19650`).
    for &(tx, ty) in &[(58, 255), (159, 160), (54, 80), (20, 60), (220, 60)] {
        game.on_touch(TouchAction::Down, tx, ty);
        game.on_touch(TouchAction::Up, tx, ty);
        assert_eq!(
            game.selected_song, 0,
            "Tapping ({tx}, {ty}) on World Map must not skip ahead to another world"
        );
        assert_eq!(game.state, GameState::WorldMap);
    }

    // Tap Checkmark (223, 383) -> starts Stage 0!
    game.on_touch(TouchAction::Up, 223, 383);
    assert_eq!(game.state, GameState::Gameplay);
    assert_eq!(game.selected_song, 0);

    // 2. Clear Stage 0 -> Story Result (left=EXIT, right=NEXT) -> NEXT -> Inter-Stage Scroll (song=1)
    clear_current_stage(&mut game);
    game.render(&mut renderer);
    save_ppm("02_story_result_s0", &renderer.fb);

    // Tap NEXT (197, 382) -> WorldMap hub runs 45-frame stage transition scroll (`0x119b8`)
    menu_tap(&mut game, 197, 382);
    assert_eq!(game.state, GameState::WorldMap);
    assert_eq!(game.selected_song, 1);
    for _ in 0..20 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("03_stage_scroll_s0_to_s1", &renderer.fb);
    for _ in 0..25 {
        game.step_logic_tick();
    }
    assert_eq!(
        game.state,
        GameState::Gameplay,
        "Stage transition scroll must auto-start Stage 1 at frame 45"
    );
    assert_eq!(game.selected_song, 1);

    // 3. Clear Stage 1 -> NEXT -> Boss 1 Warning Siren + Comic (`song=2`) -> Tap -> Stage 2 (Boss 1)
    clear_current_stage(&mut game);
    menu_tap(&mut game, 197, 382);
    assert_eq!(game.state, GameState::BossIntro);
    assert_eq!(game.selected_song, 2);
    menu_tap(&mut game, 120, 383); // `skip` (label-only button)
    assert_eq!(game.state, GameState::Gameplay);
    assert_eq!(game.selected_song, 2);

    // 4. Clear World 1 Boss (song 2) -> NEXT -> World Map World-Clear Animation (`song=3`)!
    clear_current_stage(&mut game);
    let _ = game.drain_audio_commands();
    menu_tap(&mut game, 197, 382);
    assert_eq!(game.state, GameState::WorldMap);
    assert_eq!(game.selected_song, 3);
    assert_eq!(game.save.story_continue_stage, 3);

    // Step through exact binary keyframes (`0x112f2..0x119b6`):
    // frame 2: slide-up; frame 7: sparkle burst + hop + WorldUnlock SFX;
    // frame 11: 50% dark-overlay fade; frame 17: 7-step march W0->W1; frame 22: settled on W1!
    let mut heard_world_unlock = false;
    for f in 1..=22 {
        game.step_logic_tick();
        if f == 7 {
            let cmds = game.drain_audio_commands();
            heard_world_unlock = cmds.iter().any(|c| {
                matches!(
                    c,
                    mw_core::audio::AudioCommand::PlayWav(mw_pxo::audio::WavSfx::WorldUnlock)
                )
            });
        }
        if matches!(f, 2 | 7 | 11 | 17 | 22) {
            game.render(&mut renderer);
            save_ppm(&format!("04_w1_clear_f{f:02}"), &renderer.fb);
        }
    }
    assert!(
        heard_world_unlock,
        "World Clear animation must play WorldUnlock SFX on frame 7 (sub=2)"
    );
    let fb_w1_cleared = renderer.fb.clone();
    assert_ne!(
        fb_w0_dark, fb_w1_cleared,
        "World 0 Flower Garden must visibly unlock (brighten) after clearing World 1"
    );

    // Verify StoryContinue restores settled World Map with World 0 bright & unlocked!
    game.enter_state(GameState::StoryContinue);
    menu_tap(&mut game, 120, 120); // Continue
    assert_eq!(game.state, GameState::WorldMap);
    assert_eq!(game.selected_song, 3);
    game.render(&mut renderer);
    save_ppm("05_continue_at_w1", &renderer.fb);

    // 5. Clear World 2 Boss (song 5) -> NEXT -> World 2 Cleared (Worlds 0 & 1 bright, Tuney on W2)
    game.start_song(PlayMode::Story, 5, Difficulty::Easy);
    clear_current_stage(&mut game);
    menu_tap(&mut game, 197, 382);
    assert_eq!(game.state, GameState::WorldMap);
    assert_eq!(game.selected_song, 6);
    for f in 1..=22 {
        game.step_logic_tick();
        if matches!(f, 11 | 17 | 22) {
            game.render(&mut renderer);
            save_ppm(&format!("06_w2_clear_f{f:02}"), &renderer.fb);
        }
    }
    let fb_w2_cleared = renderer.fb.clone();
    assert_ne!(
        fb_w1_cleared, fb_w2_cleared,
        "World 1 Jungle must visibly unlock after clearing World 2"
    );

    // 6. Clear World 3 Boss (song 8) -> NEXT -> World 3 Cleared (Worlds 0..2 bright, Tuney on W3 Dark Moon)
    game.start_song(PlayMode::Story, 8, Difficulty::Easy);
    clear_current_stage(&mut game);
    menu_tap(&mut game, 197, 382);
    assert_eq!(game.state, GameState::WorldMap);
    assert_eq!(game.selected_song, 9);
    for f in 1..=22 {
        game.step_logic_tick();
        if matches!(f, 11 | 17 | 22) {
            game.render(&mut renderer);
            save_ppm(&format!("07_w3_clear_f{f:02}"), &renderer.fb);
        }
    }
    let fb_w3_cleared = renderer.fb.clone();
    assert_ne!(
        fb_w2_cleared, fb_w3_cleared,
        "World 2 Future City must visibly unlock after clearing World 3"
    );

    // Tapping Checkmark at song=9 enters Prince Shutter Boss Intro (`0x19670`)
    game.on_touch(TouchAction::Up, 223, 383);
    assert_eq!(game.state, GameState::BossIntro);
    assert_eq!(game.selected_song, 9);

    // 7. Clear World 4 Boss (Prince Shutter, song 9) -> NEXT -> Final World Restored (`song=10`)!
    game.start_song(PlayMode::Story, 9, Difficulty::Easy);
    clear_current_stage(&mut game);
    menu_tap(&mut game, 197, 382);
    assert_eq!(game.state, GameState::WorldMap);
    assert_eq!(game.selected_song, 10);
    for f in 1..=16 {
        game.step_logic_tick();
        if matches!(f, 7 | 11 | 16) {
            game.render(&mut renderer);
            save_ppm(&format!("08_w4_clear_f{f:02}"), &renderer.fb);
        }
    }
    let fb_w4_cleared = renderer.fb.clone();
    assert_ne!(
        fb_w3_cleared, fb_w4_cleared,
        "World 3 Dark Moon must visibly restore after clearing Prince Shutter"
    );

    // Tapping Checkmark at song=10 enters Grand Ending Orchestra + Credits (`0x0a/5`, `0x19664`)
    game.on_touch(TouchAction::Up, 223, 383);
    assert_eq!(game.state, GameState::WorldUnlockCutscene);
    for _ in 0..30 {
        game.step_logic_tick();
    }
    game.render(&mut renderer);
    save_ppm("09_grand_ending", &renderer.fb);

    // 8. Verify Story Mode Result screen left button (`EXIT`) goes to MainMenu (`0x197e4`)
    game.start_song(PlayMode::Story, 0, Difficulty::Easy);
    clear_current_stage(&mut game);
    menu_tap(&mut game, 43, 382);
    assert_eq!(
        game.state,
        GameState::MainMenu,
        "Story Mode Result left button (EXIT) must return to Main Menu"
    );
}

#[test]
fn verify_all_four_boss_defeat_animations() {
    let Some(pxo_path) = find_local_pxo() else {
        eprintln!("Skipping verify_all_four_boss_defeat_animations: no local MusicWorld.pxo");
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("load local PXO");
    let mut game = MusicWorldGame::new(pxo).expect("init game");
    let mut renderer = Renderer::new();

    let dump_dir = std::env::var("MW_DUMP_BOSS_DEFEAT_DIR").ok();
    if let Some(ref dir) = dump_dir {
        let _ = std::fs::create_dir_all(dir);
    }
    let save_ppm = |name: &str, fb: &[u16]| {
        if let Some(ref dir) = dump_dir {
            let path = format!("{dir}/{name}.ppm");
            let mut buf = format!("P6\n{} {}\n255\n", SCREEN_WIDTH, SCREEN_HEIGHT).into_bytes();
            buf.reserve(SCREEN_WIDTH * SCREEN_HEIGHT * 3);
            for &c in fb {
                let r = (((c >> 11) & 0x1F) * 255 / 31) as u8;
                let g = (((c >> 5) & 0x3F) * 255 / 63) as u8;
                let b = ((c & 0x1F) * 255 / 31) as u8;
                buf.extend_from_slice(&[r, g, b]);
            }
            std::fs::write(&path, buf).expect("write boss defeat verify ppm");
        }
    };

    assert_eq!(
        game.assets.boss_explosions.len(),
        8,
        "BOSS_EXPLOSION_TABLE (0x013C_0784) must load 8 frames"
    );
    assert_eq!(
        game.assets.boss_defeat_smoke.len(),
        4,
        "BOSS_DEFEAT_SMOKE_TABLE (0x013C_6578) must load 4 frames"
    );

    for &(song_idx, slug) in &[
        (2usize, "flowercula"),
        (5, "kongga"),
        (8, "invader"),
        (9, "shutter"),
    ] {
        game.start_song(PlayMode::Story, song_idx, Difficulty::Easy);
        if let Some(sess) = game.session_mut() {
            sess.cnt_perfect = 40;
            sess.cnt_great_good = 5;
            sess.total_hit_combo_pts = 45;
            sess.total_notes_hit = 45;
            sess.max_combo = 30;
            sess.score = 12345;
            sess.finished = true;
        }
        game.step_logic_tick(); // finishes stage -> Result (frame 0)
        assert_eq!(game.state, GameState::Result);

        let mut f06_fb = Vec::new();
        let mut f16_fb = Vec::new();
        let mut f24_fb = Vec::new();
        let mut f28_fb = Vec::new();
        let mut f40_fb = Vec::new();

        for f in 1..=40 {
            game.step_logic_tick();
            if f == 6 {
                // Tapping during explosion sequence (<22) must NOT skip Result.
                game.on_touch(TouchAction::Up, 197, 382);
                assert_eq!(
                    game.state,
                    GameState::Result,
                    "{slug}: tapping during explosion sequence must not exit Result"
                );
            }
            if matches!(f, 6 | 16 | 24 | 28 | 40) {
                game.render(&mut renderer);
                save_ppm(&format!("{slug}_f{f:02}"), &renderer.fb);
                match f {
                    6 => f06_fb = renderer.fb.clone(),
                    16 => f16_fb = renderer.fb.clone(),
                    24 => f24_fb = renderer.fb.clone(),
                    28 => f28_fb = renderer.fb.clone(),
                    40 => f40_fb = renderer.fb.clone(),
                    _ => {}
                }
            }
        }

        assert_ne!(
            f06_fb, f16_fb,
            "{slug}: boss defeat animation must evolve between frame 6 and frame 16 (sinking + looping explosions + smoke)"
        );
        assert_ne!(
            f16_fb, f24_fb,
            "{slug}: frame 24 must transition from explosions to Result Card zoom-in"
        );
        assert_ne!(
            f24_fb, f28_fb,
            "{slug}: frame 28 must show springy Result Card zoom expansion"
        );
        assert_ne!(
            f28_fb, f40_fb,
            "{slug}: frame 40 must show settled Result Card with stats & Rank stamp"
        );
    }
}

/// Prince Shutter's laser (`0x0e900`): the hold only needs the touch point within 72 px of the
/// beam (`0x0e42a`), so a finger that lands beside the beam and slides onto it survives, while
/// letting go fails once `age >= 2 * dur / 3`.
#[test]
fn verify_shutter_laser_hold_follows_touch_point() {
    let Some(pxo_path) = find_local_pxo() else {
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("open local PXO");
    let songs = load_song_table(&pxo).expect("load song table");
    let run = |slide_on: bool| -> (i32, i32) {
        let chart = load_chart_with_sync_idx(&pxo, songs[9], Difficulty::Hard, 2).expect("song 9");
        let (mut s, _) = GameplaySession::new(PlayMode::Story, chart);
        let mut cmds = Vec::new();
        let mut min_hp = s.max_hp;
        let (mut down, mut ticks_on_laser, mut lasers) = (false, 0, 0);
        for _ in 0..3000 {
            if s.finished {
                break;
            }
            let laser = (0..s.slots.len()).find(|&i| s.slots[i].obj_type == 12);
            if let Some(i) = laser {
                if ticks_on_laser == 0 {
                    lasers += 1;
                }
                let (bx, by) = (
                    s.slots[i].shutter_beam_x() as i32,
                    s.slots[i].shutter_beam_y() as i32,
                );
                let off = if ticks_on_laser < 5 { 110 } else { 0 };
                if slide_on {
                    if down {
                        s.on_pointer_move(bx + off, by);
                    } else {
                        s.on_pointer_down(bx + off, by);
                        down = true;
                    }
                }
                ticks_on_laser += 1;
            } else if down {
                s.on_pointer_up();
                down = false;
                ticks_on_laser = 0;
            } else {
                ticks_on_laser = 0;
            }
            let before = s.target_hp;
            s.step_logic_tick(None, &mut cmds);
            cmds.clear();
            if laser.is_some() {
                min_hp = min_hp.min(s.target_hp - (before - s.max_hp).max(0));
            }
            s.target_hp = s.max_hp; // keep the run alive; only the laser's damage is measured
            s.display_hp = s.max_hp;
        }
        (lasers, min_hp)
    };
    let (lasers, hp_held) = run(true);
    assert!(lasers >= 1, "Hard must fire the laser attack");
    assert_eq!(
        hp_held, 400,
        "sliding onto the beam and tracking it takes no damage"
    );
    let (_, hp_missed) = run(false);
    assert_eq!(hp_missed, 0, "not holding the beam is the 400 HP knockout");
}
