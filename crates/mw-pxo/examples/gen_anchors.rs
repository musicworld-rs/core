//! Regenerate `crates/mw-pxo/src/anchors.rs` from the reference build.
//!
//! ```text
//! cargo run -p mw-pxo --example gen_anchors -- path/to/uncompressed.pxo
//! ```
//!
//! The output holds only 64-bit hashes and addresses, no game data. Fingerprints are taken at
//! every address constant used in `mw-pxo` and `mw-core` (found by scanning their sources), at
//! every embedded MIDI/WAV, and on a 4 KB grid. Each one is unique within the reference build.

use mw_pxo::reloc::{image_hash, ptr_hash, raw_hash, KIND_PTR, KIND_RAW, WIN};
use mw_pxo::PxoFile;
use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::path::Path;

const GRID: u32 = 4096;
const MAX_SKIP: u32 = 256;

fn source_constants(dir: &Path, out: &mut BTreeSet<u32>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            source_constants(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") && !p.ends_with("anchors.rs") {
            let text = std::fs::read_to_string(&p).unwrap();
            for line in text.lines() {
                let code = line.split("//").next().unwrap_or("");
                let b = code.as_bytes();
                let mut i = 0;
                while i + 2 < b.len() {
                    if b[i] == b'0' && b[i + 1] == b'x' {
                        let mut j = i + 2;
                        let mut v: u64 = 0;
                        while j < b.len() && (b[j].is_ascii_hexdigit() || b[j] == b'_') {
                            if b[j] != b'_' {
                                v = v * 16 + (b[j] as char).to_digit(16).unwrap() as u64;
                            }
                            j += 1;
                        }
                        if j - i >= 7 && v <= u32::MAX as u64 {
                            out.insert(v as u32);
                        }
                        i = j;
                    } else {
                        i += 1;
                    }
                }
            }
        }
    }
}

fn find_all(hay: &[u8], pat: &[u8]) -> Vec<u32> {
    hay.windows(pat.len())
        .enumerate()
        .filter(|(_, w)| *w == pat)
        .map(|(i, _)| i as u32)
        .collect()
}

fn main() {
    let path = std::env::args()
        .nth(1)
        .expect("usage: gen_anchors <uncompressed.pxo>");
    let pxo = PxoFile::open(&path).expect("load reference build");
    let (ro, rw) = (&pxo.ro, &pxo.rw);
    let rw_base = pxo.header.rw_base;
    let ptr_hi = pxo.header.zi_end;
    let ro_end = ro.len() as u32;
    let rw_end = rw_base + rw.len() as u32;
    // (segment bytes, segment base) for an address
    let seg = |va: u32| -> Option<(&[u8], u32)> {
        if va < ro_end {
            Some((ro, 0))
        } else if (rw_base..rw_end).contains(&va) {
            Some((rw, rw_base))
        } else {
            None
        }
    };

    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut cand = BTreeSet::new();
    for c in ["mw-pxo/src", "mw-core/src"] {
        source_constants(&crates.join(c), &mut cand);
    }
    cand.retain(|&v| seg(v).is_some());
    let n_consts = cand.len();
    for m in find_all(ro, b"MThd")
        .into_iter()
        .chain(find_all(ro, b"RIFF"))
    {
        cand.insert(m);
    }
    for o in (0..ro_end).step_by(GRID as usize) {
        cand.insert(o);
    }
    for o in (0..rw.len() as u32).step_by(GRID as usize) {
        cand.insert(rw_base + o);
    }

    // Candidate windows per item, then count every candidate hash over the whole build.
    let mut raw_cands: Vec<(u32, Vec<(u32, u64)>)> = Vec::new();
    let mut ptr_cands: Vec<(u32, u64)> = Vec::new();
    let mut want_raw: HashMap<u64, u32> = HashMap::new();
    let mut want_ptr: HashMap<u64, u32> = HashMap::new();
    for &va in &cand {
        let (s, base) = seg(va).unwrap();
        let off = (va - base) as usize;
        let mut ws = Vec::new();
        for k in 0..MAX_SKIP {
            let o = off + k as usize;
            if o + WIN > s.len() {
                break;
            }
            let w = &s[o..o + WIN];
            let mut seen = [false; 256];
            w.iter().for_each(|&b| seen[b as usize] = true);
            if seen.iter().filter(|&&x| x).count() >= 8 {
                let h = raw_hash(w);
                ws.push((k, h));
                want_raw.insert(h, 0);
            }
        }
        raw_cands.push((va, ws));
        if base == rw_base && va % 4 == 0 {
            if let Some(h) = ptr_hash(s, off, rw_base, ptr_hi) {
                ptr_cands.push((va, h));
                want_ptr.insert(h, 0);
            }
        }
    }
    for s in [&ro[..], &rw[..]] {
        for o in 0..s.len().saturating_sub(WIN - 1) {
            if let Some(n) = want_raw.get_mut(&raw_hash(&s[o..o + WIN])) {
                *n += 1;
            }
        }
    }
    for o in (0..rw.len().saturating_sub(32)).step_by(4) {
        if let Some(h) = ptr_hash(rw, o, rw_base, ptr_hi) {
            if let Some(n) = want_ptr.get_mut(&h) {
                *n += 1;
            }
        }
    }

    let mut anchors: Vec<(u32, u32, u8, u64)> = Vec::new();
    let mut used = BTreeSet::new();
    for (va, ws) in &raw_cands {
        if let Some(&(k, h)) = ws.iter().find(|(_, h)| want_raw[h] == 1) {
            if used.insert((KIND_RAW, h)) {
                anchors.push((*va, k, KIND_RAW, h));
            }
        }
    }
    for &(va, h) in &ptr_cands {
        if want_ptr[&h] == 1 && used.insert((KIND_PTR, h)) {
            anchors.push((va, 0, KIND_PTR, h));
        }
    }
    anchors.sort();

    let mut out = String::new();
    writeln!(
        out,
        "//! Generated by `cargo run -p mw-pxo --example gen_anchors`. Do not edit."
    )
    .unwrap();
    writeln!(out, "//!").unwrap();
    writeln!(
        out,
        "//! Fingerprints of the reference build: 64-bit hashes of short windows, no game data."
    )
    .unwrap();
    writeln!(
        out,
        "//! {} anchors from {} address constants, embedded media and a {} KB grid.",
        anchors.len(),
        n_consts,
        GRID / 1024
    )
    .unwrap();
    writeln!(out, "use crate::reloc::Anchor;").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "pub(crate) const REF_RO_SIZE: u32 = 0x{ro_end:X};").unwrap();
    writeln!(
        out,
        "pub(crate) const REF_IMAGE_HASH: u64 = 0x{:016X};",
        image_hash(ro, rw)
    )
    .unwrap();
    writeln!(out).unwrap();
    writeln!(
        out,
        "const fn a(va: u32, off: u8, kind: u8, hash: u64) -> Anchor {{"
    )
    .unwrap();
    writeln!(out, "    Anchor {{ va, off, kind, hash }}").unwrap();
    writeln!(out, "}}").unwrap();
    writeln!(out).unwrap();
    writeln!(out, "#[rustfmt::skip]").unwrap();
    writeln!(out, "pub(crate) static ANCHORS: &[Anchor] = &[").unwrap();
    for (va, k, kind, h) in &anchors {
        writeln!(out, "    a(0x{va:08X}, {k}, {kind}, 0x{h:016X}),").unwrap();
    }
    writeln!(out, "];").unwrap();
    let dest = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/anchors.rs");
    std::fs::write(&dest, out).unwrap();
    eprintln!(
        "wrote {} anchors ({} constants) to {}",
        anchors.len(),
        n_consts,
        dest.display()
    );
}
