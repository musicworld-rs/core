use mw_pxo::audio::{extract_midi, extract_wav, MidiTrack, WavSfx};
use mw_pxo::decompress::{decompress_pxo, is_compressed_pxo};
use mw_pxo::songs::load_song_table;
use mw_pxo::sprite::Sprite;
use mw_pxo::PxoFile;
use std::fs;
use std::path::Path;

const DEV_PXO: &str =
    r"C:\Users\blade\Desktop\MusicWorldEXP\Music-World\Music World\PXO\uncompressed.pxo";
const DEV_COMPRESSED_PXO: &str =
    r"C:\Users\blade\Desktop\MusicWorldEXP\Music-World\Music World\PXO\MusicWorld.pxo";

#[test]
fn load_and_extract_assets_from_local_pxo() {
    if !Path::new(DEV_PXO).exists() {
        eprintln!("Skipping local PXO verification test (bring your own uncompressed.pxo)");
        return;
    }
    let pxo = PxoFile::open(DEV_PXO).expect("failed to load uncompressed.pxo");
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
    if !Path::new(DEV_COMPRESSED_PXO).exists() || !Path::new(DEV_PXO).exists() {
        eprintln!("Skipping local compressed PXO test (bring your own MusicWorld.pxo)");
        return;
    }
    let comp = fs::read(DEV_COMPRESSED_PXO).expect("read compressed MusicWorld.pxo");
    let expected = fs::read(DEV_PXO).expect("read uncompressed.pxo");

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
    let pxo_comp = PxoFile::open(DEV_COMPRESSED_PXO).expect("open compressed MusicWorld.pxo");
    let pxo_uncomp = PxoFile::open(DEV_PXO).expect("open uncompressed.pxo");
    assert_eq!(pxo_comp.ro, pxo_uncomp.ro);
    assert_eq!(pxo_comp.rw, pxo_uncomp.rw);
}
