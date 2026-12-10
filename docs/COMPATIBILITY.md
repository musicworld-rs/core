# Compatibility

Which phones shipped *Music World*, and which builds of the game `musicworld-rs` can play.

`musicworld-rs` was traced from one build of `MusicWorld.pxo` (the *reference build*). Other
builds are located by content (see `crates/mw-pxo/src/reloc.rs`), so a build nobody has tested
may still work. Every build is checked on load: all 15 MIDIs, 7 sound effects and 30 charts must
be found.

**Help fill this in:** if you try a firmware or `.pxo` from a phone or firmware revision not
listed here, open a GitHub issue with the model, the firmware version string, and what worked.
Please don't attach game or firmware files.

## Game builds

| Build | Where it comes from | Status |
|---|---|---|
| Reference build (3,102,334 bytes compressed) | GS290 Cookie Fresh (preserved by Buu342) | ✅ Supported: the build every constant was traced from |
| GS290AT `V09d` ESA (3,152,476 bytes compressed) | GS290 firmware `GS290AT-00-V10c-AME-XXX-AUG-09-2010` | ✅ Works: located by content. Slightly different song durations and a shorter menu-back sound, both played as shipped |

## Phones

The **Evidence** column says how sure we are that the phone shipped the game at all.

| Model | Name | Evidence | Screen | Status |
|---|---|---|---|---|
| GS290 | Cookie Fresh | **Confirmed**: in the firmware (`/LGAPP/Pxo/MusicWorld.pxo`) | 240×400 | ✅ Supported |
| GD510 | Pop | **Confirmed**: named in GSMArena's review (Oct 2009) | 240×400 | ❔ Untested |
| KM570 | Cookie Gig | **Confirmed**: named in GSMArena's review (May 2010) | 240×400 | ❔ Untested |
| GM360 / GM360i | Viewty Snap | Unconfirmed | 240×400 | ❔ Untested |
| GT350 | Town | Unconfirmed | 240×400 | ❔ Untested |
| KP500 / KP501 / KP502 | Cookie | Unconfirmed: reviews mention preinstalled games without naming them | 240×400 | ❔ Untested |

Phones with a different screen size would carry a re-laid-out version of the game, if any, and
are out of scope for now.

## Firmware import

The firmware importer reads LG feature-phone firmware packages that hold an `MPEH.fls` code
image and a CUST FAT disk image (the GS290's Infineon-based format). It reports the model and
version found in the firmware and warns when the model is not listed as supported above.
