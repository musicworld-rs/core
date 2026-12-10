//! Lazy sprite cache and verified virtual addresses extracted 1:1 from `MusicWorld.pxo` / `uncompressed.pxo`.

use mw_pxo::sprite::Sprite;
use mw_pxo::PxoFile;
use std::collections::HashMap;

/// Verified sprite virtual addresses and pointer tables from the original ARM Thumb-1 binary.
pub mod addr {
    // Splash & Title
    pub const SPLASH_COM2US: u32 = 0x0162_B5D8;
    pub const SPLASH_LOGO_1_PTR: u32 = 0x0162_C0EC; // [0x0162c07c + 0x70]
    pub const SPLASH_LOGO_2_PTR: u32 = 0x0165_AC28; // [0x0165abfc + 0x2c]
    pub const TITLE_DOT_TILES: [u32; 3] = [0x0129_299C, 0x0129_31EB, 0x0129_3A13];
    pub const TITLE_BG_TILES_TABLE: u32 = 0x0129_4248; // 3 tile sprites
    pub const TITLE_LOGO: u32 = 0x0161_C29C;
    pub const TITLE_TOUCH_TO_PLAY: u32 = 0x0164_1DC3;

    // Shared Menu UI & All 10 Yellow Headers (0x01653114 table)
    pub const MENU_STAGE_BG_HALF: u32 = 0x016A_36F0; // Mirrored pink spotlight stage BG
    pub const MENU_BG: u32 = 0x0169_C414; // Top 240x122 rainbow arch overlay
    pub const CARD_CORNER_TOP: u32 = 0x0164_0020; // Glossy purple card top-left corner
    pub const CARD_CORNER_BOT: u32 = 0x0164_012C; // Glossy purple card bottom-left corner
    pub const START_PILL_BG: u32 = 0x0168_CD93; // Song Select START button glossy pill
    pub const START_PILL_LABEL: u32 = 0x0164_16C2; // Song Select "START" label
    pub const DJ_HIT_BAR_SEG: u32 = 0x0143_ED04; // DJ Mode horizontal neon hit bar tile (y = 148)
    pub const DJ_JUDGE_BAR_TBL: u32 = 0x0143_EDE4; // DJ judge line sprites

    /// Exact RO_0x1ce28 Song Select / JukeBox / HighScore 76x76 thumbnail crop `(dx, dy)` relative to `(card_x=22, thumb_y=84)`.
    pub const THUMB_CROP_OFFSETS: [(i32, i32); 10] = [
        (-33, -140),
        (-100, -240),
        (-60, -160),
        (-60, -50),
        (-37, -220),
        (-23, -90),
        (-25, -80),
        (-60, -280),
        (-28, -50),
        (-45, -150),
    ];

    /// Legacy compatibility `(sprite_vaddr, crop_x, crop_y)` for Song Select 84x84 cards.
    pub const SONG_THUMBNAILS: [(u32, i32, i32); 10] = [
        (0x0129_4254, -11, -56),
        (0x012A_BC59, -78, -156),
        (0x012A_BC59, -38, -76),
        (0x012C_34E4, -38, 34),
        (0x012D_AD6F, -15, -136),
        (0x012D_AD6F, -1, -6),
        (0x012F_25FA, -3, 4),
        (0x0130_9E85, -38, -196),
        (0x0130_9E85, -6, 34),
        (0x0132_1728, -23, -66),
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

    /// Menu button sprites (`0x19a22`): 5 button types x 8 frames. Type 1 long pill, 2 medium pill,
    /// 3 short pill, 4 bubble, 5 back button. Frames 0..=3 are the entry steps 1..=4 (dot, overshoot,
    /// undershoot, final), 4 the exit shrink, 5..=7 the pressed button's orange pop, shrink and dot.
    pub const BTN_BG_TABLE: u32 = 0x0169_A9A4; // 40 ptrs (5 styles x 8 anim frames)
    pub const MENU_PILL_ANIM: [u32; 4] = [0x0168_369C, 0x0168_382E, 0x0168_5372, 0x0168_679F];
    pub const MENU_MAIN_LABELS: [u32; 6] = [
        0x0162_F2A4, // Play
        0x0162_F60A, // JukeBox
        0x0162_FB4D, // Instruction
        0x0163_0200, // Settings
        0x0163_0833, // High Score
        0x0163_0FC4, // Exit
    ];
    /// Pressed-label variants (larger, bolder), the second half of each label table
    /// (`0x0163_38F0`: 6 normal + 6 pressed).
    pub const MENU_MAIN_LABELS_PRESSED: [u32; 6] = [
        0x0163_1227,
        0x0163_1646,
        0x0163_1C93,
        0x0163_24D4,
        0x0163_2C5A,
        0x0163_35FE,
    ];
    /// `0x0163_69F0`: Story / FreePlay / DJ / Crazy labels, then their pressed variants.
    pub const MODE_LABELS_PRESSED: [u32; 4] = [0x0163_4F18, 0x0163_5589, 0x0163_5E67, 0x0163_6323];
    /// `0x0163_D8F0`: Easy / Normal / Hard labels, then their pressed variants.
    pub const DIFF_LABELS_PRESSED: [u32; 3] = [0x0163_CB2F, 0x0163_CFBD, 0x0163_D538];
    /// `0x0167_99A0`: New Game / Continue / Restart / Main Menu, then their pressed variants.
    pub const LABEL_NEW_GAME_PRESSED: u32 = 0x0167_7DC3;
    pub const LABEL_CONTINUE_PRESSED: u32 = 0x0167_8616;
    pub const LABEL_RESTART_PRESSED: u32 = 0x0167_8C54;
    pub const LABEL_MAIN_MENU_PRESSED: u32 = 0x0167_9224;
    /// `0x0169_C3D4[9]`: the back button's pressed arrow.
    pub const BACK_ARROW_PRESSED: u32 = 0x0169_B471;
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
    pub const JUKE_CTRL_TABLE: u32 = 0x0167_65AC; // 4 ptrs

    // Pause Overlay & Result Headers
    pub const PAUSE_HDR_TABLE: u32 = 0x0165_8BDC; // [0]=RESULT (199x59), [1]=PAUSE (209x53)
    pub const PAUSE_HEADER: u32 = 0x0165_6056;
    pub const LABEL_NEW_GAME: u32 = 0x0167_6628;
    pub const LABEL_CONTINUE: u32 = 0x0167_6CF2;
    pub const LABEL_RESTART: u32 = 0x0167_729C;
    pub const LABEL_MAIN_MENU: u32 = 0x0167_776C;

    // Settings Labels & Slider Bars
    pub const SETTINGS_LABELS_TABLE: u32 = 0x0168_0548; // 8 ptrs: [0..3] unsel, [4..7] selected white-outline
    pub const LABEL_VOLUME: u32 = 0x0167_BB90;
    pub const LABEL_VIBRATION: u32 = 0x0167_C237;
    pub const LABEL_NOTE_SYNC: u32 = 0x0167_CA4A;
    pub const LABEL_SOUND_SYNC: u32 = 0x0167_D4AE;
    pub const LABEL_VIBRATION_SEL: u32 = 0x0167_E707;
    pub const LABEL_NOTE_SYNC_SEL: u32 = 0x0167_EF26;
    pub const LABEL_SOUND_SYNC_SEL: u32 = 0x0167_F996;
    pub const SETTINGS_BARS_TABLE: u32 = 0x0167_BB74; // 7 ptrs
                                                      // Settings row glossy rounded-rect corner sprites (from `0x14616` selected / `0x13df8` unselected).
    pub const SET_ROW_SEL_CORNER_TOP: u32 = 0x0167_9A48; // 14x14 white border + (156,48,255) body
    pub const SET_ROW_SEL_CORNER_BOT: u32 = 0x0167_9A8D; // 14x14
    pub const SET_ROW_UNSEL_CORNER_TOP: u32 = 0x0167_99C0; // 10x10 (90,40,189) body
    pub const SET_ROW_UNSEL_CORNER_BOT: u32 = 0x0167_99DE; // 10x10 body + dark bevel

    // UI Button Text Labels (`UI_TEXT_16 @ 0x0164_6B00`)
    pub const UI_TEXT_NEXT: u32 = 0x0164_02AC;
    pub const UI_TEXT_YES: u32 = 0x0164_0899;
    pub const UI_TEXT_NO: u32 = 0x0164_0C19;
    pub const UI_TEXT_RETRY: u32 = 0x0164_0F3F;
    pub const UI_TEXT_EXIT: u32 = 0x0164_2B98;
    /// Pressed variants: the second half of the button label table at `0x0164_6B00` (8 + 8).
    pub const UI_TEXT_NEXT_PRESSED: u32 = 0x0164_3040;
    pub const UI_TEXT_RETRY_PRESSED: u32 = 0x0164_4097;
    pub const UI_TEXT_EXIT_PRESSED: u32 = 0x0164_64ED;
    // Game Over narrow glossy pill (110x38, anchor 55,19) used for YES / NO.
    pub const GAMEOVER_PILL: u32 = 0x0168_CD93;

    // GameMode & Difficulty circles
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
    pub const ICON_HARD: u32 = 0x0163_F025; // Sunglasses + Electric Guitar Tuney (`DIFF_ICO_3[2]`)
    pub const LABEL_HARD: u32 = 0x0163_C82B;

    // Result & Game Over Banners / Labels / Rank Stamps
    pub const GAMEOVER_TABLE: u32 = 0x0166_6D4C; // 14 ptrs
    pub const GAME_OVER_LEFT: u32 = 0x0165_AC2C;
    pub const GAME_OVER_RIGHT: u32 = 0x0165_CFCE;
    pub const RETRY_LABEL: u32 = 0x0166_39C7;
    pub const RESULT_HAPPY_TUNEY: [u32; 2] = [0x0166_444C, 0x0166_4BD4];
    pub const RESULT_CRY_TUNEY: [u32; 2] = [0x0166_5550, 0x0166_6123];

    pub const RESULT_LABELS_TABLE: u32 = 0x0166_F784; // 7 ptrs: Good,Perfect,Combo,MaxCombo,Score,WorldOpened,Rank
    pub const LABEL_GOOD: u32 = 0x0166_D1D4;
    pub const LABEL_PERFECT: u32 = 0x0166_D682;
    pub const LABEL_COMBO: u32 = 0x0166_DD4A;
    pub const LABEL_MAX_COMBO: u32 = 0x0166_E388;
    pub const LABEL_SCORE: u32 = 0x0166_EC21;
    pub const LABEL_WORLD_OPENED: u32 = 0x0166_EEEC;
    pub const LABEL_RANK: u32 = 0x0166_F502;

    pub const RANK_BIG_TABLE: u32 = 0x0167_44DC; // 7 stamps: S, A, B, C, D, E, F
    pub const RANK_MINI_TABLE: u32 = 0x0166_FF9C; // 7 mini ranks: S..F

    // World Map (`0x0170_611C`, 5 ptrs: [0]=bright restored map, [1..=4]=dark overlays W3..W0)
    pub const WORLD_MAP_TABLE: u32 = 0x0170_611C;
    pub const WORLD_MAP_OCEAN: u32 = 0x016D_F4F4;
    pub const WORLD_MAP_ISLANDS: [u32; 4] = [
        0x016F_41F6, // [1] World 3: Dark Moon / Prince Shutter dark overlay
        0x016F_48E3, // [2] World 2: Future City dark overlay
        0x016F_A939, // [3] World 1: Jungle dark overlay
        0x0170_0CB6, // [4] World 0: Flower Garden dark overlay
    ];
    /// Exact `RO_0x107084` World Map Tuney island offsets `(dx, dy)` for Worlds `0..=3`.
    pub const WORLD_MAP_TUNEY_OFFSETS: [(i32, i32); 4] =
        [(-30, -150), (-120, -253), (-33, -325), (-95, -349)];
    /// Exact `RO_0x1070a4` World Clear Tuney cheer hop offsets (`sub = 2..=4`).
    pub const WORLD_MAP_CHEER_JUMP: [i32; 3] = [10, 12, 5];
    /// Exact `0x0165_A198` (2 ptrs): World Map walking/flying Tuney during inter-world march.
    pub const WORLD_MAP_WALK_TABLE: u32 = 0x0165_A198;
    /// Exact `0x0165_9874` (5 ptrs): Stage Transition Scroll marching Tuney frames (`0x119b8`).
    pub const STAGE_SCROLL_TUNEY_TABLE: u32 = 0x0165_9874;
    /// Exact `0x014A_6CAC` (5 ptrs): Stage Transition Scroll landing Tuney frames (`frame = 40..44`).
    pub const STAGE_SCROLL_LAND_TABLE: u32 = 0x014A_6CAC;
    /// Exact `RO_0x107050` 8-step marching animation frame sequence.
    pub const STAGE_SCROLL_SEQ: [usize; 8] = [0, 1, 2, 3, 4, 3, 2, 1];

    // Cutscenes & Comics
    pub const CUTSCENE_SKY: u32 = 0x013C_6588;
    pub const CUTSCENE_STAGE: u32 = 0x013D_3D51;
    pub const CUTSCENE_SPARKLES: u32 = 0x013D_51C5;
    pub const CUTSCENE_FLOOR_HALF: u32 = 0x013D_52EA;
    pub const CUTSCENE_ORCH_1: u32 = 0x013D_B637;
    pub const CUTSCENE_ORCH_TOP_1: u32 = 0x013D_CC23;
    pub const CUTSCENE_ORCH_2: u32 = 0x013D_D1EF;
    pub const CUTSCENE_CONDUCTOR_ALT: u32 = 0x013D_E065;
    pub const CUTSCENE_CONDUCTOR: u32 = 0x013E_06E8;
    pub const CUTSCENE_BAND_CELLO: u32 = 0x0140_DDA4;
    pub const CUTSCENE_BAND_HORN: u32 = 0x0140_C3B4;
    pub const CUTSCENE_BAND_VIOLIN: u32 = 0x0140_8AA0;
    pub const CUTSCENE_BAND_FLUTE: u32 = 0x0140_A4E8;
    pub const SKIP_LABEL: u32 = 0x0164_2DFE;
    pub const INTRO_COMIC_TABLE: u32 = 0x0140_8A7C; // 9 panels
    /// Intro stage sprites (`0x12aea`): sky, sun, sparkle, stage, fountain, 2 jets, -, -,
    /// conductor frames 9..=12, purple clouds, lightning, Prince Shutter's face, -, gradient line.
    pub const INTRO_SCENE_TABLE: u32 = 0x013E_47D4;
    /// Orchestra member frame tables by instrument type 1..=4 (`0x11d3a`): frames 0..=3 play,
    /// 4..=7 are overlays on frame (n - 4), 8 is the shocked face over frame 0.
    pub const INTRO_BAND_TABLES: [u32; 4] = [0x0140_A4C4, 0x0140_C390, 0x0140_DD80, 0x0141_0BB0];
    /// Electric burst frames; the intro beam uses entries 3 and 4 (`0x12fd0`).
    pub const ELECTRIC_BURST_TABLE: u32 = 0x015F_0AEC;
    pub const SKIP_LABEL_PRESSED: u32 = 0x0164_67E7;
    pub const START_LABEL_PRESSED: u32 = 0x0164_483E;
    pub const BOSS_COMIC_MASTER_TABLE: u32 = 0x013A_844C; // 17 panels (5 + 4 + 4 + 4)
    pub const ABOUT_TABLE: u32 = 0x011F_D908; // 6 credit sprites

    // Boss Portrait & Defeat Cutscene Sprites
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
    pub const PUZZLE_FILL_TABLE: u32 = 0x0129_0E14; // 2 ptrs
    pub const PUZZLE_OUTLINE_TABLE: u32 = 0x0129_0B88; // 2 ptrs
    pub const PUZZLE_FALL_TABLE: u32 = 0x0129_298C; // 4 falling puzzle piece sprites (60x49)

    // Gameplay HUD, Combo, Fever & Boss Warning
    pub const HP_GAUGE_FRAME: u32 = 0x0162_C0F0;
    pub const HP_BAR_SEGMENTS: [u32; 4] = [0x0162_EEA0, 0x0162_EF21, 0x0162_EFA2, 0x0162_F023];
    pub const HP_BAR_9_TABLE: u32 = 0x0162_F280; // 9 exact HP bar color segments
    pub const SCORE_FONT_TABLE: u32 = 0x0147_FD8C; // 30 ptrs (3 styles x 10 digits)
    pub const SCORE_DIGIT_TABLE: u32 = 0x0147_FDDC; // 10 ptrs for '0'..'9' (style 2)
    pub const COMBO_LOGO_SMALL: u32 = 0x0147_1E6C;
    pub const COMBO_LOGO_BIG: u32 = 0x0147_1F03;
    pub const COMBO_DIGIT_TABLE: u32 = 0x014A_97CC; // 11 ptrs: 0..9, %
    pub const SMALL_DIGITS_TABLE: u32 = 0x014A_9D30; // 13 ptrs: 0..9, '/', '-', '+'
    pub const DJ_LANE_BEAM_TABLE: u32 = 0x0143_ECF0; // 5 vertical lane hit beam frames (42x148)
    pub const STAGE_FX_TABLE: u32 = 0x0147_B03C; // 9 ptrs: [0..1] popup glow, [2..5] combo bars, [6..8] fever fans
    pub const DJ_BEAM_TABLE: u32 = 0x0147_B044; // 4 combo spotlight bars (STAGE_FX[2..5])
    pub const FEVER_FAN_TABLE: u32 = 0x0147_B054; // 3 starburst stage fan frames (STAGE_FX[6..8])
    pub const FEVER_BANNER_TABLE: u32 = 0x014D_93DC; // 7 animated FEVER! Tuney frames
    pub const BOSS_SIREN_FRAMES: [u32; 2] = [0x0166_8534, 0x0166_AEC1];
    pub const BOSS_WARNING_TEXT: u32 = 0x0166_C766;

    // Instructions Sprites
    pub const INSTR_HAND_TABLE: u32 = 0x0166_8524; // 4 ptrs: hand, arrow, TAP!, DRAG!
    pub const HP_DEMO_BAR_TABLE: u32 = 0x0168_368C; // 4 ptrs: frame, dead, worried, happy
    pub const STYLUS_ICON: u32 = 0x0166_6D84;
    pub const TAG_TAP: u32 = 0x0166_7501;
    pub const TAG_DRAG: u32 = 0x0166_78E7;
    pub const DRAG_ARROW_RED: u32 = 0x0166_725A;
    pub const INST_TITLE_BAR: u32 = 0x0168_8987;
    pub const HP_DEMO_FRAME: u32 = 0x0168_0918;
    pub const HP_TAG_OK: u32 = 0x0168_3330;

    // Drag Staff & Spiky Electric Drag Tuney
    pub const DRAG_STAFF_TABLE: u32 = 0x0145_7F84; // 4 ptrs: [0] curve top, [1] curve bot, [2] horiz bar, [3] vert bar
    pub const DRAG_ARROW_TABLE: u32 = 0x0145_908C; // 2 ptrs: [0] vert arrow, [1] horiz arrow
    pub const DRAG_SPIKY_TABLE: u32 = 0x0145_8B94; // 2 ptrs: spiky electric drag Tuney
    pub const DRAG_SPIKY_TUNEY: [u32; 2] = [0x0145_7F94, 0x0145_853C];
    pub const DRAG_ARCH_CURVE: u32 = 0x0145_7A04;
    pub const DRAG_ARCH_SEG: u32 = 0x0145_7F50;
    pub const DRAG_PURPLE_CLEF: u32 = 0x0145_8E14;
    pub const DRAG_STAFF_CURVE: u32 = 0x0145_7CAA;
    pub const DRAG_STAFF_SEG: u32 = 0x0145_7F69;
    pub const DRAG_TREBLE_CLEF: u32 = 0x0145_8B9C;

    // Early-tap Electrocuted Skull Death, Late-tap Squish, & Falling Miss
    pub const ELECTROCUTE_DEATH_TABLE: u32 = 0x0148_5D30; // 2 ptrs
    pub const ELECTROCUTE_DEATH: [u32; 2] = [0x0148_5354, 0x0148_5826];
    pub const LATE_SQUISH_BODY: u32 = 0x0148_6340;
    pub const LATE_SQUISH_MARK: u32 = 0x0148_A232;
    pub const MISS_SWEATDROP: [u32; 2] = [0x0149_0DE2, 0x0149_0E18];

    // Bonus Scratch Inflating Giant Light-Blue Tuney
    pub const SCRATCH_INFLATE_TABLE: u32 = 0x0123_8530; // 25 ptrs (5 stages x 5 wiggles)
    pub const SCRATCH_POP_TABLE: u32 = 0x0129_01CC; // 3 ptrs

    // Gameplay Notes: Sparkles, Yellow Flight Sets (45 = 5x9!), Big/Med/Small, Blue Splash, Miss/Fall
    pub const SPARKLE_TABLE: u32 = 0x0149_17F4; // 8 spinning cyan target swirl frames
    pub const GOLD_SPARKLE_TABLE: u32 = 0x0145_99B0; // 5 golden star trail frames
    pub const TUNEY_FLIGHT_TABLE: u32 = 0x0144_8794; // 45 frames = 5 angle groups x 9 frames!
    pub const BIG_TUNEY_TABLE: u32 = 0x0145_7998; // 27 frames: [0..9]=Big, [9..18]=Med, [18..27]=Small
    pub const BLUE_SPIN_TABLE: u32 = 0x0146_9FC8; // 5 unused orphan sprites
    pub const BLUE_BIG_TABLE: u32 = 0x0147_1E4C; // 8 frames: Big Tuney mid-hit splash + World Map climb
    pub const MISS_TUNEY_TABLE: u32 = 0x0148_A274; // 7 ptrs: 6 shocked squish frames + [6] sweatdrop
    pub const FALL_TUNEY_TABLE: u32 = 0x0149_0E58; // 14 ptrs: 12 falling frames (3 sizes x 4) + [12..13] tears

    // 3-Tier Hit Burst Animations (Good / Great / Perfect) & Bonus Burst
    pub const BURST_GOOD_TABLE: u32 = 0x0145_FFD0; // 5 cyan glow burst frames
    pub const BURST_GREAT_TABLE: u32 = 0x0146_9480; // 6 fiery red starburst frames
    pub const BURST_PERFECT_TABLE: u32 = 0x014A_5AAC; // 6 rainbow planetary starburst frames
    pub const BONUS_BURST_TABLE: u32 = 0x0128_E088; // 4 "BONUS!" burst frames

    // Scratch Disk & Crowd
    pub const SCRATCH_DISK_TABLE: u32 = 0x0169_AA0C; // 3 frames, 109x109 vinyl disk
    pub const CROWD_TABLE: u32 = 0x0148_52EC; // 26 ptrs for 8 dancing bottom Tuneys
    pub const CROWD_TUNEY_BACK: u32 = 0x0148_0A78;
    pub const CROWD_TUNEY_FRONT: u32 = 0x0148_0F59;
    pub const CROWD_TUNEY_CHEER: [u32; 2] = [0x0148_26B2, 0x0148_303B];
    pub const CROWD_TUNEY_CRY: [u32; 2] = [0x0148_3B27, 0x0148_402D];

    // Authentic Multi-Part Boss Sprite Tables & Attack Entities
    pub const BOSS_FLOWERCULA_TABLE: u32 = 0x0150_88E0; // 33 parts (Stage 3: Flowercula)
    pub const BOSS_KONGGA_TABLE: u32 = 0x0154_007C; // 27 parts (Stage 6: Kongga)
    pub const KONGGA_PROJ_TABLE: u32 = 0x0154_054C; // 3 frames (Kongga type=6 attack)
    pub const KONGGA_HIT_TABLE: u32 = 0x0154_07A4; // 4 frames (Kongga type=7 cleared)
    pub const BOSS_INVADER_HEADS_TABLE: u32 = 0x015B_0654; // 11 entries: 3 helmet states + 8 LEDs
    pub const BOSS_INVADER_PARTS_TABLE: u32 = 0x015B_0680; // 33 parts (Stage 9: Space Invader Mecha)
    pub const INVADER_MISSILE_TABLE: u32 = 0x015B_9AC8; // 21 ptrs: 20 growing missiles + [20] crosshair
    pub const INVADER_REFLECT_TABLE: u32 = 0x015B_9FCC; // 4 frames: reflected counter missile
    pub const BOSS_EXPLOSION_TABLE: u32 = 0x013C_0784; // 8 frames: explosion (Invader type=11 / 0x1e)
    pub const BOSS_DEFEAT_SMOKE_TABLE: u32 = 0x013C_6578; // 4 frames: boss defeat ground smoke (240x101)
    pub const BOSS_SHUTTER_PARTS_TABLE: u32 = 0x015E_7860; // 34 parts (Stage 10: Prince Shutter)
    pub const BOSS_SHUTTER_GAS_TABLE: u32 = 0x015E_AF60; // 6 swirling green gas clouds
    pub const SHUTTER_LASER_TABLE: u32 = 0x015F_0AEC; // 5 ptrs: laser impact & electric sparks
}

pub struct AssetBank {
    pxo: PxoFile,
    cache: HashMap<u32, Sprite>,
    pub level_bgs: Vec<u32>,
    pub tunnel_bgs: Vec<u32>,
    pub title_bg_tiles: Vec<u32>,
    pub puzzle_fills: Vec<u32>,
    pub puzzle_outlines: Vec<u32>,
    pub puzzle_falls: Vec<u32>,
    pub hp_bars_9: Vec<u32>,
    pub score_font_30: Vec<u32>,
    pub score_digits: [u32; 10],
    pub combo_digits: [u32; 11],
    pub small_digits_13: Vec<u32>,
    pub rank_big: Vec<u32>,
    pub rank_mini: Vec<u32>,
    pub result_labels: Vec<u32>,
    pub pause_hdrs: Vec<u32>,
    pub gameover_sprites: Vec<u32>,
    pub btn_bg_40: Vec<u32>,
    pub instr_hand: Vec<u32>,
    pub hp_demo_bars: Vec<u32>,
    pub settings_bars: Vec<u32>,
    pub juke_ctrls: Vec<u32>,
    pub about_sprites: Vec<u32>,
    pub intro_comic: Vec<u32>,
    pub intro_scene: Vec<u32>,
    pub intro_band: [Vec<u32>; 4],
    pub electric_burst: Vec<u32>,
    pub boss_comic_all: Vec<u32>,
    pub sparkle_frames: Vec<u32>,
    pub gold_sparkle_frames: Vec<u32>,
    /// 45 frames = 5 trajectory groups x 9 frames (`0x0144_8794`)
    pub tuney_flight_frames: Vec<u32>,
    /// 27 frames: [0..9]=Big, [9..18]=Med, [18..27]=Small (`0x0145_7998`)
    pub big_tuney_frames: Vec<u32>,
    pub blue_spin_frames: Vec<u32>,
    pub blue_big_frames: Vec<u32>,
    /// 7 ptrs: [0..6]=squish frames (3 sizes x 2), [6]=sweatdrop
    pub miss_tuney_frames: Vec<u32>,
    /// 14 ptrs: [0..12]=falling frames (3 sizes x 4), [12..14]=tears
    pub fall_tuney_frames: Vec<u32>,
    pub electrocute_frames: Vec<u32>,
    pub drag_staff_frames: Vec<u32>,
    pub drag_arrow_frames: Vec<u32>,
    pub drag_spiky_frames: Vec<u32>,
    pub burst_good_frames: Vec<u32>,
    pub burst_great_frames: Vec<u32>,
    pub burst_perfect_frames: Vec<u32>,
    pub dj_lane_beams: Vec<u32>,
    pub stage_fx_9: Vec<u32>,
    pub dj_beam_frames: Vec<u32>,
    pub fever_fan_frames: Vec<u32>,
    pub fever_banner_frames: Vec<u32>,
    pub scratch_frames: Vec<u32>,
    pub scratch_inflate_frames: Vec<u32>,
    pub scratch_pop_frames: Vec<u32>,
    pub bonus_burst_frames: Vec<u32>,
    pub crowd_26: Vec<u32>,
    pub world_map_5: Vec<u32>,
    pub world_map_walk: Vec<u32>,
    pub stage_scroll_tuneys: Vec<u32>,
    pub stage_scroll_land: Vec<u32>,
    pub boss_flowercula: Vec<u32>,
    pub boss_kongga: Vec<u32>,
    pub kongga_proj: Vec<u32>,
    pub kongga_hit: Vec<u32>,
    pub boss_invader_heads: Vec<u32>,
    pub boss_invader_parts: Vec<u32>,
    pub invader_missiles: Vec<u32>,
    pub invader_reflect: Vec<u32>,
    pub boss_explosions: Vec<u32>,
    pub boss_defeat_smoke: Vec<u32>,
    pub boss_shutter_parts: Vec<u32>,
    pub boss_shutter_gas: Vec<u32>,
    pub shutter_lasers: Vec<u32>,
}

impl AssetBank {
    pub fn new(pxo: PxoFile) -> Self {
        // Decode the proportional system font from the user's PXO once, so the
        // renderer's text calls can use the real glyph masks (no embedded assets).
        if let Some(family) = crate::renderer::font::FontFamily::from_pxo(&pxo) {
            crate::renderer::font::install(family);
        }

        let read_tbl = |base: u32, count: usize| -> Vec<u32> {
            (0..count)
                .filter_map(|i| pxo.read_ptr(base + (i as u32) * 4).ok())
                .collect()
        };

        let mut score_digits = [0u32; 10];
        for i in 0..10u32 {
            if let Ok(p) = pxo.read_ptr(addr::SCORE_DIGIT_TABLE + i * 4) {
                score_digits[i as usize] = p;
            }
        }
        let mut combo_digits = [0u32; 11];
        for i in 0..11u32 {
            if let Ok(p) = pxo.read_ptr(addr::COMBO_DIGIT_TABLE + i * 4) {
                combo_digits[i as usize] = p;
            }
        }

        Self {
            level_bgs: read_tbl(addr::LEVEL_BG_TABLE, addr::LEVEL_BG_COUNT),
            tunnel_bgs: read_tbl(addr::TUNNEL_BG_TABLE, addr::TUNNEL_BG_COUNT),
            title_bg_tiles: read_tbl(addr::TITLE_BG_TILES_TABLE, 3),
            puzzle_fills: read_tbl(addr::PUZZLE_FILL_TABLE, 2),
            puzzle_outlines: read_tbl(addr::PUZZLE_OUTLINE_TABLE, 2),
            puzzle_falls: read_tbl(addr::PUZZLE_FALL_TABLE, 4),
            hp_bars_9: read_tbl(addr::HP_BAR_9_TABLE, 9),
            score_font_30: read_tbl(addr::SCORE_FONT_TABLE, 30),
            score_digits,
            combo_digits,
            small_digits_13: read_tbl(addr::SMALL_DIGITS_TABLE, 13),
            rank_big: read_tbl(addr::RANK_BIG_TABLE, 7),
            rank_mini: read_tbl(addr::RANK_MINI_TABLE, 7),
            result_labels: read_tbl(addr::RESULT_LABELS_TABLE, 7),
            pause_hdrs: read_tbl(addr::PAUSE_HDR_TABLE, 2),
            gameover_sprites: read_tbl(addr::GAMEOVER_TABLE, 14),
            btn_bg_40: read_tbl(addr::BTN_BG_TABLE, 40),
            instr_hand: read_tbl(addr::INSTR_HAND_TABLE, 4),
            hp_demo_bars: read_tbl(addr::HP_DEMO_BAR_TABLE, 4),
            settings_bars: read_tbl(addr::SETTINGS_BARS_TABLE, 7),
            juke_ctrls: read_tbl(addr::JUKE_CTRL_TABLE, 4),
            about_sprites: read_tbl(addr::ABOUT_TABLE, 6),
            intro_comic: read_tbl(addr::INTRO_COMIC_TABLE, 9),
            intro_scene: read_tbl(addr::INTRO_SCENE_TABLE, 18),
            intro_band: addr::INTRO_BAND_TABLES.map(|t| read_tbl(t, 9)),
            electric_burst: read_tbl(addr::ELECTRIC_BURST_TABLE, 5),
            boss_comic_all: read_tbl(addr::BOSS_COMIC_MASTER_TABLE, 18),
            sparkle_frames: read_tbl(addr::SPARKLE_TABLE, 8),
            gold_sparkle_frames: read_tbl(addr::GOLD_SPARKLE_TABLE, 5),
            tuney_flight_frames: read_tbl(addr::TUNEY_FLIGHT_TABLE, 45),
            big_tuney_frames: read_tbl(addr::BIG_TUNEY_TABLE, 27),
            blue_spin_frames: read_tbl(addr::BLUE_SPIN_TABLE, 5),
            blue_big_frames: read_tbl(addr::BLUE_BIG_TABLE, 8),
            miss_tuney_frames: read_tbl(addr::MISS_TUNEY_TABLE, 7),
            fall_tuney_frames: read_tbl(addr::FALL_TUNEY_TABLE, 14),
            electrocute_frames: read_tbl(addr::ELECTROCUTE_DEATH_TABLE, 2),
            drag_staff_frames: read_tbl(addr::DRAG_STAFF_TABLE, 4),
            drag_arrow_frames: read_tbl(addr::DRAG_ARROW_TABLE, 2),
            drag_spiky_frames: read_tbl(addr::DRAG_SPIKY_TABLE, 2),
            burst_good_frames: read_tbl(addr::BURST_GOOD_TABLE, 5),
            burst_great_frames: read_tbl(addr::BURST_GREAT_TABLE, 6),
            burst_perfect_frames: read_tbl(addr::BURST_PERFECT_TABLE, 6),
            dj_lane_beams: read_tbl(addr::DJ_LANE_BEAM_TABLE, 5),
            stage_fx_9: read_tbl(addr::STAGE_FX_TABLE, 9),
            dj_beam_frames: read_tbl(addr::DJ_BEAM_TABLE, 4),
            fever_fan_frames: read_tbl(addr::FEVER_FAN_TABLE, 3),
            fever_banner_frames: read_tbl(addr::FEVER_BANNER_TABLE, 7),
            scratch_frames: read_tbl(addr::SCRATCH_DISK_TABLE, 3),
            scratch_inflate_frames: read_tbl(addr::SCRATCH_INFLATE_TABLE, 25),
            scratch_pop_frames: read_tbl(addr::SCRATCH_POP_TABLE, 3),
            bonus_burst_frames: read_tbl(addr::BONUS_BURST_TABLE, 4),
            crowd_26: read_tbl(addr::CROWD_TABLE, 26),
            world_map_5: read_tbl(addr::WORLD_MAP_TABLE, 5),
            world_map_walk: read_tbl(addr::WORLD_MAP_WALK_TABLE, 2),
            stage_scroll_tuneys: read_tbl(addr::STAGE_SCROLL_TUNEY_TABLE, 5),
            stage_scroll_land: read_tbl(addr::STAGE_SCROLL_LAND_TABLE, 5),
            boss_flowercula: read_tbl(addr::BOSS_FLOWERCULA_TABLE, 33),
            boss_kongga: read_tbl(addr::BOSS_KONGGA_TABLE, 27),
            kongga_proj: read_tbl(addr::KONGGA_PROJ_TABLE, 3),
            kongga_hit: read_tbl(addr::KONGGA_HIT_TABLE, 4),
            boss_invader_heads: read_tbl(addr::BOSS_INVADER_HEADS_TABLE, 11),
            boss_invader_parts: read_tbl(addr::BOSS_INVADER_PARTS_TABLE, 33),
            invader_missiles: read_tbl(addr::INVADER_MISSILE_TABLE, 21),
            invader_reflect: read_tbl(addr::INVADER_REFLECT_TABLE, 4),
            boss_explosions: read_tbl(addr::BOSS_EXPLOSION_TABLE, 8),
            boss_defeat_smoke: read_tbl(addr::BOSS_DEFEAT_SMOKE_TABLE, 4),
            boss_shutter_parts: read_tbl(addr::BOSS_SHUTTER_PARTS_TABLE, 34),
            boss_shutter_gas: read_tbl(addr::BOSS_SHUTTER_GAS_TABLE, 6),
            shutter_lasers: read_tbl(addr::SHUTTER_LASER_TABLE, 5),
            pxo,
            cache: HashMap::new(),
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
