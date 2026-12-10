//! `--firmware <folder>`: play from your own phone firmware package.
//!
//! Extracts `MusicWorld.pxo` and renders the game's music through the phone's own synth, caching
//! both in `savedata/firmware/` so later launches start immediately. Each stage prints PASS,
//! WARN or FAIL; a failed music stage falls back to the usual FLAC/SoundFont options.

use crate::audio_backend::recorded_wav_name;
use mw_firmware::{import, MusicProgress, Status};
use std::io::Write;
use std::path::{Path, PathBuf};

pub struct FirmwareAssets {
    pub pxo: PathBuf,
    pub music_dir: Option<PathBuf>,
    pub sf2: Option<PathBuf>,
}

const CACHE: &str = "savedata/firmware";

fn print_stage(s: &mw_firmware::Stage) {
    println!("  [{}] {}: {}", s.status.symbol(), s.name, s.detail);
}

pub fn prepare(dir: &Path, want_sf2: bool, want_music: bool) -> Result<FirmwareAssets, String> {
    println!("Importing firmware from {}", dir.display());
    let mut files = Vec::new();
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries.flatten() {
        let p = e.path();
        if p.is_file() {
            let bytes = std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display()))?;
            files.push((e.file_name().to_string_lossy().into_owned(), bytes));
        }
    }
    let refs: Vec<(&str, &[u8])> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut imp = import(&refs);
    drop(refs);
    drop(files);
    imp.stages.iter().for_each(print_stage);

    let cache = PathBuf::from(CACHE);
    std::fs::create_dir_all(&cache).map_err(|e| format!("{CACHE}: {e}"))?;
    let write_report = |imp: &mw_firmware::Import| {
        let _ = std::fs::write(cache.join("report.txt"), imp.report());
    };
    if !imp.game_ready() {
        write_report(&imp);
        return Err(format!(
            "the game could not be imported. Report written to {CACHE}/report.txt"
        ));
    }
    let pxo = cache.join("MusicWorld.pxo");
    std::fs::write(&pxo, imp.pxo.as_ref().unwrap())
        .map_err(|e| format!("{}: {e}", pxo.display()))?;

    let key = format!(
        "{:016x}-{:016x}",
        imp.code_hash.unwrap_or(0),
        imp.game_hash.unwrap_or(0)
    );
    let phone = cache.join("phone");
    let sf2_path = cache.join("Phone synth bank.sf2");
    let cached = |what: &str| {
        std::fs::read_to_string(cache.join(format!("{what}.key")))
            .ok()
            .as_deref()
            == Some(key.as_str())
    };
    let music_cached = want_music
        && cached("music")
        && mw_pxo::audio::MidiTrack::ALL
            .iter()
            .all(|&t| phone.join(recorded_wav_name(t)).is_file());
    let sf2_cached = want_sf2 && cached("soundfont") && sf2_path.is_file();

    let mut music_dir = None;
    let mut sf2 = None;
    if music_cached {
        println!("  [PASS] Phone-exact music: using cached renders");
        music_dir = Some(phone.clone());
    }
    if sf2_cached {
        println!("  [PASS] Build SoundFont: using cached SoundFont");
        sf2 = Some(sf2_path.clone());
    }
    if (want_music && !music_cached) || (want_sf2 && !sf2_cached) {
        if let Some(engine) = imp.load_engine() {
            print_stage(imp.stages.last().unwrap());
            if want_music && !music_cached {
                println!("  Rendering the game's music through the phone's synth (a few minutes, once)...");
                let tracks = imp.render_music(&engine, &mut |p| {
                    if let MusicProgress::Track { index, count, secs } = p {
                        print!("\r    track {}/{count}  {secs:5.0} s ", index + 1);
                        let _ = std::io::stdout().flush();
                    }
                });
                println!();
                print_stage(imp.stages.last().unwrap());
                if let Some(tracks) = tracks {
                    std::fs::create_dir_all(&phone)
                        .map_err(|e| format!("{}: {e}", phone.display()))?;
                    for (t, pcm) in &tracks {
                        let p = phone.join(recorded_wav_name(*t));
                        std::fs::write(&p, mw_jbs::wav(pcm, 2))
                            .map_err(|e| format!("{}: {e}", p.display()))?;
                    }
                    let _ = std::fs::write(cache.join("music.key"), &key);
                    music_dir = Some(phone.clone());
                }
            }
            if want_sf2 && !sf2_cached {
                println!(
                    "  Building a SoundFont of the phone's instruments (about 4 minutes, once)..."
                );
                let built = imp.build_soundfont(&engine, &mut |p| {
                    if let MusicProgress::SoundFont { done, total } = p {
                        print!("\r    {done:5.0} / {total:.0} s ");
                        let _ = std::io::stdout().flush();
                    }
                });
                println!();
                print_stage(imp.stages.last().unwrap());
                if let Some(bytes) = built {
                    std::fs::write(&sf2_path, bytes)
                        .map_err(|e| format!("{}: {e}", sf2_path.display()))?;
                    let _ = std::fs::write(cache.join("soundfont.key"), &key);
                    sf2 = Some(sf2_path.clone());
                }
            }
        } else {
            print_stage(imp.stages.last().unwrap());
        }
    }
    write_report(&imp);
    let failed = imp.stages.iter().any(|s| s.status == Status::Fail);
    println!(
        "Firmware import done{}. Report for GitHub issues: {CACHE}/report.txt",
        if failed { " (some stages failed)" } else { "" }
    );
    Ok(FirmwareAssets {
        pxo,
        music_dir,
        sf2,
    })
}
