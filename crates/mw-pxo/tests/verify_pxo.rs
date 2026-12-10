use mw_pxo::audio::{extract_midi, extract_wav, MidiTrack, WavSfx};
use mw_pxo::decompress::{decompress_pxo, is_compressed_pxo};
use mw_pxo::songs::load_song_table;
use mw_pxo::sprite::Sprite;
use mw_pxo::PxoFile;
use std::fs;
use std::path::{Path, PathBuf};

fn find_local_uncompressed_pxo() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MW_TEST_PXO") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let rel = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Music-World/Music World/PXO/uncompressed.pxo");
    rel.is_file().then_some(rel)
}

fn find_local_compressed_pxo() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MW_TEST_COMPRESSED_PXO") {
        let path = PathBuf::from(p);
        if path.is_file() {
            return Some(path);
        }
    }
    let rel = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../Music-World/Music World/PXO/MusicWorld.pxo");
    rel.is_file().then_some(rel)
}

#[test]
fn load_and_extract_assets_from_local_pxo() {
    let Some(pxo_path) = find_local_uncompressed_pxo() else {
        eprintln!("Skipping local PXO verification test (bring your own uncompressed.pxo)");
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("failed to load uncompressed.pxo");
    assert_eq!(pxo.header.ro_size, 0x0010_734C);
    assert_eq!(pxo.header.rw_base, 0x0100_1010);

    // Verify all 15 MIDIs
    for track in MidiTrack::ALL {
        let data = extract_midi(&pxo, track).unwrap_or_else(|e| panic!("{track:?}: {e}"));
        assert!(data.starts_with(b"MThd"));
        assert!(data.len() >= 600);
    }

    // Verify all 7 WAVs
    for sfx in WavSfx::ALL {
        let data = extract_wav(&pxo, sfx).unwrap_or_else(|e| panic!("{sfx:?}: {e}"));
        assert!(data.starts_with(b"RIFF"));
        assert_eq!(&data[8..12], b"WAVE");
    }

    // Verify 10-song duration table
    let songs = load_song_table(&pxo).expect("song table");
    assert_eq!(songs[0].duration_ms, 77_930);
    assert_eq!(songs[9].duration_ms, 82_970);

    // Verify sprite decoding on first pointer table at 0x0100e8cc (12 sprites)
    for i in 0..12u32 {
        let ptr = pxo.read_u32(0x0100_E8CC + i * 4).unwrap();
        let spr = Sprite::decode(&pxo, ptr).unwrap();
        assert!(spr.width > 0 && spr.height > 0);
        assert_eq!(
            spr.pixels.len(),
            (spr.width as usize) * (spr.height as usize)
        );
        assert!(!spr.palette_rgb.is_empty());
    }
}

#[test]
fn verify_compressed_pxo_decompresses_byte_for_byte() {
    let (Some(comp_path), Some(uncomp_path)) =
        (find_local_compressed_pxo(), find_local_uncompressed_pxo())
    else {
        eprintln!("Skipping local compressed PXO test (bring your own MusicWorld.pxo)");
        return;
    };
    let comp = fs::read(&comp_path).expect("read compressed MusicWorld.pxo");
    let expected = fs::read(&uncomp_path).expect("read uncompressed.pxo");

    assert!(is_compressed_pxo(&comp), "should detect compressed PXO4");
    assert!(
        !is_compressed_pxo(&expected),
        "uncompressed should not be flagged as compressed"
    );

    let decompressed = decompress_pxo(&comp).expect("decompress MusicWorld.pxo");
    assert_eq!(decompressed.len(), expected.len());
    assert_eq!(
        decompressed, expected,
        "decompressed MusicWorld.pxo must match uncompressed.pxo byte-for-byte"
    );

    // Verify PxoFile::open transparently handles raw compressed MusicWorld.pxo
    let pxo_comp = PxoFile::open(&comp_path).expect("open compressed MusicWorld.pxo");
    let pxo_uncomp = PxoFile::open(&uncomp_path).expect("open uncompressed.pxo");
    assert_eq!(pxo_comp.ro, pxo_uncomp.ro);
    assert_eq!(pxo_comp.rw, pxo_uncomp.rw);
}

#[test]
fn reference_build_needs_no_relocation() {
    let Some(pxo_path) = find_local_uncompressed_pxo() else {
        eprintln!("Skipping reference-build relocation test (bring your own uncompressed.pxo)");
        return;
    };
    let pxo = PxoFile::open(&pxo_path).expect("failed to load uncompressed.pxo");
    assert!(pxo.reloc.stats.reference_build);
    assert!(pxo.reloc.is_identity());
}

/// Another build of the game (another firmware revision or phone), e.g. the one shipped in
/// the `GS290AT V09d ESA` firmware. Point `MW_TEST_ALT_PXO` at its `MusicWorld.pxo`.
#[test]
fn alternate_build_is_located_by_content() {
    let Some(path) = std::env::var("MW_TEST_ALT_PXO")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.is_file())
    else {
        eprintln!("Skipping alternate-build test (set MW_TEST_ALT_PXO)");
        return;
    };
    let pxo = PxoFile::open(&path).expect("failed to load alternate build");
    let st = pxo.reloc.stats;
    eprintln!("alternate build: {st:?}");
    assert!(!st.reference_build);
    assert!(st.anchors_found * 2 > st.anchors_total);

    for track in MidiTrack::ALL {
        let data = extract_midi(&pxo, track).unwrap_or_else(|e| panic!("{track:?}: {e}"));
        assert!(data.starts_with(b"MThd"));
    }
    for sfx in WavSfx::ALL {
        let data = extract_wav(&pxo, sfx).unwrap_or_else(|e| panic!("{sfx:?}: {e}"));
        assert_eq!(&data[8..12], b"WAVE");
    }
    let songs = load_song_table(&pxo).expect("song table");
    assert!(songs
        .iter()
        .all(|s| (60_000..120_000).contains(&s.duration_ms)));
    // Title background tiles (`mw-core` `TITLE_BG_TILES_TABLE`): a pointer table the game uses.
    // (`0x0100_E8CC` above lies in a block that differs between regions and is never drawn.)
    for i in 0..3u32 {
        let ptr = pxo.read_ptr(0x0129_4248 + i * 4).unwrap();
        let spr = Sprite::decode(&pxo, ptr).unwrap();
        assert!(spr.width > 0 && spr.height > 0);
    }
}
