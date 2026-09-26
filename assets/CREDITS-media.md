# Media credits: textures, sounds, music, fonts

This file covers everything under `assets/textures/`, `assets/sounds/`,
`assets/music/` and `assets/fonts/`. 3D models are credited separately in
`assets/models/CREDITS.md`. The procedurally generated `assets/*.wav` files
(from `assets/make_sounds.py`) are original to this project and are not
listed here.

Every file below is **CC0 1.0 Universal (public domain dedication)**
(https://creativecommons.org/publicdomain/zero/1.0/), except:

- three gunshot sounds (`sounds/pistol.wav`, `sounds/smg.wav` and
  `sounds/shotgun.wav`) and the kill-streak announcer lines in
  `sounds/announcer/` (section 5), which are **CC-BY 3.0**: their
  attribution is required and is given below;
- the two fonts, which are under the **SIL Open Font License 1.1**
  (section 4).
For the CC0 files attribution is optional, but we credit the authors anyway. Each licence was checked
against the pack's own `License.txt` (Kenney) or the source page's licence
field (ambientCG, OpenGameArt).

| Source | Author | Licence confirmed at |
|---|---|---|
| ambientCG | Lennart Demes (ambientCG.com) | https://docs.ambientcg.com/license/ ("All ambientCG assets use the Creative Commons CC0 1.0 Universal License") |
| Kenney audio packs | Kenney Vleugels (www.kenney.nl) | `License.txt` inside each zip: "License: (Creative Commons Zero, CC0)" |
| Google Fonts (Chakra Petch, Rajdhani) | The Chakra Petch Project Authors; Indian Type Foundry | SIL Open Font License 1.1, `OFL-*.txt` in `assets/fonts/` |
| OpenGameArt "Gunshot Sounds" | Vincent Sevedge (uploaded by Tabasco) | The OGA page says CC0, but `sounds/creativecommons.txt` inside the zip says "Copyright (c) 2009 Vincent Sevedge ... Creative Commons Attribution 3.0 Unported License". We therefore treat it as **CC-BY 3.0** (https://creativecommons.org/licenses/by/3.0/), the stricter of the two, and attribute it. |
| OpenGameArt "Gun reload sounds" | springyspringo | https://opengameart.org/content/gun-reload-sounds (License(s): CC0) |
| OpenGameArt "4 Chiptunes (Adventure)" | Juhani Junkala (uploaded as SubspaceAudio) | https://opengameart.org/content/4-chiptunes-adventure (License(s): CC0) |

---

## 1. Textures: `assets/textures/<theme>/{wall,floor,ceiling}.png`

All textures come from **ambientCG** (CC0). For each one we downloaded the
`1K-JPG` zip and used only the `*_Color.jpg` (albedo) map.

What we changed, for all of them:
1. Downscaled 1024x1024 to **256x256 PNG** with Pillow (Lanczos). The image
   was first tiled 3x3, then resized, then the centre tile was cropped out, so
   the filter wraps around the edges and the result stays seamlessly tileable.
2. Brightness was rescaled (a linear gain) so the mean luminance matches
   the target below, which keeps the ceiling the darkest surface in each
   theme.
3. Extra changes are listed per file.

Download URL pattern: `https://ambientcg.com/get?file=<AssetID>_1K-JPG.zip`
Source page pattern: `https://ambientcg.com/view?id=<AssetID>`

| File | ambientCG asset | What it is | Mean luma (0-255) | Extra changes |
|---|---|---|---|---|
| `facility/wall.png` | [MetalPlates002](https://ambientcg.com/view?id=MetalPlates002) | Brushed steel panels with rivets | 128 | none |
| `facility/floor.png` | [DiamondPlate008C](https://ambientcg.com/view?id=DiamondPlate008C) | Grey diamond/tread plate | 92 | darkened |
| `facility/ceiling.png` | [MetalPlates015A](https://ambientcg.com/view?id=MetalPlates015A) | Dark octagon grate panel | 52 | darkened |
| `dungeon/wall.png` | [Bricks076A](https://ambientcg.com/view?id=Bricks076A) | Rough grey stone blocks | 112 | none |
| `dungeon/floor.png` | [PavingStones119](https://ambientcg.com/view?id=PavingStones119) | Cobblestone / setts with mossy joints | 84 | darkened |
| `dungeon/ceiling.png` | [WoodFloor043](https://ambientcg.com/view?id=WoodFloor043) | Dark knotted wooden planks, used as ceiling beams | 48 | darkened |
| `neon/wall.png` | [MetalPlates016A](https://ambientcg.com/view?id=MetalPlates016A) | Octagon trim pattern turned into glowing trim | 77 | Recoloured: we thresholded the octagon bars from the albedo into a mask. Bars became dark-blue panels on a near-black base, the bar outlines (dilate minus erode) became bright cyan lines (90,245,255), and a Gaussian-blur halo was added for the glow. All filtering used wrap-around padding, so it still tiles. |
| `neon/floor.png` | [Tiles052](https://ambientcg.com/view?id=Tiles052) | Black glossy marble tiles with a fine grout grid | 30 | 50% multiply tint towards violet (170,120,255) |
| `neon/ceiling.png` | [Tiles129B](https://ambientcg.com/view?id=Tiles129B) | Very dark hexagon mesh | 16 | 50% multiply tint towards purple (120,90,200), darkened |

We checked tileability by comparing opposite edges at 1K and by looking at a
2x2 tiled preview of every final PNG. None of them shows a visible seam.

---

## 2. Sound effects: `assets/sounds/*.wav`

Output format: **16-bit PCM WAV, 44100 Hz, mono**. Processing for every file:
1. Decoded with ffmpeg (`-ac 1 -ar 44100`, downmix to mono).
2. Leading silence trimmed below -45 dB relative to the file peak, with a
   2 ms fade-in kept. Trailing silence trimmed below -55 dB.
3. Cut to the maximum length shown, with a short squared fade-out where the
   file was cut.
4. **Peak-normalised** to the level shown: -3 dBFS for weapons and hit
   feedback, -4 to -6 dBFS for pickups and UI, -10 dBFS for hover, and
   **-14 dBFS for footsteps**.
5. Written as 16-bit PCM.

### Source packs

| Pack | Download URL | Source page |
|---|---|---|
| Kenney Sci-Fi Sounds 1.0 | https://kenney.nl/media/pages/assets/sci-fi-sounds/6b296f9ecf-1677589334/kenney_sci-fi-sounds.zip | https://kenney.nl/assets/sci-fi-sounds |
| Kenney Impact Sounds 1.0 | https://kenney.nl/media/pages/assets/impact-sounds/87b4ddecda-1677589768/kenney_impact-sounds.zip | https://kenney.nl/assets/impact-sounds |
| Kenney Interface Sounds 1.0 | https://kenney.nl/media/pages/assets/interface-sounds/fa43c1dd4d-1677589452/kenney_interface-sounds.zip | https://kenney.nl/assets/interface-sounds |
| Kenney Digital Audio | https://kenney.nl/media/pages/assets/digital-audio/216eac4753-1677590265/kenney_digital-audio.zip | https://kenney.nl/assets/digital-audio |
| Kenney RPG Audio | https://kenney.nl/media/pages/assets/rpg-audio/8e99002d76-1677590336/kenney_rpg-audio.zip | https://kenney.nl/assets/rpg-audio |
| Kenney UI Audio | https://kenney.nl/media/pages/assets/ui-audio/490d233f68-1677590494/kenney_ui-audio.zip | https://kenney.nl/assets/ui-audio |
| Kenney Music Jingles | https://kenney.nl/media/pages/assets/music-jingles/f37e530b9e-1677590399/kenney_music-jingles.zip | https://kenney.nl/assets/music-jingles |
| OpenGameArt "Gunshot Sounds" (Vincent Sevedge / Tabasco), **CC-BY 3.0** | https://opengameart.org/sites/default/files/sounds.zip | https://opengameart.org/content/gunshot-sounds |
| OpenGameArt "Gun reload sounds" (springyspringo) | https://opengameart.org/sites/default/files/gunreload1.wav | https://opengameart.org/content/gun-reload-sounds |

### File → source mapping

| File | Pack | Source file in pack | Licence | Changes beyond the standard processing |
|---|---|---|---|---|
| `pistol.wav` | OGA Gunshot Sounds | `sounds/cz.wav` (CZ-52 pistol): first shot, starting at 0.262 s | **CC-BY 3.0**, Vincent Sevedge | cut to 0.50 s, -3 dBFS |
| `smg.wav` | OGA Gunshot Sounds | `sounds/sks.wav` (SKS rifle): first shot, starting at 0.30 s | **CC-BY 3.0**, Vincent Sevedge | pitched up 12% (`asetrate`), 180 Hz high-pass, cut to 0.28 s for a snappy auto-fire sound, -3 dBFS |
| `shotgun.wav` | OGA Gunshot Sounds | `sounds/shotty.wav`, starting at 0.125 s | **CC-BY 3.0**, Vincent Sevedge | cut to 0.57 s, -3 dBFS |
| `railgun.wav` | Kenney Sci-Fi Sounds | `Audio/laserLarge_000.ogg` | CC0 | -3 dBFS |
| `rocket_fire.wav` | Kenney Sci-Fi Sounds | `Audio/thrusterFire_000.ogg` | CC0 | first 0.7 s, 30 ms fade-in, exponential fade-out (launch whoosh), -3 dBFS |
| `explosion.wav` | Kenney Sci-Fi Sounds | `Audio/explosionCrunch_000.ogg` + `Audio/lowFrequency_explosion_001.ogg` | CC0 | the two files mixed (each peak-normalised first), cut to 1.0 s, -3 dBFS |
| `reload.wav` | OGA Gun reload sounds | `gunreload1.wav` | CC0 | -4 dBFS |
| `switch.wav` | Kenney RPG Audio | `Audio/metalClick.ogg` | CC0 | cut to 0.35 s, -4 dBFS |
| `empty.wav` | Kenney Interface Sounds | `Audio/toggle_004.ogg` | CC0 | -5 dBFS |
| `hitmarker.wav` | Kenney Interface Sounds | `Audio/tick_004.ogg` | CC0 | -4 dBFS |
| `headshot.wav` | Kenney Interface Sounds | `Audio/glass_002.ogg` (a 2 kHz ping) | CC0 | -3 dBFS |
| `hurt.wav` | Kenney Impact Sounds | `Audio/impactPunch_medium_000.ogg` | CC0 | -3 dBFS |
| `death.wav` | Kenney Digital Audio | `Audio/phaserDown3.ogg` | CC0 | -3 dBFS |
| `frag.wav` | Kenney Interface Sounds | `Audio/confirmation_002.ogg` | CC0 | -3 dBFS |
| `pickup_health.wav` | Kenney Digital Audio | `Audio/powerUp2.ogg` | CC0 | -4 dBFS |
| `pickup_armor.wav` | Kenney Digital Audio | `Audio/powerUp7.ogg` | CC0 | -4 dBFS |
| `pickup_ammo.wav` | Kenney RPG Audio | `Audio/metalLatch.ogg` | CC0 | -4 dBFS |
| `pickup_weapon.wav` | Kenney Digital Audio | `Audio/powerUp9.ogg` | CC0 | -4 dBFS |
| `step1.wav` | Kenney Impact Sounds | `Audio/footstep_concrete_000.ogg` | CC0 | -14 dBFS |
| `step2.wav` | Kenney Impact Sounds | `Audio/footstep_concrete_001.ogg` | CC0 | -14 dBFS |
| `step3.wav` | Kenney Impact Sounds | `Audio/footstep_concrete_002.ogg` | CC0 | -14 dBFS |
| `respawn.wav` | Kenney Sci-Fi Sounds | `Audio/forceField_000.ogg` | CC0 | cut to 0.9 s, -5 dBFS |
| `ui_click.wav` | Kenney UI Audio | `Audio/click1.ogg` | CC0 | -6 dBFS |
| `ui_hover.wav` | Kenney UI Audio | `Audio/rollover2.ogg` | CC0 | -10 dBFS |
| `match_start.wav` | Kenney Music Jingles | `Audio/8-Bit jingles/jingles_NES03.ogg` (rising) | CC0 | -4 dBFS |
| `match_end.wav` | Kenney Music Jingles | `Audio/8-Bit jingles/jingles_NES00.ogg` | CC0 | -4 dBFS |
| `countdown.wav` | Kenney Interface Sounds | `Audio/bong_001.ogg` | CC0 | -4 dBFS |
| `chat.wav` | Kenney Interface Sounds | `Audio/pluck_002.ogg` | CC0 | -6 dBFS |

**Required attribution (CC-BY 3.0):** `pistol.wav`, `smg.wav` and
`shotgun.wav` are derived from "Gunshot Sounds" by Vincent Sevedge, uploaded
to OpenGameArt by Tabasco (https://opengameart.org/content/gunshot-sounds).
They are licensed under CC-BY 3.0
(https://creativecommons.org/licenses/by/3.0/). Changes: trimmed to a single
shot, downmixed to mono, resampled to 44.1 kHz and peak-normalised. `smg.wav`
is also pitched up and high-passed.

---

## 3. Music: `assets/music/*.ogg`

All three tracks are by **Juhani Junkala**, from "4 Chiptunes (Adventure)" (also
sold as part of SubspaceAudio's "400 Indie Game Music Loops"). Licence:
**CC0**, confirmed on the OpenGameArt page. All three loop seamlessly.

| File | Source file | Download URL | Length | Changes |
|---|---|---|---|---|
| `battle.ogg` | `Juhani Junkala [Chiptune Adventures] 3. Boss Fight.ogg` | https://opengameart.org/sites/default/files/Juhani%20Junkala%20%5BChiptune%20Adventures%5D%203.%20Boss%20Fight.ogg | 71.7 s | Static gain of -6.6 dB (-11.4 LUFS to about -18 LUFS). Re-encoded as OGG Vorbis, stereo, 44100 Hz, `-q:a 3`. Length is kept to the sample, so the loop is preserved. |
| `pause.ogg` (the pause menu; was `menu.ogg`) | `Juhani Junkala [Chiptune Adventures] 4. Stage Select.ogg` | https://opengameart.org/sites/default/files/Juhani%20Junkala%20%5BChiptune%20Adventures%5D%204.%20Stage%20Select.ogg | 21.3 s | Static gain of -6.8 dB (to about -20 LUFS, quieter than battle). Re-encoded as OGG Vorbis, stereo, 44100 Hz, `-q:a 3`. Loop preserved. |
| `title.ogg` (the main menu) | `Juhani Junkala [Chiptune Adventures] 1. Stage 1.ogg` (its INFO.txt: "released under CC0 creative commons license") | https://opengameart.org/sites/default/files/Juhani%20Junkala%20%5BChiptune%20Adventures%5D%20OGG.zip (the pack's OGG zip) | 41.1 s | Static gain of -8.0 dB (-11.8 LUFS to -19.9 LUFS). Re-encoded as OGG Vorbis, stereo, 44100 Hz, `-q:a 3`. Loop preserved. |

Source page: https://opengameart.org/content/4-chiptunes-adventure

Format note: macroquad 0.4.15's `load_sound_from_bytes` hands the bytes to
`quad-snd` 0.2.8. On desktop, quad-snd decodes with `audrey` 0.3 built with
the `wav` and `ogg_vorbis` (lewton) features, so OGG Vorbis loads directly.
quad-snd resamples anything that is not 44100 Hz with a nearest-neighbour
resampler, so every sound and music file here is 44100 Hz to avoid that.

---

## 4. Fonts: `assets/fonts/*.ttf`

Both from the Google Fonts repository (https://github.com/google/fonts),
licensed under the **SIL Open Font License 1.1**. The licence texts ship next
to the fonts as `OFL-ChakraPetch.txt` and `OFL-Rajdhani.txt`.

| File | Font | Source | Changes |
|---|---|---|---|
| `hud.ttf` | Chakra Petch SemiBold, (c) 2018 The Chakra Petch Project Authors | `ofl/chakrapetch/ChakraPetch-SemiBold.ttf` | renamed only |
| `ui.ttf` | Rajdhani SemiBold, (c) 2014 Indian Type Foundry | `ofl/rajdhani/Rajdhani-SemiBold.ttf` | renamed only |

These replaced the Kenney Future fonts used earlier, whose K and X were hard
to tell from H at HUD sizes ("TRIPLE HILL").

---

## 5. Announcer voice lines: `assets/sounds/announcer/*.wav`

Two sources. Match-flow lines come from one Kenney speaker, and all kill and
streak lines come from one Arkhados speaker, so each group of lines uses a
single voice.

### 5a. Kenney "Voiceover Pack: Fighter" (CC0)

- Download: https://kenney.nl/media/pages/assets/voiceover-pack-fighter/6ceb77c6f1-1677589837/kenney_voiceover-pack-fighter.zip
- Source page: https://kenney.nl/assets/voiceover-pack-fighter
- Author: Kenney Vleugels (www.kenney.nl). The pack does not name the voice actor.
- Licence: **CC0 1.0** (https://creativecommons.org/publicdomain/zero/1.0/), confirmed
  in the zip's `License.txt`: "License (Creative Commons Zero, CC0)".

| File | Source file in pack (`Audio/`) | Line spoken | Changes |
|---|---|---|---|
| `prepare.wav` | `prepare_yourself.ogg` | "Prepare yourself" | common processing (below) |
| `fight.wav` | `fight.ogg` | "Fight!" | common processing |
| `one.wav` | `1.ogg` | "One" | common processing |
| `two.wav` | `2.ogg` | "Two" | common processing |
| `three.wav` | `3.ogg` | "Three" | common processing |
| `match_over.wav` | `game_over.ogg` | "Game over" | common processing |
| `you_win.wav` | `you_win.ogg` | "You win" | common processing |
| `you_lose.wav` | `you_lose.ogg` | "You lose" | common processing |
| `final_round.wav` | `final_round.ogg` | "Final round" | common processing |
| `tied.wav` | `it's_a_tie.ogg` | "It's a tie" | common processing |
| `round.wav` | `round_2.ogg` | "Round" (the first word of "Round two") | The pack has no plain "Round" line. We cut at 0.650 s, in the silent gap between the words (about -40 dBFS), with a 35 ms fade-out, which removes "two". Then common processing. |

### 5b. OpenGameArt "Announcer kill sounds" (CC-BY 3.0, attribution required)

- Download: https://opengameart.org/sites/default/files/announcer.7z
- Source page: https://opengameart.org/content/announcer-kill-sounds
- Author: TripleSnail. The page's copyright notice says "Recorded by Antti Saari, Edited by
  TripleSnail". These are the announcer sounds from the game Arkhados.
- Licence: **CC-BY 3.0** (https://creativecommons.org/licenses/by/3.0/), from the licence
  field on the source page.
- Required attribution: "Announcer kill sounds" by TripleSnail, recorded by
  Antti Saari (https://opengameart.org/content/announcer-kill-sounds), CC-BY 3.0.
  Modified: converted to mono, trimmed and loudness-adjusted.

| File | Source file in archive | Line spoken | Changes |
|---|---|---|---|
| `first_blood.wav` | `FirstBlood.wav` | "First blood" | stereo to mono, then common processing |
| `double_kill.wav` | `DoubleKill.wav` | "Double kill" | stereo to mono, then common processing |
| `triple_kill.wav` | `TripleKill.wav` | "Triple kill" | stereo to mono, then common processing |
| `multi_kill.wav` | `MegaKill.wav` | "Mega kill" (stands in for "Multi kill", to keep the streak voice consistent) | stereo to mono, then common processing |
| `killing_spree.wav` | `KillingSpree.wav` | "Killing spree" | stereo to mono, then common processing |
| `rampage.wav` | `Rampage.wav` | "Rampage" | stereo to mono, then common processing |
| `unstoppable.wav` | `Dominating.wav` | "Dominating" (stands in for "Unstoppable"; no CC0 or CC-BY "Unstoppable" line was found) | stereo to mono, then common processing |
| `godlike.wav` | `Godlike.wav` | "Godlike" | stereo to mono, then common processing |
| `humiliation.wav` | `Ownage.wav` | "Ownage" (stands in for "Humiliation") | stereo to mono, then common processing |

The archive's `Carnage`, `Massacre` and `Mayhem` lines are not used.

### Common processing (every file)

Done with ffmpeg:
1. Decode, downmix to mono (the Arkhados files are dual-mono stereo, averaged
   L+R), and resample to 44100 Hz.
2. Trim leading and trailing silence with `silenceremove` at a -45 dB threshold,
   then add a 5 ms fade-in and a 20 ms fade-out.
3. Loudness-match. Apply gain so the maximum momentary (400 ms) EBU R128 loudness is
   about -12.5 LUFS, with at most 5 dB of peak limiting. Then
   `alimiter` with a -2 dBFS ceiling (attack 3 ms, release 60 ms).
4. Write 16-bit PCM WAV, mono, 44100 Hz.


---

## 6. ADS sounds: `assets/sounds/ads/*.wav`

Sounds for aim-down-sights: raising and lowering the gun, the scope click,
and breath-hold for the sniper scope. Every file is **CC0 1.0** and is a real
recording: no synthesis and no text-to-speech.

### Sources

| Source | Author | Download | Licence confirmed at |
|---|---|---|---|
| Kenney RPG Audio | Kenney Vleugels (www.kenney.nl) | https://kenney.nl/media/pages/assets/rpg-audio/8e99002d76-1677590336/kenney_rpg-audio.zip | `License.txt` in the zip: "License (Creative Commons Zero, CC0)" |
| Kenney UI Audio | Kenney Vleugels (www.kenney.nl) | https://kenney.nl/media/pages/assets/ui-audio/490d233f68-1677590494/kenney_ui-audio.zip | `License.txt` in the zip: "License (Creative Commons Zero, CC0)" |
| freesound #401333 "Man gasp of breath" | ckvoiceover | https://cdn.freesound.org/previews/401/401333_6652552-hq.mp3 | https://freesound.org/people/ckvoiceover/sounds/401333/ (licence: Creative Commons 0) |
| freesound #389998 "male long sigh- close" | morganveilleux | https://cdn.freesound.org/previews/389/389998_6987210-hq.mp3 | https://freesound.org/people/morganveilleux/sounds/389998/ (licence: Creative Commons 0) |
| freesound #389996 "man holds breath- gasp" | morganveilleux | https://cdn.freesound.org/previews/389/389996_6987210-hq.mp3 | https://freesound.org/people/morganveilleux/sounds/389996/ (licence: Creative Commons 0) |

Each freesound page links only to
https://creativecommons.org/publicdomain/zero/1.0/ as its licence. We used
freesound's high-quality preview (128 kbps MP3) because downloading the
original file needs a freesound account. The CC0 dedication covers the sound
in any form.

Note: ckvoiceover's other "Breathing" recording (#401336) is CC-BY 4.0, not
CC0. We did not use it.

### File to source mapping

Times are in seconds, on the source file's timeline (for the freesound
files, on the preview's timeline).

| File | Source file | Segment used | Fade in / out | Duration | Peak | RMS |
|---|---|---|---|---|---|---|
| `aim_in.wav` | Kenney RPG Audio `Audio/beltHandle1.ogg`: cloth rustle with a belt-buckle clink and ring | 0.012–0.265 | 3 ms / 30 ms | 0.253 s | -10.0 dBFS | -34.0 dBFS |
| `aim_out.wav` | Kenney RPG Audio `Audio/clothBelt.ogg`: the last rustle and the buckle clink | 0.460–0.723 | 10 ms / 40 ms | 0.263 s | -10.0 dBFS | -34.5 dBFS |
| `scope_in.wav` | Kenney UI Audio `Audio/switch34.ogg`: a mechanical switch, two clicks | 0.012–0.461 | 3 ms / 30 ms | 0.449 s | -4.0 dBFS | -31.8 dBFS |
| `breath_hold.wav` | freesound #401333 "Man gasp of breath" (ckvoiceover): a sharp inhale | 0.235–0.879 | 10 ms / 80 ms | 0.644 s | -3.0 dBFS | -18.4 dBFS |
| `breath_release.wav` | freesound #389998 "male long sigh- close" (morganveilleux): the first 1.2 s of the sigh-exhale | 0.300–1.500 | 15 ms / 350 ms | 1.200 s | -4.0 dBFS | -21.5 dBFS |
| `breath_gasp.wav` | freesound #389996 "man holds breath- gasp" (morganveilleux): the gasp for air after holding the breath | 1.060–1.900 | 30 ms / 150 ms | 0.840 s | -3.0 dBFS | -16.9 dBFS |

`breath_release` and `breath_gasp` are the same speaker, recorded in the same
session. `breath_hold` is a different speaker.

### Processing (every file)

Done in Python (soundfile, numpy, scipy). The MP3 previews were first decoded
with ffmpeg (`-ac 1 -ar 44100`).

1. Decode and downmix to mono (the average of L and R). Resample to 44100 Hz
   with a polyphase resampler; the Kenney OGGs are 48 kHz.
2. Cut the segment shown above.
3. For the three breath files only, remove microphone rumble with a 90 Hz
   high-pass filter (2nd-order Butterworth, zero-phase).
4. Trim leading audio below -45 dB and trailing audio below -55 dB, both
   relative to the segment's peak, using a 5 ms RMS envelope. Keep 3 ms before
   the onset.
5. Apply squared fades of the lengths shown above.
6. Peak-normalise to the level shown. Aim-in and aim-out sit at **-10 dBFS**
   so they stay subtle, because they play every time the player aims. The
   scope click and breath sounds sit at -3 to -4 dBFS.
7. Write 16-bit PCM WAV, mono, 44100 Hz. Each file has only the `fmt ` and
   `data` chunks.

---

## 7. Melee and mount sounds: `assets/sounds/{melee_hit,mount,unmount,melee_swing}.wav`

Three are from Kenney's **Impact Sounds** pack (CC0). The licence is confirmed in
the zip's `License.txt`: "License: (Creative Commons Zero, CC0)". Download:
https://kenney.nl/media/pages/assets/impact-sounds/87b4ddecda-1677589768/kenney_impact-sounds.zip
(page: https://kenney.nl/assets/impact-sounds).

| File | Source file in the pack | Changes |
|---|---|---|
| `melee_hit.wav` | `Audio/impactPunch_heavy_000.ogg` | Silence trimmed, peak -3 dBFS |
| `mount.wav` | `Audio/impactMetal_light_001.ogg` | Silence trimmed, peak -5 dBFS |
| `unmount.wav` | `Audio/impactMetal_light_003.ogg` | Silence trimmed, peak -9 dBFS (softer than the mount) |

`melee_swing.wav` is original to this project: 0.32 s of pink noise from
ffmpeg's `anoisesrc`, band-passed around 1.4 kHz with a quick fade in and a
longer fade out, peak -6 dBFS. It is released with the rest of the code.

All four are mono, 44100 Hz, 16-bit PCM WAV.
