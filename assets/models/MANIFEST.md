# Model manifest

Every file here is Wavefront OBJ + MTL (+ PNG where the MTL has a `map_Kd`).
All are CC0: Kenney's packs, except the weapon optics in `optics/` (Pichuliru's
"CC0 Flat Gun Attachments", with their own `optics/MANIFEST.md`). See
`CREDITS.md` for the pack, URL and original name of each file.

**Conventions (measured, true for every file below):**

- **Up axis: +Y** for every model. Nothing is Z-up.
- Bounds are the **raw** OBJ coordinates (min/max x y z), not normalised. Walls
  in the game are 1.0 tall and cells are 1x1, so most props already sit at
  roughly game scale; characters (2.7 tall) and weapons (0.4–1.3 long) need
  scaling by the renderer.
- "tris" is the triangle count after fanning every face (Kenney writes only
  triangles, so it equals the `f` line count).
- Most `v` lines carry six floats (`x y z r g b`, colour always white); the
  three Space Kit files (`generator`, `pipe`, `antenna`) use plain `x y z`.
- **Texture V coordinates of the character models lie in -1..0** (they rely on
  the texture wrapping / `fract(v)`). The existing top-level `character.obj` has
  the same UVs. Everything else with a texture uses V in 0..1.
- Space Kit files (`generator`, `pipe`, `antenna`) have **no texture**: colour
  comes from `Kd` per material (several `usemtl` switches). Their `vt` values
  are large junk numbers (-19..40) and must be ignored when there is no
  `map_Kd`.

## Characters — `characters/`

Selectable player skins. All 18 are the same mesh with different UVs/texture.

| Skin | OBJ | MTL | Texture |
|---|---|---|---|
| a … r | `character-<letter>.obj` | `character-<letter>.mtl` | `texture-<letter>.png` (one per skin; all 18 images differ) |

| Fact | Value (identical for all 18) |
|---|---|
| tris | 72 (6 boxes x 12) |
| vertices | 44 (character-c: 42) |
| bounds | min (-0.8, 0, -0.4) max (0.8, 2.7, 0.4) |
| up | +Y, feet on y = 0 |
| groups | exactly `leg-left`, `leg-right`, `torso`, `arm-left`, `arm-right`, `head`, in that order, one `g` each — verified in every file |
| **facing** | **+Z**. `leg-left` x 0..0.4 and `arm-left` x 0.4..0.8 sit at +X, `-right` at -X; the face texture (eyes, mouth) is on the head's +Z side, the -Z side is hair. |

Group bounds (same in all 18 files; useful for joint pivots):

| Group | x | y | z |
|---|---|---|---|
| leg-left | 0 .. 0.4 | 0 .. 1 | -0.2 .. 0.2 |
| leg-right | -0.4 .. 0 | 0 .. 1 | -0.2 .. 0.2 |
| torso | -0.4 .. 0.4 | 1 .. 1.9 | -0.3 .. 0.3 |
| arm-left | 0.4 .. 0.8 | 0.8 .. 1.9 | -0.3 .. 0.1 |
| arm-right | -0.8 .. -0.4 | 0.8 .. 1.9 | -0.3 .. 0.1 |
| head | -0.4 .. 0.4 | 1.9 .. 2.7 | -0.4 .. 0.4 |

## Weapons — `weapons/` (one shared `colormap.png`)

**All weapons: muzzle at -Z, grip hangs toward -Y, top at +Y, centred on the
origin.** Verified by rendering both Z ends (bores/barrel holes are on the -Z
face) and by the grip's position (its lowest vertices sit on the +Z/rear half
or centre, never toward -Z).

| Role | File | Source | tris | bounds min | bounds max | size x·y·z | Why this one |
|---|---|---|---|---|---|---|---|
| pistol | `pistol.obj` | blaster-k | 784 | (-0.077, -0.167, -0.23) | (0.077, 0.167, 0.23) | 0.155 · 0.334 · 0.46 | Shortest blaster in the pack that has a proper hand grip: a compact orange body over a dark grip. Slot-shaped emitter on the -Z face. |
| smg | `smg.obj` | blaster-n | 820 | (-0.085, -0.165, -0.32) | (0.085, 0.165, 0.32) | 0.17 · 0.33 · 0.64 | Compact automatic: thin barrel with a round bore at -Z, skeletal wire stock at +Z. Red/grey. |
| shotgun | `shotgun.obj` | blaster-o | 1328 | (-0.122, -0.153, -0.195) | (0.122, 0.181, 0.285) | 0.245 · 0.334 · 0.48 | Widest gun in the pack (0.245), short and boxy. The -Z face has **four barrel holes** in a 2x2 block. Green. |
| railgun | `railgun.obj` | blaster-f | 1272 | (-0.085, -0.223, -0.655) | (0.085, 0.223, 0.655) | 0.17 · 0.445 · 1.31 | Long, thin sniper with a scope and a slim stock. blaster-e is a little longer (1.39) but is off-centre (x -0.128..0.038, z 0..1.39); f is symmetric about the origin. Purple/black. |
| rocket | `rocket.obj` | blaster-h | 592 | (-0.083, -0.137, -0.324) | (0.083, 0.137, 0.324) | 0.165 · 0.275 · 0.648 | The one launcher-shaped model: a single fat octagonal tube, open bore at -Z, grip under the rear. Red/grey. |
| rocket projectile | `rocket-projectile.obj` | grenade-a | 400 | (-0.099, 0, -0.09) | (0.07, 0.238, 0.07) | 0.169 · 0.238 · 0.16 | The pack has no rocket or missile; this is its grenade (orange/grey canister). **It stands upright along +Y (base at y = 0), with an off-centre detail sticking out on the -X side.** To fly it nose-first, rotate +Y onto the direction of travel. |

Rejected, for the record (all 18 blasters were rendered and measured): a, j
(handguns, but longer at 0.8 and 0.61, closer to the SMG); b, c (short but
bulky, box-like bodies, 0.42/0.475); i (boxy, 0.52); d, p (long rifles with
stocks, 0.91/0.86); e (see railgun); g, m (mid-size blasters, 0.79/0.62); l
(twin barrels, 0.55); q (gatling-style, 0.71); r (rifle, 0.68).

## Pickups — `pickups/`

| Pickup | File | Source | tris | bounds min | bounds max | Facing / notes | Texture |
|---|---|---|---|---|---|---|---|
| health | `health.obj` | Platformer Kit `heart` | 88 | (-0.206, 0, -0.059) | (0.206, 0.384, 0.059) | Red heart, flat in the XY plane (0.12 thick along Z). Point at y = 0, lobes up. Readable from both +Z and -Z (both faces are the same). | `platformer-colormap.png` |
| armor | `armor.obj` | Mini Dungeon `shield-round` | 320 | (-0.19, -0.19, -0.053) | (0.19, 0.19, 0.053) | Round shield, disc in the XY plane, centred on the origin. **Front (metal boss) faces +Z**; the -Z side is the plain wooden back. | `minidungeon-colormap.png` |
| ammo | `ammo.obj` | Blaster Kit `crate-small` | 1000 | (-0.28, -0.02, -0.4) | (0.27, 0.35, 0.4) | Green-and-grey ammo case, long axis along Z, lid on top (+Y). Near-symmetric, no preferred facing. | `blaster-colormap.png` |

## Props — `props/<theme>/`

Everything stands on y = 0 (the two Blaster Kit crates dip to y = -0.02) and
fits inside a 1x1 cell and under the 1.0 wall height.

### facility — `props/facility/`

| Prop | File | Source | tris | bounds min | bounds max | Facing | Texture |
|---|---|---|---|---|---|---|---|
| barrel | `barrel.obj` | Space Station Kit `container` | 176 | (-0.287, 0, -0.287) | (0.287, 0.6, 0.287) | Octagonal drum, symmetric | `station-colormap.png` |
| tank | `tank.obj` | Space Station Kit `container-tall` | 172 | (-0.3, 0, -0.3) | (0.3, 0.9, 0.3) | Tall drum, symmetric | `station-colormap.png` |
| crate | `crate.obj` | Blaster Kit `crate-medium` | 1000 | (-0.28, -0.02, -0.5) | (0.27, 0.35, 0.5) | Purple sci-fi case, long axis Z, near-symmetric | `blaster-colormap.png` |
| terminal | `terminal.obj` | Space Station Kit `computer` | 280 | (-0.2, 0, -0.175) | (0.2, 0.661, 0.263) | **Screen faces +Z** (the -Z side is the plain back) | `station-colormap.png` |
| generator | `generator.obj` | Space Kit `machine_generator` | 406 | (-0.3, 0, -0.2) | (0.4, 0.4, 0.325) | Low machine; its cable loops out on the +X side. No strong front. | none (Kd colours) |
| pipe | `pipe.obj` | Space Kit `pipe_supportHigh` | 40 | (-0.2, 0, -0.2) | (0.2, 1.0, 0.2) | Square support column on a base plate, floor to wall top, symmetric | none (Kd colours) |

No fitting CC0 OBJ **light** fixture was found in the sci-fi packs checked.

### dungeon — `props/dungeon/`

| Prop | File | Source | tris | bounds min | bounds max | Facing | Texture |
|---|---|---|---|---|---|---|---|
| barrel | `barrel.obj` | Mini Dungeon `barrel` | 296 | (-0.259, 0, -0.259) | (0.259, 0.476, 0.259) | Wooden barrel, symmetric | `minidungeon-colormap.png` |
| crate | `crate.obj` | Platformer Kit `crate` | 312 | (-0.25, 0, -0.25) | (0.25, 0.5, 0.25) | Braced wooden crate, symmetric | `platformer-colormap.png` |
| pillar | `pillar.obj` | Graveyard Kit `pillar-small` | 192 | (-0.091, 0, -0.091) | (0.091, 0.756, 0.091) | Grey stone pillar with pointed cap, symmetric | `graveyard-colormap.png` |
| rubble | `rubble.obj` | Mini Dungeon `stones` | 496 | (-0.446, 0, -0.402) | (0.446, 0.454, 0.402) | Heap of grey stones, no front | `minidungeon-colormap.png` |
| brazier | `brazier.obj` | Graveyard Kit `fire-basket` | 392 | (-0.208, 0, -0.208) | (0.208, 0.168, 0.208) | Low green-bronze fire basket, symmetric. **No flame mesh**: add fire/glow in code. | `graveyard-colormap.png` |
| lantern | `lantern.obj` | Graveyard Kit `lantern-candle` | 448 | (-0.12, 0, -0.12) | (0.12, 0.388, 0.12) | Caged candle lantern, symmetric | `graveyard-colormap.png` |

### neon — `props/neon/`

The Prototype Kit pieces are mostly neutral grey, which suits emissive tinting
in code.

| Prop | File | Source | tris | bounds min | bounds max | Facing | Texture |
|---|---|---|---|---|---|---|---|
| pylon | `pylon.obj` | Prototype Kit `column-rounded` | 24 | (-0.1, 0, -0.1) | (0.1, 1.0, 0.1) | Thin rounded column, full wall height, symmetric | `prototype-colormap.png` |
| pillar | `pillar.obj` | Prototype Kit `column-triangle` | 16 | (-0.1, 0, -0.1) | (0.1, 1.0, 0.1) | Thin triangular column, full wall height | `prototype-colormap.png` |
| cube | `cube.obj` | Prototype Kit `crate-color` | 408 | (-0.25, 0, -0.25) | (0.25, 0.5, 0.25) | Open frame cube with a red frame, symmetric | `prototype-colormap.png` |
| antenna | `antenna.obj` | Space Kit `machine_wireless` | 174 | (-0.375, 0, -0.25) | (0.375, 0.6, 0.25) | Console block with two antenna masts. No strong front. | none (Kd colours) |
| beacon | `beacon.obj` | Space Station Kit `pipe-ring-colored` | 80 | (-0.173, 0, -0.2) | (0.173, 0.5, 0.2) | Short post with an orange collar, symmetric | `station-colormap.png` |

## Top-level legacy files (unchanged)

| File | Is | tris |
|---|---|---|
| `character.obj` | Blocky Characters `character-a` (same mesh as `characters/character-a.obj`) | 72 |
| `weapon.obj` | Blaster Kit `blaster-a` | 880 |
| `bullet.obj` | Blaster Kit `bullet-foam` | 56 |
