# 3D Model Credits

All 3D models in this directory are third-party assets released into the public
domain under **CC0 1.0 Universal** (Creative Commons Zero). They may be copied,
modified, and redistributed — including as part of this repository — for
personal, educational, and commercial purposes. Attribution is not legally
required by CC0, but is given here as good practice.

---

## `character.obj` / `character.mtl` / `character.png`

Humanoid character used to draw opponents (other players and bots).

- **What it is:** "character-a" from Kenney's *Blocky Characters* pack (version 2.0)
  — a blocky, upright humanoid with a head, torso, two arms and two legs, split
  into the object groups `leg-left`, `leg-right`, `torso`, `arm-left`,
  `arm-right`, `head`.
- **Author:** Kenney (Kenney Vleugels / Kenney.nl)
- **Source page:** https://kenney.nl/assets/blocky-characters
- **Downloaded from:** https://kenney.nl/media/pages/assets/blocky-characters/8369c0cf30-1749547469/kenney_blocky-characters_20.zip
- **Licence:** **CC0 1.0 Universal** (http://creativecommons.org/publicdomain/zero/1.0/)
  — quoted from the pack's own `License.txt`: "License: (Creative Commons Zero, CC0)".
- **Changes made:** taken from `Models/OBJ format/character-a.obj`; renamed to
  `character.obj`; `mtllib` and `usemtl` rewritten to `character.mtl` /
  `character`; the material's `map_Kd` repointed from `Textures/texture-a.png`
  to the flat filename `character.png` (the texture file itself is unmodified).

## `weapon.obj` / `weapon.mtl` / `weapon.png`

First-person sci-fi blaster.

- **What it is:** "blaster-a" from Kenney's *Blaster Kit* pack (version 2.1)
  — a low-poly sci-fi blaster/rifle with grip, body and barrel.
- **Author:** Kenney (Kenney Vleugels / Kenney.nl)
- **Source page:** https://kenney.nl/assets/blaster-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/blaster-kit/261d80a716-1753959510/kenney_blaster-kit_2.1.zip
- **Licence:** **CC0 1.0 Universal** (http://creativecommons.org/publicdomain/zero/1.0/)
  — quoted from the pack's own `License.txt`: "License: (Creative Commons Zero, CC0)".
- **Changes made:** taken from `Models/OBJ format/blaster-a.obj`; renamed to
  `weapon.obj`; `mtllib` and `usemtl` rewritten to `weapon.mtl` / `weapon`; the
  material's `map_Kd` repointed from `Textures/colormap.png` to the flat
  filename `weapon.png` (the texture file itself is unmodified).

## `bullet.obj` / `bullet.mtl` / `bullet.png`

Optional projectile shape.

- **What it is:** "bullet-foam" from Kenney's *Blaster Kit* pack (version 2.1)
  — a small foam-dart projectile.
- **Author:** Kenney (Kenney Vleugels / Kenney.nl)
- **Source page:** https://kenney.nl/assets/blaster-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/blaster-kit/261d80a716-1753959510/kenney_blaster-kit_2.1.zip
- **Licence:** **CC0 1.0 Universal** (http://creativecommons.org/publicdomain/zero/1.0/)
  — quoted from the pack's own `License.txt`: "License: (Creative Commons Zero, CC0)".
- **Changes made:** taken from `Models/OBJ format/bullet-foam.obj`; renamed to
  `bullet.obj`; `mtllib` and `usemtl` rewritten to `bullet.mtl` / `bullet`; the
  material's `map_Kd` repointed from `Textures/colormap.png` to the flat
  filename `bullet.png` (`bullet.png` is a byte-identical copy of the same
  Kenney colormap used by `weapon.png`, kept separate so each `.mtl` resolves a
  plain filename in this directory).

---

# Extended model set (sub-folders)

Everything below lives in `characters/`, `weapons/`, `pickups/` and
`props/<theme>/`. Every pack is by **Kenney (Kenney Vleugels / www.kenney.nl)**
and every pack's own `License.txt` reads, verbatim:
"License: (Creative Commons Zero, CC0)" /
"http://creativecommons.org/publicdomain/zero/1.0/" /
"You can use this content for personal, educational, and commercial purposes." /
"Support by crediting 'Kenney' or 'www.kenney.nl' (this is not a requirement)".

**Changes made, common to every file below** (geometry, normals, UVs, groups
and material names are untouched):

1. Each `.obj`/`.mtl` was copied from the pack's `Models/OBJ format/` folder and
   renamed to its game role (the table in each section gives the original name).
2. The OBJ's `mtllib` line was rewritten to the new `.mtl` filename.
3. The MTL's `map_Kd Textures/<file>.png` was rewritten to a plain filename in
   the same folder, and the PNG was copied next to it, **unmodified** (no
   resizing). Where one folder mixes packs, the pack's `colormap.png` is
   renamed `<pack>-colormap.png` so the files do not collide.
4. Space Kit MTLs have no `map_Kd` (flat `Kd` colours only) and were copied
   unchanged apart from the rename.

`MANIFEST.md` lists per-file triangle counts, bounds and facing.

## Blocky Characters 2.0 — `characters/`

- **What:** all 18 humanoids in the pack, `character-a` … `character-r`, each
  with its own skin texture `texture-a.png` … `texture-r.png` (all 18 are
  different images, so none could be shared; `texture-a.png` is byte-identical
  to the top-level `character.png`).
- **Source page:** https://kenney.nl/assets/blocky-characters
- **Downloaded from:** https://kenney.nl/media/pages/assets/blocky-characters/8369c0cf30-1749547469/kenney_blocky-characters_20.zip
- **Licence:** CC0 1.0 Universal (see above).
- **Changes:** file names kept (`character-<letter>.obj/.mtl`); only the
  `map_Kd` path changed from `Textures/texture-<letter>.png` to
  `texture-<letter>.png`.

## Blaster Kit 2.1 — `weapons/`, `pickups/ammo`, `props/facility/crate`

- **Source page:** https://kenney.nl/assets/blaster-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/blaster-kit/261d80a716-1753959510/kenney_blaster-kit_2.1.zip
- **Licence:** CC0 1.0 Universal (see above).

| Shipped as | Original | Texture |
|---|---|---|
| `weapons/pistol.obj` | `blaster-k.obj` | `weapons/colormap.png` |
| `weapons/smg.obj` | `blaster-n.obj` | `weapons/colormap.png` |
| `weapons/shotgun.obj` | `blaster-o.obj` | `weapons/colormap.png` |
| `weapons/railgun.obj` | `blaster-f.obj` | `weapons/colormap.png` |
| `weapons/rocket.obj` | `blaster-h.obj` | `weapons/colormap.png` |
| `weapons/rocket-projectile.obj` | `grenade-a.obj` | `weapons/colormap.png` |
| `pickups/ammo.obj` | `crate-small.obj` | `pickups/blaster-colormap.png` |
| `props/facility/crate.obj` | `crate-medium.obj` | `props/facility/blaster-colormap.png` |

## Platformer Kit 4.1 — `pickups/health`, `props/dungeon/crate`

- **Source page:** https://kenney.nl/assets/platformer-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/platformer-kit/1585cf62b4-1775122253/kenney_platformer-kit.zip
- **Licence:** CC0 1.0 Universal (see above).
- `pickups/health.obj` ← `heart.obj`; `props/dungeon/crate.obj` ← `crate.obj`;
  texture `colormap.png` → `platformer-colormap.png`.

## Mini Dungeon 2.0 — `pickups/armor`, `props/dungeon/barrel`, `props/dungeon/rubble`

- **Source page:** https://kenney.nl/assets/mini-dungeon
- **Downloaded from:** https://kenney.nl/media/pages/assets/mini-dungeon/6cd72dc849-1785314274/kenney_mini-dungeon.zip
- **Licence:** CC0 1.0 Universal (see above).
- `pickups/armor.obj` ← `shield-round.obj`; `props/dungeon/barrel.obj` ←
  `barrel.obj`; `props/dungeon/rubble.obj` ← `stones.obj`; texture
  `colormap.png` → `minidungeon-colormap.png`.

## Graveyard Kit 5.0 — `props/dungeon/pillar`, `brazier`, `lantern`

- **Source page:** https://kenney.nl/assets/graveyard-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/graveyard-kit/ba8d4b4517-1760691807/kenney_graveyard-kit_5.0.zip
- **Licence:** CC0 1.0 Universal (see above).
- `pillar.obj` ← `pillar-small.obj`; `brazier.obj` ← `fire-basket.obj`;
  `lantern.obj` ← `lantern-candle.obj`; texture `colormap.png` →
  `graveyard-colormap.png`.

## Space Station Kit 1.0 — `props/facility/barrel`, `tank`, `terminal`, `props/neon/beacon`

- **Source page:** https://kenney.nl/assets/space-station-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/space-station-kit/6475288f2e-1712749919/kenney_space-station-kit.zip
- **Licence:** CC0 1.0 Universal (see above).
- `props/facility/barrel.obj` ← `container.obj`; `props/facility/tank.obj` ←
  `container-tall.obj`; `props/facility/terminal.obj` ← `computer.obj`;
  `props/neon/beacon.obj` ← `pipe-ring-colored.obj`; texture `colormap.png` →
  `station-colormap.png` (in both `props/facility/` and `props/neon/`).

## Space Kit 2.0 — `props/facility/generator`, `pipe`, `props/neon/antenna`

- **Source page:** https://kenney.nl/assets/space-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/space-kit/20874c75ac-1677698978/kenney_space-kit.zip
- **Licence:** CC0 1.0 Universal (see above).
- `props/facility/generator.obj` ← `machine_generator.obj`;
  `props/facility/pipe.obj` ← `pipe_supportHigh.obj`;
  `props/neon/antenna.obj` ← `machine_wireless.obj`. No textures: these MTLs
  carry flat `Kd` colours only and were copied unchanged except for the rename.

## Prototype Kit 1.0 — `props/neon/pylon`, `pillar`, `cube`

- **Source page:** https://kenney.nl/assets/prototype-kit
- **Downloaded from:** https://kenney.nl/media/pages/assets/prototype-kit/4d3b7073ed-1724832076/kenney_prototype-kit.zip
- **Licence:** CC0 1.0 Universal (see above).
- `pylon.obj` ← `column-rounded.obj`; `pillar.obj` ← `column-triangle.obj`;
  `cube.obj` ← `crate-color.obj`; texture `colormap.png` →
  `prototype-colormap.png`.

## Optics — `optics/`

Weapon sights for aim-down-sights. Unlike every other model here, these are
**not by Kenney**. They are still CC0.

- **Pack:** "CC0 Flat Gun Attachments" by **Pichuliru** (18 attachments).
- **Pack page:** https://pichuliru.itch.io/cc0-flat-guns-attachments
- **Downloaded from:** poly.pizza, which hosts each model of the pack
  separately as a GLB (links in the table).
- **Licence:** **CC0 1.0 Universal**
  (http://creativecommons.org/publicdomain/zero/1.0/). We confirmed it in two
  places:
  - on each model's poly.pizza page, whose licence field reads "CC0 1.0"
    ("Public Domain (CC0)");
  - on the itch.io pack page: "Licensed under CC0, attribution isn't required
    but greatly appreciated."

| Shipped as | Original model | Source page | Downloaded from |
|---|---|---|---|
| `optics/red-dot.obj` / `.mtl` | "Reflex Sight" | https://poly.pizza/m/MiM3JXxODE | https://static.poly.pizza/e526ed5b-4244-4845-a460-fcbb43f582a6.glb |
| `optics/holographic.obj` / `.mtl` | "Holographic" | https://poly.pizza/m/UHEJDoCrcf | https://static.poly.pizza/0e8d9e0d-4bdb-4cc0-b0eb-7e9d3904c5bc.glb |
| `optics/sniper-scope.obj` / `.mtl` | "Rifle Scope" | https://poly.pizza/m/98ocxnqLFf | https://static.poly.pizza/84dfbb22-6215-453e-b0e5-16d6ffdc209e.glb |

**Changes made (all three):** converted from GLB to OBJ + MTL with a small
Python/trimesh script:

1. **Transform.** Applied the GLB's node transform. That transform is a Z-up
   to Y-up rotation and a unit scale, with no mirroring, so the faces keep
   their winding.
2. **Origin.** Moved the origin so that y = 0 is the bottom of the mount,
   x = 0 is the lens centreline and z = 0 is the middle of the length.
3. **Scale.** The sniper scope only was scaled uniformly by 0.8377, from
   0.358 m to 0.300 m long. The other two keep their original size.
4. **Groups.** Split the faces into `g body`, `g lens` (the glass) and
   `g reticle` (the modelled aim mark).
5. **Materials.**
   - Converted the linear-RGB colours to sRGB `Kd`.
   - Lifted the near-black greys to 0.10, 0.16 and 0.26 so the shape shows
     under the game's lighting.
   - Made the glass `lens` a light cyan with `d 0.35`.
   - Wrote vertex positions only: no normals, no UVs.

The geometry is otherwise unchanged. `MANIFEST.md` lists bounds, sight axes
and lens positions.

---

## Note on the OBJ files

Kenney's OBJ exports write vertex lines with six values — `v x y z r g b` —
where the last three are a per-vertex colour. Parsers that read only the first
three floats of a `v` line are unaffected.
