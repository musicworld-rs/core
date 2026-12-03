//! Lazy sprite cache and verified virtual addresses from `MusicWorld.pxo` / `uncompressed.pxo`.

use mw_pxo::sprite::Sprite;
use mw_pxo::PxoFile;
use std::collections::HashMap;

/// Verified sprite virtual addresses extracted directly from the original binary.
pub mod addr {
    // Splash & Title
    pub const SPLASH_COM2US: u32 = 0x0162_B5D8;
    pub const TITLE_DOT_TILES: [u32; 3] = [0x0129_299C, 0x0129_31EB, 0x0129_3A13];
    pub const TITLE_LOGO: u32 = 0x0161_C29C;
    pub const TITLE_TOUCH_TO_PLAY: u32 = 0x0164_1DC3;

    // Shared Menu UI & All 10 Yellow Headers (0x01653114 table)
    pub const MENU_STAGE_BG_HALF: u32 = 0x016A_36F0; // Mirrored pink spotlight stage BG (120,400) & (119,400,flip)
    pub const MENU_BG: u32 = 0x0169_C414;            // Top 240x122 rainbow arch overlay
    pub const CARD_CORNER_TOP: u32 = 0x0164_0020;    // Glossy purple card top-left corner (mirror for right)
    pub const CARD_CORNER_BOT: u32 = 0x0164_012C;    // Glossy purple card bottom-left corner (mirror for right)
    pub const START_PILL_BG: u32 = 0x0168_CD93;      // Song Select START button glossy pill
    pub const START_PILL_LABEL: u32 = 0x0164_16C2;   // Song Select "START" label
    pub const DJ_HIT_BAR_SEG: u32 = 0x0143_ED04;     // DJ Mode horizontal neon hit bar tile (y = 148)

    /// Exact oracle-verified Song Select 84x84 thumbnail `(sprite_vaddr, crop_x, crop_y)` for all 10 stages.
    /// Boss stages 3, 6, 9 crop the hidden boss silhouettes inside `level_bgs[1, 3, 5]`; stage 10 crops the vortex!
    pub const SONG_THUMBNAILS: [(u32, i32, i32); 10] = [
        (0x0129_4254, -11, -56),  // Stage 1: Flower Garden 1
        (0x012A_BC59, -78, -156), // Stage 2: Flower Garden 2
        (0x012A_BC59, -38, -76),  // Stage 3: Flowercula (purple rose silhouette in temple)
        (0x012C_34E4, -38, 34),   // Stage 4: Jungle 1
        (0x012D_AD6F, -15, -136), // Stage 5: Jungle 2
        (0x012D_AD6F, -1, -6),    // Stage 6: Kongga (silhouette on jungle cliff vs moon)
        (0x012F_25FA, -3, 4),     // Stage 7: Future City 1
        (0x0130_9E85, -38, -196), // Stage 8: Future City 2
        (0x0130_9E85, -6, 34),    // Stage 9: Space Invader (giant pink mecha hologram)
        (0x0132_1728, -23, -66),  // Stage 10: Prince Shutter (cyan hyperspace vortex)
    ];
    pub const MENU_HEADER_MAIN: u32 = 0x0164_6B40;
    pub const MENU_HEADER_GAMEMODE: u32 = 0x0164_81AC;
    pub const MENU_HEADER_FREEPLAY: u32 = 0x0164_8D31;
    pub const MENU_HEADER_JUKEBOX: u32 = 0x0164_A4A3;
    pub const MENU_HEADER_HIGHSCORE: u32 = 0x0164_AE4C;
    pub const MENU_HEADER_INSTRUCTION: u32 = 0x0164_C41D;
    pub const MENU_HEADER_SETTINGS: u32 = 0x0164_DAE5;
    pub const MENU_HEADER_DJ: u32 = 0x0164_EF14;
    pub const MENU_HEADER_CRAZY: u32 = 0x0165_01A0;
    pub const MENU_HEADER_STORY: u32 = 0x0165_1954;

    pub const MENU_PILL_ANIM: [u32; 4] = [0x0168_369C, 0x0168_382E, 0x0168_5372, 0x0168_679F];
    pub const MENU_MAIN_LABELS: [u32; 6] = [
        0x0162_F2A4, // Play
        0x0162_F60A, // JukeBox
        0x0162_FB4D, // Instruction
        0x0163_0200, // Settings
        0x0163_0833, // High Score
        0x0163_0FC4, // Exit
    ];
    pub const BACK_BTN_ANIM: [u32; 4] = [0x0169_8EE5, 0x0169_9068, 0x0169_9689, 0x0169_995F];
    pub const BIG_CIRCLE_BTN: u32 = 0x0169_2E25;
    pub const BACK_ARROW: u32 = 0x0169_AAFB;
    pub const PAUSE_ICON: u32 = 0x0169_AA44;
    pub const CHECK_ICON: u32 = 0x0169_ACEC;
    pub const LEFT_ARROW: u32 = 0x0169_AECF;
    pub const RIGHT_ARROW: u32 = 0x0169_B048;
    pub const PREV_TRACK_ICON: u32 = 0x0169_B1B5;
    pub const NEXT_TRACK_ICON: u32 = 0x0169_B28C;
    pub const PLAY_TRIANGLE_ICON: u32 = 0x0167_44F8;
    pub const PAUSE_BARS_ICON: u32 = 0x0167_4CB7;
    pub const EQ_BAR_WHITE: u32 = 0x0167_65D4;
    pub const EQ_BAR_YELLOW: u32 = 0x0167_65BC;

    // Pause Overlay (exact verified oracle addresses)
    pub const PAUSE_HEADER: u32 = 0x0165_6056;
    pub const LABEL_NEW_GAME: u32 = 0x0167_6628;
    pub const LABEL_CONTINUE: u32 = 0x0167_6CF2;
    pub const LABEL_RESTART: u32 = 0x0167_729C;
    pub const LABEL_MAIN_MENU: u32 = 0x0167_776C;

    // Settings Labels & Slider Knob
    pub const LABEL_VOLUME: u32 = 0x0167_BB90;
    pub const LABEL_VIBRATION: u32 = 0x0167_C237;
    pub const LABEL_NOTE_SYNC: u32 = 0x0167_CA4A;
    pub const LABEL_SOUND_SYNC: u32 = 0x0167_D4AE;

    // GameMode & Difficulty circles (exact verified oracle addresses)
    pub const CIRCLE_BTN: u32 = 0x0169_4ED8;
    pub const PADLOCK: u32 = 0x0168_0568;
    pub const ICON_STORY: u32 = 0x0163_6A10;
    pub const ICON_FREEPLAY: u32 = 0x0163_7FD9;
    pub const ICON_DJ: u32 = 0x0163_9BF5;
    pub const ICON_CRAZY: u32 = 0x0163_ADAE;
    pub const LABEL_STORY: u32 = 0x0163_3920;
    pub const LABEL_FREEPLAY: u32 = 0x0163_3EAA;
    pub const LABEL_DJ: u32 = 0x0163_45AE;
    pub const LABEL_CRAZY: u32 = 0x0163_496E;

    pub const ICON_EASY: u32 = 0x0163_D908;
    pub const LABEL_EASY: u32 = 0x0163_C080;
    pub const ICON_NORMAL: u32 = 0x0163_E3C3;
    pub const LABEL_NORMAL: u32 = 0x0163_C441;
    pub const LABEL_HARD: u32 = 0x0163_C82B;

    // Result & Game Over Banners / Labels / Rank Stamps
    pub const GAME_OVER_LEFT: u32 = 0x0165_AC2C;
    pub const GAME_OVER_RIGHT: u32 = 0x0165_CFCE;
    pub const RETRY_LABEL: u32 = 0x0166_39C7;
    pub const RESULT_HAPPY_TUNEY: [u32; 2] = [0x0166_444C, 0x0166_4BD4];
    pub const RESULT_CRY_TUNEY: [u32; 2] = [0x0166_5550, 0x0166_6123];

    pub const LABEL_GOOD: u32 = 0x0166_D1D4;
    pub const LABEL_PERFECT: u32 = 0x0166_D682;
    pub const LABEL_COMBO: u32 = 0x0166_DD4A;
    pub const LABEL_MAX_COMBO: u32 = 0x0166_E388;
    pub const LABEL_SCORE: u32 = 0x0166_EC21;
    pub const LABEL_WORLD_OPENED: u32 = 0x0166_EEEC;
    pub const LABEL_RANK: u32 = 0x0166_F502;

    pub const RANK_BIG_TABLE: u32 = 0x0167_44DC; // 7 stamps: S, A, B, C, D, E, F
    pub const RANK_MINI_TABLE: u32 = 0x0166_FF9C; // 7 mini ranks: S..F

    // World Map (Story Mode)
    pub const WORLD_MAP_OCEAN: u32 = 0x016D_F4F4;
    pub const WORLD_MAP_ISLANDS: [u32; 4] = [
        0x016F_41F6, // World 1: Flower Garden
        0x016F_48E3, // World 2: Jungle
        0x016F_A939, // World 3: Future City
        0x0170_0CB6, // Final: Dark Moon
    ];

    // Intro Orchestra Cutscene
    pub const CUTSCENE_SKY: u32 = 0x013C_6588;
    pub const CUTSCENE_STAGE: u32 = 0x013D_3D51;
    pub const CUTSCENE_ORCH_1: u32 = 0x013D_B637;
    pub const CUTSCENE_ORCH_2: u32 = 0x013D_D1EF;
    pub const CUTSCENE_CONDUCTOR: u32 = 0x013E_06E8;
    pub const SKIP_LABEL: u32 = 0x0164_2DFE;

    // Boss Portrait & Defeat Cutscene Sprites (oracle-verified)
    pub const FLOWERCULA_FACE: u32 = 0x014D_96B2;
    pub const FLOWERCULA_CRY: u32 = 0x014E_32C8;
    pub const KONGGA_BODY: u32 = 0x0150_8964;
    pub const KONGGA_HURT: u32 = 0x0151_ABC9;
    pub const INVADER_HEAD_PRISTINE: u32 = 0x0154_07B4;
    pub const INVADER_HEAD_WRECKED: u32 = 0x0154_5E13;
    pub const SHUTTER_FACE: u32 = 0x015B_B532;
    pub const SHUTTER_DEFEAT: u32 = 0x015C_6BFE;

    // Gameplay Level BGs (6 stages at 0x01321710) & Animated Hyperspace Tunnel (7 frames at 0x013738A0)
    pub const LEVEL_BG_TABLE: u32 = 0x0132_1710;
    pub const LEVEL_BG_COUNT: usize = 6;
    pub const TUNNEL_BG_TABLE: u32 = 0x0137_38A0;
    pub const TUNNEL_BG_COUNT: usize = 7;

    // Gameplay Puzzle Tiles
    pub const PUZZLE_TILES: [u32; 4] = [0x0129_0CD1, 0x0129_06B1, 0x0129_0B90, 0x0129_01D8];

    // Gameplay HUD, Combo, Fever & Boss Warning
    pub const HP_GAUGE_FRAME: u32 = 0x0162_C0F0;
    pub const HP_BAR_SEGMENTS: [u32; 4] = [0x0162_EEA0, 0x0162_EF21, 0x0162_EFA2, 0x0162_F023];
    pub const SCORE_DIGIT_TABLE: u32 = 0x0147_FDDC; // 10 ptrs for '0'..'9'
    pub const COMBO_LOGO_SMALL: u32 = 0x0147_1E6C;
    pub const COMBO_LOGO_BIG: u32 = 0x0147_1F03;
    pub const COMBO_DIGIT_TABLE: u32 = 0x014A_97CC; // 11 ptrs: 0..9, %
    pub const DJ_BEAM_TABLE: u32 = 0x0147_B044;     // 4 lane hit beam frames
    pub const FEVER_FAN_TABLE: u32 = 0x0147_B054;   // 3 starburst stage fan frames
    pub const FEVER_BANNER_TABLE: u32 = 0x014D_93DC; // 7 animated FEVER! Tuney frames
    pub const BOSS_SIREN_FRAMES: [u32; 2] = [0x0166_8534, 0x0166_AEC1];
    pub const BOSS_WARNING_TEXT: u32 = 0x0166_C766;
    pub const STYLUS_ICON: u32 = 0x0166_6D84;
    pub const TAG_TAP: u32 = 0x0166_7501;
    pub const TAG_DRAG: u32 = 0x0166_78E7;
    pub const DRAG_ARROW_RED: u32 = 0x0166_725A;
    pub const INST_TITLE_BAR: u32 = 0x0168_8987;
    pub const HP_DEMO_FRAME: u32 = 0x0168_0918;
    pub const HP_TAG_OK: u32 = 0x0168_3330;

    // Drag Staff & Spiky Electric Drag Tuney (exact verified from Instruction page 3 & Song 2 oracle!)
    pub const DRAG_SPIKY_TUNEY: [u32; 2] = [0x0145_7F94, 0x0145_853C];
    pub const DRAG_ARCH_CURVE: u32 = 0x0145_7A04;
    pub const DRAG_ARCH_SEG: u32 = 0x0145_7F50;
    pub const DRAG_PURPLE_CLEF: u32 = 0x0145_8E14;
    pub const DRAG_STAFF_CURVE: u32 = 0x0145_7CAA;
    pub const DRAG_STAFF_SEG: u32 = 0x0145_7F69;
    pub const DRAG_TREBLE_CLEF: u32 = 0x0145_8B9C;

    // Early-tap Electrocuted Skull Death, Late-tap Squish, & Falling Miss Sweatdrops (oracle-verified!)
    pub const ELECTROCUTE_DEATH: [u32; 2] = [0x0148_5354, 0x0148_5826];
    pub const LATE_SQUISH_BODY: u32 = 0x0148_6340;
    pub const LATE_SQUISH_MARK: u32 = 0x0148_A232;
    pub const MISS_SWEATDROP: [u32; 2] = [0x0149_0DE2, 0x0149_0E18];

    // Bonus Scratch Inflating Giant Light-Blue Tuney (25 frames = 5 sizes x 5 spin angles!)
    pub const SCRATCH_INFLATE_TABLE: u32 = 0x0123_8530;
    pub const SCRATCH_POP_TABLE: u32 = 0x0129_01CC;

    // Gameplay Notes: Sparkles, Yellow Flight Sets, Big/Med/Small Consecutive Tuneys, Blue Tuneys
    pub const SPARKLE_TABLE: u32 = 0x0149_17F4;        // 8 spinning cyan target swirl frames
    pub const GOLD_SPARKLE_TABLE: u32 = 0x0145_99B0;   // 5 golden star trail frames
    pub const TUNEY_FLIGHT_TABLE: u32 = 0x0144_87BC;   // 35 frames: [8..17]=up, [17..26]=left, [26..35]=right
    pub const BIG_TUNEY_TABLE: u32 = 0x0145_7998;      // 27 frames: [0..9]=Big, [9..18]=Med, [18..27]=Small
    pub const BLUE_SPIN_TABLE: u32 = 0x0146_9FC8;      // 5 spinning Blue Tuney frames (Drag)
    pub const BLUE_BIG_TABLE: u32 = 0x0147_1E4C;       // 8 frames: [0]=BigBlue,[1..4]=BigBurst,[4]=MedBlue,[5..8]=MedBurst
    pub const MISS_TUNEY_TABLE: u32 = 0x0148_A274;     // 6 shocked miss Tuney frames + sweatdrop

    // 3-Tier Hit Burst Animations (Good / Great / Perfect)
    pub const BURST_GOOD_TABLE: u32 = 0x0145_FFD0;     // 5 cyan glow burst frames
    pub const BURST_GREAT_TABLE: u32 = 0x0146_9480;    // 6 fiery red starburst frames
    pub const BURST_PERFECT_TABLE: u32 = 0x014A_5AAC;  // 6 rainbow planetary starburst frames

    // Scratch Disk & Crowd
    pub const SCRATCH_DISK_TABLE: u32 = 0x0169_AA0C; // 3 frames, 109x109 vinyl disk
    pub const CROWD_TUNEY_BACK: u32 = 0x0148_0A78;
    pub const CROWD_TUNEY_FRONT: u32 = 0x0148_0F59;
    pub const CROWD_TUNEY_CHEER: [u32; 2] = [0x0148_26B2, 0x0148_303B];
    pub const CROWD_TUNEY_CRY: [u32; 2] = [0x0148_3B27, 0x0148_402D];

    // Authentic Multi-Part Boss Sprite Tables (oracle-verified from 0x08800..0x0a500)
    pub const BOSS_FLOWERCULA_TABLE: u32 = 0x0150_88E0;     // 33 parts (Stage 3: Flowercula)
    pub const BOSS_KONGGA_TABLE: u32 = 0x0154_007C;         // 27 parts (Stage 6: Kongga)
    pub const BOSS_INVADER_HEADS_TABLE: u32 = 0x015B_0654;  // 11 entries: 3 helmet states + 8 LEDs
    pub const BOSS_INVADER_PARTS_TABLE: u32 = 0x015B_0680;  // 33 parts (Stage 9: Space Invader Mecha)
    pub const BOSS_SHUTTER_PARTS_TABLE: u32 = 0x015E_7860;  // 34 parts (Stage 10: Prince Shutter)
    pub const BOSS_SHUTTER_GAS_TABLE: u32 = 0x015E_AF60;    // 6 swirling green gas clouds
    pub const BONUS_BURST_TABLE: u32 = 0x0128_E088;         // 4 "BONUS!" burst frames
}

pub struct AssetBank {
    pxo: PxoFile,
    cache: HashMap<u32, Sprite>,
    pub level_bgs: Vec<u32>,
    pub tunnel_bgs: Vec<u32>,
    pub score_digits: [u32; 10],
    pub combo_digits: [u32; 11],
    pub rank_big: Vec<u32>,
    pub rank_mini: Vec<u32>,
    pub sparkle_frames: Vec<u32>,
    pub gold_sparkle_frames: Vec<u32>,
    /// 35 frames: [8..17]=straight up, [17..26]=angled left, [26..35]=angled right
    pub tuney_flight_frames: Vec<u32>,
    /// 27 frames: [0..9]=Big Yellow, [9..18]=Medium Yellow, [18..27]=Small Yellow
    pub big_tuney_frames: Vec<u32>,
    /// 5 spinning Blue Tuney frames
    pub blue_spin_frames: Vec<u32>,
    /// 8 frames: [0]=BigBlue, [1..4]=BigBlueBurst, [4]=MedBlue, [5..8]=MedBlueBurst
    pub blue_big_frames: Vec<u32>,
    pub miss_tuney_frames: Vec<u32>,
    pub burst_good_frames: Vec<u32>,
    pub burst_great_frames: Vec<u32>,
    pub burst_perfect_frames: Vec<u32>,
    pub dj_beam_frames: Vec<u32>,
    pub fever_fan_frames: Vec<u32>,
    pub fever_banner_frames: Vec<u32>,
    pub scratch_frames: Vec<u32>,
    pub scratch_inflate_frames: Vec<u32>,
    pub scratch_pop_frames: Vec<u32>,
    pub bonus_burst_frames: Vec<u32>,
    /// Stage 3 Flowercula multi-part sprites (`0x0150_88E0`, 33 entries)
    pub boss_flowercula: Vec<u32>,
    /// Stage 6 Kongga multi-part sprites (`0x0154_007C`, 27 entries)
    pub boss_kongga: Vec<u32>,
    /// Stage 9 Space Invader Mecha heads + forehead LEDs (`0x015B_0654`, 11 entries)
    pub boss_invader_heads: Vec<u32>,
    /// Stage 9 Space Invader Mecha body/limb/fx parts (`0x015B_0680`, 33 entries)
    pub boss_invader_parts: Vec<u32>,
    /// Stage 10 Prince Shutter Medusa body/tentacle/lightning parts (`0x015E_7860`, 34 entries)
    pub boss_shutter_parts: Vec<u32>,
    /// Stage 10 Prince Shutter swirling gas clouds (`0x015E_AF60`, 6 entries)
    pub boss_shutter_gas: Vec<u32>,
}

impl AssetBank {
    pub fn new(pxo: PxoFile) -> Self {
        let read_tbl = |base: u32, count: usize| -> Vec<u32> {
            (0..count)
                .filter_map(|i| pxo.read_u32(base + (i as u32) * 4).ok())
                .collect()
        };

        let level_bgs = read_tbl(addr::LEVEL_BG_TABLE, addr::LEVEL_BG_COUNT);
        let tunnel_bgs = read_tbl(addr::TUNNEL_BG_TABLE, addr::TUNNEL_BG_COUNT);

        let mut score_digits = [0u32; 10];
        for i in 0..10u32 {
            if let Ok(p) = pxo.read_u32(addr::SCORE_DIGIT_TABLE + i * 4) {
                score_digits[i as usize] = p;
            }
        }
        let mut combo_digits = [0u32; 11];
        for i in 0..11u32 {
            if let Ok(p) = pxo.read_u32(addr::COMBO_DIGIT_TABLE + i * 4) {
                combo_digits[i as usize] = p;
            }
        }

        let rank_big = read_tbl(addr::RANK_BIG_TABLE, 7);
        let rank_mini = read_tbl(addr::RANK_MINI_TABLE, 7);
        let sparkle_frames = read_tbl(addr::SPARKLE_TABLE, 8);
        let gold_sparkle_frames = read_tbl(addr::GOLD_SPARKLE_TABLE, 5);
        let tuney_flight_frames = read_tbl(addr::TUNEY_FLIGHT_TABLE, 35);
        let big_tuney_frames = read_tbl(addr::BIG_TUNEY_TABLE, 27);
        let blue_spin_frames = read_tbl(addr::BLUE_SPIN_TABLE, 5);
        let blue_big_frames = read_tbl(addr::BLUE_BIG_TABLE, 8);
        let miss_tuney_frames = read_tbl(addr::MISS_TUNEY_TABLE, 6);
        let burst_good_frames = read_tbl(addr::BURST_GOOD_TABLE, 5);
        let burst_great_frames = read_tbl(addr::BURST_GREAT_TABLE, 6);
        let burst_perfect_frames = read_tbl(addr::BURST_PERFECT_TABLE, 6);
        let dj_beam_frames = read_tbl(addr::DJ_BEAM_TABLE, 4);
        let fever_fan_frames = read_tbl(addr::FEVER_FAN_TABLE, 3);
        let fever_banner_frames = read_tbl(addr::FEVER_BANNER_TABLE, 7);
        let scratch_frames = read_tbl(addr::SCRATCH_DISK_TABLE, 3);
        let scratch_inflate_frames = read_tbl(addr::SCRATCH_INFLATE_TABLE, 25);
        let scratch_pop_frames = read_tbl(addr::SCRATCH_POP_TABLE, 3);
        let bonus_burst_frames = read_tbl(addr::BONUS_BURST_TABLE, 4);

        let boss_flowercula = read_tbl(addr::BOSS_FLOWERCULA_TABLE, 33);
        let boss_kongga = read_tbl(addr::BOSS_KONGGA_TABLE, 27);
        let boss_invader_heads = read_tbl(addr::BOSS_INVADER_HEADS_TABLE, 11);
        let boss_invader_parts = read_tbl(addr::BOSS_INVADER_PARTS_TABLE, 33);
        let boss_shutter_parts = read_tbl(addr::BOSS_SHUTTER_PARTS_TABLE, 34);
        let boss_shutter_gas = read_tbl(addr::BOSS_SHUTTER_GAS_TABLE, 6);

        Self {
            pxo,
            cache: HashMap::new(),
            level_bgs,
            tunnel_bgs,
            score_digits,
            combo_digits,
            rank_big,
            rank_mini,
            sparkle_frames,
            gold_sparkle_frames,
            tuney_flight_frames,
            big_tuney_frames,
            blue_spin_frames,
            blue_big_frames,
            miss_tuney_frames,
            burst_good_frames,
            burst_great_frames,
            burst_perfect_frames,
            dj_beam_frames,
            fever_fan_frames,
            fever_banner_frames,
            scratch_frames,
            scratch_inflate_frames,
            scratch_pop_frames,
            bonus_burst_frames,
            boss_flowercula,
            boss_kongga,
            boss_invader_heads,
            boss_invader_parts,
            boss_shutter_parts,
            boss_shutter_gas,
        }
    }

    pub fn pxo(&self) -> &PxoFile {
        &self.pxo
    }

    /// Decode and cache a sprite by virtual address.
    pub fn sprite(&mut self, vaddr: u32) -> Option<&Sprite> {
        if vaddr == 0 {
            return None;
        }
        if !self.cache.contains_key(&vaddr) {
            if let Ok(s) = Sprite::decode(&self.pxo, vaddr) {
                self.cache.insert(vaddr, s);
            } else {
                return None;
            }
        }
        self.cache.get(&vaddr)
    }
}
