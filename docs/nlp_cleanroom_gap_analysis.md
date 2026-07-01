# Negative Lab Pro vs SilverTurn Clean-Room Gap Analysis

Date: 2026-06-09

## Scope and IP Boundary

The provided `nlp_decompile.zip` was not opened or inspected. It appears to be decompiled source for
a third-party commercial Lightroom Classic plug-in. SilverTurn must not copy proprietary source,
private formulas, tables, names used as code identifiers, or implementation structure from that
archive.

This document is a clean-room comparison based on:

- SilverTurn's current backend-owned RAW/proxy/render/export implementation.
- Public Negative Lab Pro documentation:
  - https://www.negativelabpro.com/guide/basics/
  - https://www.negativelabpro.com/

The goal is not to clone Negative Lab Pro. The goal is to identify product/workflow gaps and define
SilverTurn-native slices that improve film-negative conversion quality and usability.

## High-Level Difference

SilverTurn currently has a technically strong source/processed split, RAW proxy path, D3D12 GPU
diagnostics, region-density inversion, processed preview cache, and full-resolution export replay.
Its weaker area is the user-facing film rendering model after inversion: tonal starting points,
film-oriented white-balance behavior, tonal-region color controls, and scanner-like tone profiles.

Negative Lab Pro's public documentation emphasizes:

- Non-destructive work against the original negative.
- Initial conversion that analyzes pixels, color channels, color correction, and tone curve.
- Named tone profiles, including lab-like, linear, and cinematic starting points.
- Film-specific Temp/Tint behavior, plus automatic/static WB options.
- Separate color controls for main, mids, highs, and shadows.
- Engine settings that affect curve points, color-vs-tone order, and WB density behavior.
- Positive-copy export options for downstream editing.

## Current SilverTurn Strengths

| Area | Current SilverTurn state |
|---|---|
| Source/processed separation | Strong. Source preview does not run inversion or edits. |
| RAW handling | LibRaw-backed RAW builds plus D3D12 Bayer proxy for supported layouts. |
| GPU proof | D3D12 selected/actual adapter, LUID, timestamp, and fallback diagnostics exist. |
| Export correctness | Export reopens original source and replays the same backend stages. |
| Batch behavior | Inversion button can process loaded set and cache processed previews. |
| Region-density inversion | Has film-base sampling, density diagnostics, and render presets. |

## Gaps to Close

| Gap | Why it matters | SilverTurn-safe implementation direction |
|---|---|---|
| Named tone profiles are sparse | Users need a good visual starting point before manual sliders. | Add SilverTurn-native tone profile presets that map to existing render contrast, saturation, and tone-curve settings. |
| Film-specific WB is still simple | Film WB is not the same as ordinary digital WB; tonality can shift with color balance. | Add explicit WB behavior policies: neutral-density, add-density, subtract-density, and weighted tonal application. |
| No tonal-region color balance | Color casts often differ in shadows, mids, and highlights. | Add independent mids/highs/shadows color-balance stage after density mapping and before final sRGB. |
| Engine order is not user-selectable | Some workflows prefer color before tone to stabilize color while editing. | Add a render-engine setting that can run color-balance before or after tonal shaping, defaulting to colors-first. |
| Tone controls are limited | Exposure and global contrast are not enough for scanner-like output. | Add brightness/gamma, lights, darks, whites, blacks, soft highs, and soft lows as clean-room curve controls. |
| Positive-copy workflow is not explicit | Users may want a baked positive for editing in other apps. | Keep current export replay, but expose a clearer "positive copy" preset with bit depth, color space, naming, and sidecar behavior. |
| Per-roll defaults are thin | Users often want a consistent roll look. | Persist RollProfile + tone profile + WB policy as a roll preset and apply to loaded set only on explicit action. |

## Slice Plan

### Slice A: Clean-room tone profile presets

Status: implemented in this slice.

Add additional `RenderPreset` options that map to SilverTurn's own `PositiveRenderSettings`:

- `linear_flat`
- `linear_deep`
- `lab_soft`
- `lab_hard`
- `cinematic_flat`
- `cinematic_rich`

These are not copied formulas. They are named starting points using existing contrast, saturation,
tone curve, gamut, and output-transfer knobs.

### Slice B: WB density policy

Status: implemented in Slice NLP-B.

Add a `WhiteBalanceDensityPolicy` to region-density settings:

- `neutral_density`: color-balance changes do not intentionally alter luminance.
- `add_density`: yellow/magenta-like shifts darken slightly, print-like.
- `subtract_density`: yellow/magenta-like shifts brighten slightly, Lightroom-like.

The first implementation is CPU reference only for non-neutral policies. `neutral_density` keeps the
existing GPU production tail available. `add_density` and `subtract_density` deliberately skip the
GPU production tail and report a warning until D3D12/CUDA parity is added.

### Slice C: Tonal-region color balance

Add clean-room color controls:

- mids red/cyan, green/magenta, blue/yellow
- highs red/cyan, green/magenta, blue/yellow, range
- shadows red/cyan, green/magenta, blue/yellow, range

Apply these to linear positive data before final display/output transform. Add tests proving neutral
settings are identity and that each region mostly affects its intended luminance band.

### Slice D: Film tone curve controls

Add curve controls beyond global contrast:

- brightness/gamma
- lights
- darks
- whites
- blacks
- soft highs
- soft lows

This should be implemented as a small, documented tone-curve module with CPU reference tests before
GPU acceleration.

### Slice E: Engine order setting

Add `RenderPipelineOrder`:

- `colors_first` default
- `tones_first` compatibility/diagnostic

Tests should verify that the order is part of cache keys and diagnostics, and that the UI labels it
as a rendering preference rather than a source-decode setting.

### Slice F: Positive-copy export preset

Add a user-facing export preset that makes the current export replay rules obvious:

- source is reopened
- selected `ExportResolution` is honored
- output bit depth and color metadata are recorded
- sidecar records roll/profile/edit/gpu/fallback state

## Acceptance Criteria for the Whole Gap Closure

- No code from `nlp_decompile.zip` is read or copied.
- Each new feature is expressed in SilverTurn's public data model (`RollProfile`, `EditRecipe`,
  `RegionDensitySettings`, export spec, and diagnostics).
- Every new math stage has a CPU reference test.
- Preview/export parity is preserved.
- GPU paths either match CPU within tolerance or explicitly report fallback.
- UI wording avoids implying CUDA or any third-party algorithm is used where it is not.
