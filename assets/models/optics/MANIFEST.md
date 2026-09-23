# Optics manifest

Weapon sights for aim-down-sights (ADS). Each is Wavefront OBJ + MTL with
flat `Kd` colours and no texture. All three come from Pichuliru's
**CC0 Flat Gun Attachments** pack, downloaded as GLB from poly.pizza and
converted. `../CREDITS.md` ("Optics") has the source, licence and changes for
each file.

**Conventions (measured, true for every file below):**

- **Units are metres** at real-world size. They are not Kenney blaster units.
  Kenney's units are close to metres for the long guns (the railgun is 1.31
  long), but the pistol is about twice real size, so scale per weapon.
- **+Y up. The length runs along Z. The objective or front is toward -Z and
  the eye is toward +Z**, the same as the weapons, whose muzzles are at -Z.
  We checked this for each model: the open-reflex window is at the front; the
  holographic's emitter housing sticks out at the front; the scope's large
  objective bell is at -Z and its smaller eyepiece is at +Z.
- **Origin:** y = 0 is the bottom of the rail clamp, where the sight sits on
  the gun. x = 0 is the lens centreline, which is also the sight's centreline.
  The side knobs make the x bounds a little asymmetric. z = 0 is the middle of
  the bounding box along its length.
- Every file has up to three `g` groups, so `obj::load_groups` can split them:
  - `body`: everything opaque.
  - `lens`: the glass, using material `lens` (`Kd 0.55 0.75 0.8`, `d 0.35`).
    Each lens surface is a single-sided face. The front surface faces -Z and
    the rear surface faces +Z. The renderer should skip it, blend it or tint
    it; drawn opaque, it hides the reticle.
  - `reticle`: the aim mark that the source model draws inside the sight,
    using material `reticle`. It faces +Z, toward the eye, and is
    single-sided. Hide this group if the renderer draws its own reticle.
- No `vn` and no `vt`: `obj.rs` shades every face flat from its winding
  (counter-clockwise from the outside, checked against the source GLB's
  normals). Plain `v x y z` lines.
- tris = triangle count; every face is a triangle.

## Files

| Role | File | Source model | tris (body / lens / reticle) | bounds min | bounds max | size x · y · z (m) |
|---|---|---|---|---|---|---|
| red dot (open reflex) | `red-dot.obj` | "Reflex Sight" | 190 (174 / 4 / 12) | (-0.0341, 0, -0.0285) | (0.0277, 0.0418, 0.0285) | 0.062 · 0.042 · **0.057** |
| holographic | `holographic.obj` | "Holographic" | 408 (378 / 4 / 26) | (-0.0305, 0, -0.0381) | (0.0165, 0.0588, 0.0381) | 0.047 · 0.059 · **0.076** |
| sniper scope | `sniper-scope.obj` | "Rifle Scope" | 910 (828 / 12 / 70) | (-0.0274, 0, -0.1500) | (0.0270, 0.0706, 0.1500) | 0.054 · 0.071 · **0.300** |

The red dot and holographic are at the source's own size. The source already
used real-world metres; we measured it and did not rescale. The scope was
0.358 m long and was scaled uniformly by **0.8377** to 0.300 m.

## Sight axes

The sight axis is the line the eye looks down. In every file it runs
**parallel to Z at x = 0**, so a single height gives it. To line up the sight,
put the camera on this line, behind the +Z end, looking toward -Z. Draw a
reticle at the listed point, or anywhere on the line.

### `red-dot.obj`: open reflex (RMR style)

- **Sight axis: x = 0, y = 0.0288.** This passes through the centre of the
  modelled dot.
- Reticle point: **(0, 0.0288, -0.0162)**. The `reticle` group is a small red
  dot with two side ticks, 7.4 mm wide (x ±0.0037, y 0.0267 to 0.0308),
  inside the glass.
- Lens (`lens`): a rectangular window 29.2 mm wide and 19.8 mm tall
  (half-extents 0.0146 x 0.0099), centred on (0, 0.0284). The front face is at
  z = -0.0234 and the rear face is at z = -0.0086. The window centre is 0.4 mm
  below the dot.
- The red strip on the flat deck under and behind the window is the emitter
  area: y = 0.0193, x ±0.0122, z = -0.0168 to +0.0075. It is in `body`,
  material `red`.

### `holographic.obj`: box with a window (EOTech style)

- **Sight axis: x = 0, y = 0.0452.** This passes through the centre of the
  modelled ring and dot.
- Reticle point: **(0, 0.0452, 0.0130)**. The `reticle` group is a ring
  (outer radius 0.0044) with a centre dot, coloured blue as in the source. It
  sits between the two glass faces.
- Lens (`lens`): a rectangular window 23.8 mm wide and 21.6 mm tall
  (half-extents 0.0119 x 0.0108), centred on (0, 0.0443). The front face is at
  z = 0.0001 and the rear face is at z = 0.0272. The window centre is 0.9 mm
  below the reticle.
- The glass window is in the rear half of the sight. A pointed housing sticks
  out at the front (-Z), below the window line.

### `sniper-scope.obj`: rifle scope, for the railgun

- **Sight axis: x = 0, y = 0.0421.** This passes through the centres of both
  lenses.
- **Rear lens (eyepiece): centre (0, 0.0421, 0.1377), radius 0.0127** (a
  regular octagon: circumradius 0.0127, inradius 0.0117). It faces +Z.
- Front lens (objective): centre (0, 0.0421, -0.1230), radius 0.0202
  (circumradius; inradius 0.0187). It faces -Z.
- Reticle: the `reticle` group is a black crosshair with mil-dot ticks in the
  plane z = 0.0349. It spans x ±0.0129 and y 0.0291 to 0.0544, and its centre
  is within 0.3 mm of the axis. It faces +Z.
- A blue ring (material `blue`) sits just in front of the eyepiece, at
  z = 0.109 to 0.119. Two ring mounts reach down to y = 0: one at
  z ≈ -0.028 to -0.010 and one at z ≈ +0.055 to +0.073.

## Colours

The source uses Pichuliru's flat palette in linear RGB. Its near-black greys
would render as a solid black silhouette under `obj.rs`'s fake light, so we
lifted them:

| MTL material | Source material | Kd (sRGB) |
|---|---|---|
| `black` | `M_PCL_Flat_Black` (linear 0.0037) | 0.10 0.10 0.11 |
| `black_light` | `M_PCL_Flat_Black_Lighter` (linear 0.0097) | 0.16 0.16 0.17 |
| `grey_dark` | `M_PCL_Flat_Grey_Darker` (linear 0.033), scope only | 0.26 0.26 0.27 |
| `red` / `reticle` (red dot) | `M_PCL_Flat_Red.Brick`, linear to sRGB | 0.698 0.133 0.133 |
| `blue` / `reticle` (holo) | `M_PCL_Flat_Blue.Cerulean`, linear to sRGB | 0.165 0.322 0.745 |
| `reticle` (scope) | `M_PCL_Flat_Black`, lifted as above | 0.10 0.10 0.11 |
| `lens` | `M_PCL_Flat_Glass` (grey 0.5) | 0.55 0.75 0.80, `d 0.35` |

## Considered and not used

- Kenney Blaster Kit 2.1 `scope-small`, `scope-large-a` and `scope-large-b`
  (CC0) closely match the weapons' style (purple, textured with the same
  `colormap.png`). They are only tubes: they have no separate glass, no
  reticle and no box or holographic shape. They are 0.28 and 0.44 kit units
  long.
- Pichuliru's other sights in the same pack (all CC0 on poly.pizza):
  - "Holographic Sight": its glass sits inside the body below the window, so
    the window has no glass.
  - "Red Dot": 0.080 m long.
  - "Red Dot Sight" (a tube style) and "Reflex".
  - "Scope": 0.292 m, a low-power variable optic (LPVO) with a larger
    eyepiece than objective.
  - "Magnified" and "Magnified Sight".
