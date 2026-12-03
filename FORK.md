# Mandy: richard glutes' fork

A fork of [Mandy](https://github.com/ProjectLeonida/mandy) (archived v1, `f37c4a87d`) with a body-shape mod, more
F4 menu items, and DLSS fixes. Everything here is source; build it the same way as upstream Mandy (see
`README.md` and `d3d12/README.md`). No game files, saves, NVIDIA SDK files or other binaries are included.

Licence: GPL-3.0, the same as upstream (`LICENSE`). If you share a build, share its source too.

## What's added

### Body shapes (F4 > World)
Women's breast and butt shape through the female skeleton's own bones. On by default; `LEONIDA_BODY_SHAPES=0`
starts with it off.

- **Live.** Each shaped bone's per-character track flag is cleared, so every character reads the bone from the
  skeleton every frame (as the root bone does): moving a slider changes everyone on screen at once.
- **From the first load.** The female skeleton is shaped as it streams in through DirectStorage, before the game
  builds anyone from it.
- **Sliders:** Breast size, Height, Width, Projection (lower is rounder), Fullness, Upper / Lower fullness,
  Cleavage (cm toward the middle), Lift (cm up), Butt size, **Clothes fit** (how far tops follow bigger breasts:
  the bones between, beside and above the breasts move with them), and an Exact values toggle.
- Defaults: size 2.0, height 1.2, width 1.2, projection 0.8, fullness 1.0, cleavage 5 cm, lift 2.5 cm,
  butt 1.7, fit 1.0.
- The 596-bone skeleton is the female one; the 560-bone "Male skeleton" toggle is off by default.
- Every woman gets exactly these values: the game's own per-woman size variation for the shaped bones is gone.

### More F4 menu items
- Player: invisible, no ragdoll, unlimited stamina, fast run, **Player size / height**, add money to the bank
  account ($1k / $10k / $100k, capped by `LEONIDA_MONEY_MAX`, default 14 000).
- Weapons: no reload. World: moon gravity, no traffic, no pedestrians, no random police, rebuild characters.
- The game-actions system has to be on: `LEONIDA_GAME_ACTIONS=1`.

### Graphics
- DLSS camera jitter as VictorEZ handles it (`LEONIDA_DLSS_JITTER_SIGN=1`, `LEONIDA_DLSS_MV_JITTERED=0`): no
  camera shake.
- Frame generation keeps running while the window isn't in front (`LEONIDA_FRAMEGEN_UNFOCUSED=1`), no resets
  for presents without a fresh upscale (`LEONIDA_FG_RESET_STALE=0`).
- Masked pipeline twins built in the background (`LEONIDA_MASKED_WAIT=0`): no 1-2 s freezes.
- `LEONIDA_DLSS_PRESET=M` picks NVIDIA's newer upscaling model.
- An F1 toggle for DLSS neural rendering ("DLSS 5", NGX feature 18). It needs an NVIDIA-signed
  `nvngx_dlssnr.dll` in `LEONIDA_DLSS_NR_DIR`; with none, it logs that and turns itself off.

### Diagnostics (off unless switched on)
`LEONIDA_BODY_TRACE=1` (which game code reads the skeleton's bones), the morph probe, and the shown-frames log.

## Settings that worked well (Series S profile, DLSS quality, frame generation 3x)
```
LEONIDA_GAME_ACTIONS=1  LEONIDA_DLSS_JITTER_SIGN=1  LEONIDA_DLSS_MV_JITTERED=0  LEONIDA_FG_RESET_STALE=0
LEONIDA_FRAMEGEN_UNFOCUSED=1  LEONIDA_MASKED_WAIT=0  LEONIDA_BAKE_TEXTURES_MS=0  LEONIDA_PIPELINE_WORKERS=3
LEONIDA_SCREEN_WAIT_MS=0  LEONIDA_FG_LIMIT_FPS=90
```

## Known issues
- Graphics-device-lost crashes about 20-60 minutes in were seen with body shapes on; the cause isn't proven.
- The menu's game items use natives from ScriptHook VI's NativeDB (CC BY 4.0) that weren't all checked against
  this build: some may do nothing.
