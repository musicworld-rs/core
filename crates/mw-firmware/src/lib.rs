//! Extract *Music World* from your own LG phone firmware package.
//!
//! Give [`import`] the files of a firmware package (for the GS290: `MPEH.fls` and the CUST
//! `*.dfat` disk image; other files are ignored). Files are recognised by content, not name. The
//! import runs in stages, each passing, warning or failing on its own, so a firmware whose game
//! extracts fine but whose synth isn't recognised still gives a playable game.
//!
//! Privacy: a dump taken from someone's own phone may hold their personal files on the same
//! disk. Only `/LGAPP/Pxo/` and the firmware's version strings are ever read, and the report
//! holds only model, version strings, stage results and hashes.

pub mod fat;
pub mod fls;

use mw_pxo::audio::{extract_midi, extract_wav, MidiTrack, WavSfx};
use mw_pxo::songs::{load_chart, load_song_table, Difficulty};
use mw_pxo::PxoFile;
use std::fmt::Write as _;

/// Model families confirmed to work (see `docs/COMPATIBILITY.md`). A firmware model string
/// matches if it starts with one of these (`GS290AT` → `GS290`).
pub const SUPPORTED_MODELS: &[&str] = &["GS290"];

/// Where the game lives on the CUST disk.
pub const PXO_DIR: &str = "/LGAPP/Pxo";
pub const PXO_NAME: &str = "MusicWorld.pxo";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Pass,
    Warn,
    Fail,
    Skipped,
}

impl Status {
    pub fn symbol(self) -> &'static str {
        match self {
            Status::Pass => "PASS",
            Status::Warn => "WARN",
            Status::Fail => "FAIL",
            Status::Skipped => "SKIP",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Stage {
    pub name: &'static str,
    pub status: Status,
    pub detail: String,
}

/// Identity of the firmware, from its build banner and CUST version string.
#[derive(Debug, Clone, Default)]
pub struct FirmwareInfo {
    /// e.g. `GS290AT`
    pub model: Option<String>,
    /// Code image version, e.g. `V09d`
    pub version: Option<String>,
    /// e.g. `ESA-XXX`
    pub region: Option<String>,
    /// e.g. `FEB-07-2010`
    pub build_date: Option<String>,
    /// CUST disk version string, e.g. `GS290AT-00-V10c-AME-XXX-AUG-09-2010`
    pub cust_version: Option<String>,
    /// Baseband vendor named in the banner, e.g. `INFINEON`
    pub vendor: Option<String>,
}

impl FirmwareInfo {
    pub fn supported(&self) -> bool {
        self.model
            .as_deref()
            .is_some_and(|m| SUPPORTED_MODELS.iter().any(|s| m.starts_with(s)))
    }
}

/// Result of an import.
#[derive(Debug, Default)]
pub struct Import {
    pub firmware: FirmwareInfo,
    pub stages: Vec<Stage>,
    /// The extracted game, as stored on the phone (compressed `MusicWorld.pxo`).
    pub pxo: Option<Vec<u8>>,
    /// Code regions of `MPEH.fls`, for the phone-synth stages.
    pub code: Vec<fls::Region>,
    /// FNV-1a 64 hashes identifying the code image and the game build, for reports.
    pub code_hash: Option<u64>,
    pub game_hash: Option<u64>,
}

impl Import {
    /// True if the game was extracted and validated (it can be played).
    pub fn game_ready(&self) -> bool {
        self.pxo.is_some()
            && self
                .stages
                .iter()
                .any(|s| s.name == STAGE_VALIDATE && s.status == Status::Pass)
    }

    pub fn push(&mut self, name: &'static str, status: Status, detail: impl Into<String>) {
        self.stages.push(Stage {
            name,
            status,
            detail: detail.into(),
        });
    }

    /// Plain-text report for a GitHub issue: no game or firmware data, no personal data.
    pub fn report(&self) -> String {
        let f = &self.firmware;
        let o = |v: &Option<String>| v.clone().unwrap_or_else(|| "unknown".into());
        let mut s = String::new();
        writeln!(s, "### Music World firmware import").unwrap();
        writeln!(
            s,
            "- Model: {} ({})",
            o(&f.model),
            if f.supported() {
                "supported"
            } else {
                "untested"
            }
        )
        .unwrap();
        writeln!(
            s,
            "- Code version: {} · region {} · built {}",
            o(&f.version),
            o(&f.region),
            o(&f.build_date)
        )
        .unwrap();
        writeln!(s, "- CUST version: {}", o(&f.cust_version)).unwrap();
        writeln!(s, "- Baseband: {}", o(&f.vendor)).unwrap();
        if let Some(h) = self.code_hash {
            writeln!(s, "- Code image hash: {h:016x}").unwrap();
        }
        if let Some(h) = self.game_hash {
            writeln!(s, "- Game build hash: {h:016x}").unwrap();
        }
        writeln!(s, "- Importer: mw-firmware {}", env!("CARGO_PKG_VERSION")).unwrap();
        writeln!(s).unwrap();
        for st in &self.stages {
            writeln!(s, "- [{}] {}: {}", st.status.symbol(), st.name, st.detail).unwrap();
        }
        s
    }
}

pub const STAGE_READ: &str = "Read firmware";
pub const STAGE_MODEL: &str = "Model check";
pub const STAGE_EXTRACT: &str = "Extract game";
pub const STAGE_VALIDATE: &str = "Validate game data";
pub const STAGE_SYNTH: &str = "Find phone synth";
pub const STAGE_MUSIC: &str = "Phone-exact music";
pub const STAGE_SOUNDFONT: &str = "Build SoundFont";

/// Progress of the music stages.
#[derive(Debug, Clone, Copy)]
pub enum MusicProgress {
    /// Rendering track `index` of `count`, `secs` seconds into it.
    Track {
        index: usize,
        count: usize,
        secs: f64,
    },
    /// Building the SoundFont: seconds rendered of the total, then cutting samples.
    SoundFont {
        done: f64,
        total: f64,
    },
    SoundFontWriting,
}

impl Import {
    /// Stage: load the phone's synth engine from the code image. Non-fatal on failure.
    pub fn load_engine(&mut self) -> Option<mw_jbs::Engine> {
        if self.code.is_empty() {
            self.push(
                STAGE_SYNTH,
                Status::Skipped,
                "no code image (MPEH.fls) given",
            );
            return None;
        }
        let regions: Vec<(u32, &[u8])> = self
            .code
            .iter()
            .map(|r| (r.load_addr, r.data.as_slice()))
            .collect();
        match mw_jbs::Engine::load(&regions) {
            Ok(e) => {
                self.push(
                    STAGE_SYNTH,
                    Status::Pass,
                    format!("known engine ({:016x})", e.hash),
                );
                Some(e)
            }
            Err(err) => {
                self.push(
                    STAGE_SYNTH,
                    Status::Fail,
                    format!("{err}. Music falls back to FLAC or a SoundFont"),
                );
                None
            }
        }
    }

    /// Stage: render all 15 game MIDIs through the phone's synth (interleaved stereo 16-bit,
    /// 44.1 kHz). Non-fatal on failure.
    pub fn render_music(
        &mut self,
        engine: &mw_jbs::Engine,
        progress: &mut dyn FnMut(MusicProgress),
    ) -> Option<Vec<(MidiTrack, Vec<i16>)>> {
        let pxo = match self.pxo.as_deref().map(PxoFile::from_bytes) {
            Some(Ok(p)) => p,
            _ => {
                self.push(STAGE_MUSIC, Status::Skipped, "no game");
                return None;
            }
        };
        let count = MidiTrack::ALL.len();
        let mut out = Vec::with_capacity(count);
        let mut total = 0.0;
        for (index, &track) in MidiTrack::ALL.iter().enumerate() {
            let midi = match extract_midi(&pxo, track) {
                Ok(m) => m,
                Err(e) => {
                    self.push(STAGE_MUSIC, Status::Fail, format!("{track:?}: {e}"));
                    return None;
                }
            };
            progress(MusicProgress::Track {
                index,
                count,
                secs: 0.0,
            });
            let res = engine.render_midi(midi, 90.0, 300, &mut |p| {
                if let mw_jbs::Progress::Rendered { done, .. } = p {
                    progress(MusicProgress::Track {
                        index,
                        count,
                        secs: done,
                    });
                }
            });
            match res {
                Ok(pcm) => {
                    total += pcm.len() as f64 / (2.0 * 44100.0);
                    out.push((track, pcm));
                }
                Err(e) => {
                    self.push(STAGE_MUSIC, Status::Fail, format!("{track:?}: {e}"));
                    return None;
                }
            }
        }
        self.push(
            STAGE_MUSIC,
            Status::Pass,
            format!("{count} tracks, {:.0} s of audio", total),
        );
        Some(out)
    }

    /// Stage: build a SoundFont of the phone's instrument bank (for players that can't run the
    /// synth). Takes a few minutes. Non-fatal on failure.
    pub fn build_soundfont(
        &mut self,
        engine: &mw_jbs::Engine,
        progress: &mut dyn FnMut(MusicProgress),
    ) -> Option<Vec<u8>> {
        let res = engine.build_soundfont(&mut |p| match p {
            mw_jbs::Progress::Rendered { done, total } => {
                progress(MusicProgress::SoundFont { done, total })
            }
            mw_jbs::Progress::Building => progress(MusicProgress::SoundFontWriting),
        });
        match res {
            Ok((sf2, st)) => {
                self.push(
                    STAGE_SOUNDFONT,
                    Status::Pass,
                    format!(
                        "{} samples, {} looped ({:.1} MB)",
                        st.samples,
                        st.loops,
                        sf2.len() as f64 / 1e6
                    ),
                );
                Some(sf2)
            }
            Err(e) => {
                self.push(STAGE_SOUNDFONT, Status::Fail, e);
                None
            }
        }
    }
}

fn find(hay: &[u8], pat: &[u8], from: usize) -> Option<usize> {
    if pat.is_empty() || hay.len() < pat.len() {
        return None;
    }
    let first = pat[0];
    let mut i = from;
    while i + pat.len() <= hay.len() {
        let rel = hay[i..hay.len() - pat.len() + 1]
            .iter()
            .position(|&b| b == first)?;
        i += rel;
        if &hay[i..i + pat.len()] == pat {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn fnv64(parts: &[&[u8]]) -> u64 {
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for p in parts {
        for &b in *p {
            h ^= b as u64;
            h = h.wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    h
}

/// Parse the code image's build banner: printable tokens ending in the vendor name,
/// e.g. `1.0 V09d GS290AT ESA-XXX FEB-07-2010 INFINEON`.
pub fn parse_banner(raw: &[u8]) -> Option<FirmwareInfo> {
    let looks_date = |t: &str| t.len() == 11 && t.matches('-').count() == 2;
    for vendor in ["INFINEON"] {
        let mut from = 0;
        while let Some(p) = find(raw, vendor.as_bytes(), from) {
            from = p + 1;
            let start = p.saturating_sub(96);
            let toks: Vec<String> = raw[start..p]
                .split(|&b| !(0x21..0x7F).contains(&b))
                .filter(|t| !t.is_empty())
                .map(|t| String::from_utf8_lossy(t).into_owned())
                .collect();
            if toks.len() < 4 {
                continue;
            }
            let n = toks.len();
            let (ver, model, region, date) =
                (&toks[n - 4], &toks[n - 3], &toks[n - 2], &toks[n - 1]);
            let model_ok = model.len() >= 4
                && model.chars().all(|c| c.is_ascii_alphanumeric())
                && model
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphabetic())
                && model.chars().any(|c| c.is_ascii_digit());
            if looks_date(date) && model_ok && ver.starts_with('V') {
                return Some(FirmwareInfo {
                    model: Some(model.clone()),
                    version: Some(ver.clone()),
                    region: Some(region.clone()),
                    build_date: Some(date.clone()),
                    vendor: Some(vendor.to_string()),
                    cust_version: None,
                });
            }
        }
    }
    None
}

/// `SW_VERSION="..."` from the CUST disk image.
pub fn parse_cust_version(raw: &[u8]) -> Option<String> {
    let key = b"SW_VERSION=\"";
    let p = find(raw, key, 0)? + key.len();
    let end = raw[p..].iter().take(80).position(|&b| b == b'"')?;
    let v = String::from_utf8_lossy(&raw[p..p + end]).into_owned();
    v.chars().all(|c| (' '..='~').contains(&c)).then_some(v)
}

/// Check that a game build has everything the game needs. Returns a one-line summary.
pub fn validate_game(pxo: &PxoFile) -> Result<String, String> {
    let midis = MidiTrack::ALL
        .iter()
        .filter(|&&t| extract_midi(pxo, t).is_ok())
        .count();
    let wavs = WavSfx::ALL
        .iter()
        .filter(|&&t| extract_wav(pxo, t).is_ok())
        .count();
    let songs = load_song_table(pxo).map_err(|e| format!("song table: {e}"))?;
    let durations_ok = songs
        .iter()
        .all(|s| (30_000..300_000).contains(&s.duration_ms));
    let mut charts = 0;
    for d in [Difficulty::Easy, Difficulty::Normal, Difficulty::Hard] {
        for s in songs {
            if load_chart(pxo, s, d, 0).is_ok_and(|c| !c.events.is_empty()) {
                charts += 1;
            }
        }
    }
    let st = pxo.reloc.stats;
    let build = if st.reference_build {
        "reference build".to_string()
    } else {
        format!(
            "located by content ({}/{} fingerprints, {} blocks)",
            st.anchors_found, st.anchors_total, st.blocks
        )
    };
    let summary = format!("{midis}/15 MIDIs, {wavs}/7 sounds, {charts}/30 charts; {build}");
    if midis == 15 && wavs == 7 && charts == 30 && durations_ok {
        Ok(summary)
    } else {
        Err(summary)
    }
}

/// Run the game stages over a firmware package. `files` are `(file name, contents)`.
pub fn import(files: &[(&str, &[u8])]) -> Import {
    let mut out = Import::default();
    let mut code_raw: Option<&[u8]> = None;
    let mut disks: Vec<Vec<u8>> = Vec::new();
    let mut direct_pxo: Option<&[u8]> = None;
    let mut cust_version = None;

    for &(_, raw) in files {
        if raw.len() >= 4 && (&raw[..4] == b"PXO4" || mw_pxo::decompress::is_compressed_pxo(raw)) {
            direct_pxo.get_or_insert(raw);
        } else if fls::is_fls(raw) {
            let regions = fls::regions(raw);
            let mut is_disk = false;
            for r in &regions {
                if fat::Fat::find(&r.data).is_some() {
                    is_disk = true;
                    cust_version = cust_version.or_else(|| parse_cust_version(&r.data));
                    disks.push(r.data.clone());
                }
            }
            // The code image is the largest non-disk container with load addresses
            // (packages also hold small loader and EEPROM containers).
            let code: Vec<fls::Region> = regions.into_iter().filter(|r| r.load_addr != 0).collect();
            let size: usize = code.iter().map(|r| r.data.len()).sum();
            let best: usize = out.code.iter().map(|r| r.data.len()).sum();
            if !is_disk && size > best {
                code_raw = Some(raw);
                out.code = code;
            }
        } else if fat::Fat::find(raw).is_some() {
            cust_version = cust_version.or_else(|| parse_cust_version(raw));
            disks.push(raw.to_vec());
        }
    }

    // 1. Read firmware
    let info = code_raw.and_then(parse_banner);
    match (&info, code_raw) {
        (Some(i), _) => out.push(
            STAGE_READ,
            Status::Pass,
            format!(
                "{} {} {}, built {}",
                i.model.as_deref().unwrap_or("?"),
                i.version.as_deref().unwrap_or("?"),
                i.region.as_deref().unwrap_or("?"),
                i.build_date.as_deref().unwrap_or("?")
            ),
        ),
        (None, Some(_)) => out.push(
            STAGE_READ,
            Status::Warn,
            "code image found, but no build banner",
        ),
        (None, None) if direct_pxo.is_some() => {
            out.push(STAGE_READ, Status::Skipped, "game file given directly")
        }
        (None, None) => out.push(STAGE_READ, Status::Warn, "no MPEH.fls code image found"),
    }
    out.firmware = info.unwrap_or_default();
    out.firmware.cust_version = cust_version;
    if code_raw.is_some() {
        let parts: Vec<&[u8]> = out.code.iter().map(|r| r.data.as_slice()).collect();
        out.code_hash = Some(fnv64(&parts));
    }

    // 2. Model check
    match out.firmware.model.clone() {
        Some(m) if out.firmware.supported() => {
            out.push(STAGE_MODEL, Status::Pass, format!("{m}: supported"))
        }
        Some(m) => out.push(
            STAGE_MODEL,
            Status::Warn,
            format!("{m}: untested model. Continuing; please report the results on GitHub"),
        ),
        None => out.push(STAGE_MODEL, Status::Warn, "model unknown. Continuing"),
    }

    // 3. Extract game
    let mut pxo_raw: Option<Vec<u8>> = direct_pxo.map(|p| p.to_vec());
    if pxo_raw.is_some() {
        out.push(STAGE_EXTRACT, Status::Pass, "game file given directly");
    } else if disks.is_empty() {
        out.push(
            STAGE_EXTRACT,
            Status::Fail,
            "no CUST disk image found (the *.dfat file)",
        );
    } else {
        for d in &disks {
            let Some(fs) = fat::Fat::find(d) else {
                continue;
            };
            let Some(dir) = fs.list(PXO_DIR) else {
                continue;
            };
            if let Some(e) = dir
                .iter()
                .find(|e| !e.is_dir && e.name.eq_ignore_ascii_case(PXO_NAME))
            {
                pxo_raw = Some(fs.read(e.cluster, Some(e.size as usize)));
                break;
            }
        }
        match &pxo_raw {
            Some(p) => out.push(
                STAGE_EXTRACT,
                Status::Pass,
                format!("{PXO_DIR}/{PXO_NAME} ({} bytes)", p.len()),
            ),
            None => out.push(
                STAGE_EXTRACT,
                Status::Fail,
                format!("{PXO_DIR}/{PXO_NAME} not found on the disk image"),
            ),
        }
    }

    // 4. Validate game data
    let Some(raw) = pxo_raw else {
        out.push(STAGE_VALIDATE, Status::Skipped, "no game to check");
        return out;
    };
    match PxoFile::from_bytes(&raw) {
        Err(e) => out.push(
            STAGE_VALIDATE,
            Status::Fail,
            format!("not a valid game file: {e}"),
        ),
        Ok(pxo) => {
            out.game_hash = Some(mw_pxo::reloc::image_hash(&pxo.ro, &pxo.rw));
            match validate_game(&pxo) {
                Ok(s) if pxo.reloc.stats.reference_build => {
                    out.push(STAGE_VALIDATE, Status::Pass, s)
                }
                Ok(s) => out.push(STAGE_VALIDATE, Status::Pass, format!("{s} (experimental)")),
                Err(s) => out.push(STAGE_VALIDATE, Status::Fail, s),
            }
            out.pxo = Some(raw);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn banner_is_parsed() {
        let raw = b"\x00\x02XX\x001.0\x00V09d\x00GS290AT\x00ESA-XXX\x00FEB-07-2010\x00INFINEON\x00";
        let i = parse_banner(raw).unwrap();
        assert_eq!(i.model.as_deref(), Some("GS290AT"));
        assert_eq!(i.version.as_deref(), Some("V09d"));
        assert_eq!(i.region.as_deref(), Some("ESA-XXX"));
        assert_eq!(i.build_date.as_deref(), Some("FEB-07-2010"));
        assert!(i.supported());
    }

    #[test]
    fn cust_version_is_parsed() {
        let raw = b"junk SW_VERSION=\"GS290AT-00-V10c-AME-XXX-AUG-09-2010\" more";
        assert_eq!(
            parse_cust_version(raw).as_deref(),
            Some("GS290AT-00-V10c-AME-XXX-AUG-09-2010")
        );
    }

    #[test]
    fn other_models_are_untested() {
        let i = FirmwareInfo {
            model: Some("GM360i".into()),
            ..Default::default()
        };
        assert!(!i.supported());
    }

    #[test]
    fn empty_input_fails_cleanly() {
        let imp = import(&[]);
        assert!(!imp.game_ready());
        assert!(imp
            .stages
            .iter()
            .any(|s| s.name == STAGE_EXTRACT && s.status == Status::Fail));
    }
}
