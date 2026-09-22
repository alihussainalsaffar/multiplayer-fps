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

## Note on the OBJ files

Kenney's OBJ exports write vertex lines with six values — `v x y z r g b` —
where the last three are a per-vertex colour. Parsers that read only the first
three floats of a `v` line are unaffected.
