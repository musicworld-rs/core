//! Asset-guarded: point `MW_TEST_FIRMWARE_DIR` at a folder holding your own firmware package
//! (e.g. `MPEH.fls` and the CUST `*.dfat`). Skipped when unset, so CI needs no firmware.

use mw_firmware::{import, Status};

#[test]
fn imports_local_firmware_package() {
    let Some(dir) = std::env::var("MW_TEST_FIRMWARE_DIR").ok() else {
        eprintln!("Skipping firmware import test (set MW_TEST_FIRMWARE_DIR)");
        return;
    };
    let mut files = Vec::new();
    for e in std::fs::read_dir(&dir).expect("firmware dir").flatten() {
        if e.path().is_file() {
            files.push((
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            ));
        }
    }
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let imp = import(&refs);
    eprintln!("{}", imp.report());
    assert!(imp.game_ready(), "game not ready");
    assert!(imp.stages.iter().all(|s| s.status != Status::Fail));
    assert!(!imp.code.is_empty(), "code regions for the synth");
}

/// Also asset-guarded, and slow (minutes): set `MW_TEST_MUSIC_OUT` to a folder to render the 15
/// game tracks through the phone's synth into it as WAV files.
#[test]
fn renders_phone_exact_music() {
    let (Some(dir), Some(out)) = (
        std::env::var("MW_TEST_FIRMWARE_DIR").ok(),
        std::env::var("MW_TEST_MUSIC_OUT").ok(),
    ) else {
        eprintln!("Skipping music render test (set MW_TEST_FIRMWARE_DIR and MW_TEST_MUSIC_OUT)");
        return;
    };
    let mut files = Vec::new();
    for e in std::fs::read_dir(&dir).expect("firmware dir").flatten() {
        if e.path().is_file() {
            files.push((
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap(),
            ));
        }
    }
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut imp = import(&refs);
    let engine = imp.load_engine().expect("engine");
    let tracks = imp.render_music(&engine, &mut |_| {}).expect("music");
    eprintln!("{}", imp.report());
    std::fs::create_dir_all(&out).unwrap();
    for (t, pcm) in &tracks {
        std::fs::write(format!("{out}/{t:?}.wav"), mw_jbs::wav(pcm, 2)).unwrap();
    }
    assert_eq!(tracks.len(), 15);
}
