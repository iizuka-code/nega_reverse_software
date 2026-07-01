# Editing System Map v0.1

## Purpose
This document defines the overall editing-system structure for the Rust-based film negative conversion software.

The goal is not to implement every editing feature immediately, but to define an editing architecture that can grow over time toward NLP / Capture One class capability.

The important point is not just listing feature names, but separating features by **role**, **layer**, and **scope**.

---

## Core Principles
- `silverturn-core` is responsible for the negative -> stable positive working image conversion foundation.
- Editing features are added **after** that conversion foundation.
- The system starts with **global edit** only.
- Global edit means an edit applied uniformly to a single image as a whole.
- Global edit is different from batch edit.
- Local edit, masks, AI edit, and preset UI are later-stage concerns.
- Early implementations must preserve a fully no-op default path.
- Conversion logic and editing logic must remain conceptually separate.

---

## Overall Processing Layers

### 1. Conversion Foundation
This layer is responsible for turning a negative scan into a stable positive working image.

- prep
- inversion / cap
- auto-exposure

This layer is not treated as user editing.

---

### 2. Editing Layer
Everything after the conversion foundation belongs to editing.

- Base Controls
- Tone Range Controls
- Tone Curve / Clip Controls
- Rendering / Look Controls
- Color Controls
- Regional Controls (future)
- Batch / Roll Controls (future)

---

## Editing Layer Categories

# 1. Base Controls
This is the minimum editing core.
This should be the first implementation target.

### Candidate features
- `ExposureAdjust`
- `ContrastAdjust`
- `WhiteBalanceAdjust`

### Role
- Fine-tune overall brightness baseline
- Correct overall color balance
- Adjust overall tonal strength

### Positioning
This layer is the minimum set needed to make the converted image practically usable.

---

# 2. Tone Range Controls
This layer adjusts different tonal regions of the image separately.

### Candidate features
- `ToneRangesAdjust`
  - `lights`
  - `darks`
  - `whites`
  - `blacks`

### Role
- Go beyond a simple highlight/shadow split
- Allow more refined tonal shaping than a single contrast control
- Make it possible to push the image toward a more finished result

### Note
A simple 2-axis `HighlightShadowAdjust` is likely too coarse for the long-term target.
Long-term, `ToneRangesAdjust` is the better structure.

---

# 3. Tone Curve / Clip Controls
This layer shapes the tone curve itself, including clipping feel and highlight/shadow softness.

### Candidate features
- `ToneCurveAdjust`
  - `white_clip`
  - `black_clip`
  - `soft_highs`
  - `soft_lows`

### Role
- Control the feel of highlight clipping and shadow crushing
- Soften shoulder / toe behavior
- Produce tonal character that cannot be expressed by simple contrast alone

### Note
This is a separate category from tone-range editing.
Conceptually, this is about **tone-curve behavior**.

---

# 4. Rendering / Look Controls
This layer defines overall rendering character / image look.

### Candidate features
- `RenderingAdjust`
  - `tone_profile`
  - `glow`
  - `fade`

### Role
- Allow different visual character even when exposure and WB are similar
- Introduce rendering direction / look decisions
- Separate image “look” from basic conversion

### Note
This layer introduces higher-level rendering intent.
It should not be rushed into the first implementation stage.

---

# 5. Color Controls
This layer handles global color balance and color intensity.

### Candidate features
- `ColorBalanceAdjust`
- `SaturationAdjust`

### Future candidates
- `VibranceAdjust`
- `HslAdjust`
- `LabColorAdjust`

### Role
- Correct color bias not fully handled by WB alone
- Adjust global color intensity
- Eventually support more advanced color editing models

### Note
A narrow `ColorCastAdjust` concept is likely insufficient long-term.
It is better to think in terms of `ColorBalanceAdjust` and `SaturationAdjust`.

---

# 6. Regional Controls
This layer applies different tone/color behavior to different tonal regions.
This is a future-stage feature.

### Candidate features
- `RegionWhiteBalanceAdjust`
  - `mids`
  - `highs`
  - `shadows`

### Role
- Warm only highlights
- Suppress cast only in shadows
- Adjust mids separately from the rest of the image

### Note
This is more advanced than pure global edit, but still simpler than full local masking.
Not a v1 target.

---

# 7. Batch / Roll Controls
This layer handles consistency and shared behavior across multiple frames or rolls.
This is also a future-stage feature.

### Candidate features
- `BatchAdjust`
- `RollConsistencyAdjust`
- `PresetAdjust`
- `StockAwareAdjust`

### Role
- Keep frames within a roll visually consistent
- Apply the same look across multiple images
- Save/reuse presets or profiles
- Eventually connect to dataset / learning-assisted workflows

### Note
This is orthogonal to global edit.
It is about multiple images / rolls / reusable settings, not a single-frame whole-image adjustment.

---

## Terminology

### Global Edit
An edit applied uniformly to one image as a whole.

Examples:
- Raise exposure globally
- Warm the white balance globally
- Increase saturation globally

### Batch Edit
Applying the same settings to multiple images.
This is different from global edit.

### Local Edit
Applying edits only to part of the image.

Examples:
- Darken only the sky
- Brighten only a face
- Correct cast only in one corner

This project should build global edit first.

---

## v1 / v2 / v3 Roadmap

# v1
## Goal
Introduce the minimum safe set of global-edit controls after conversion.

## Target features
- `ExposureAdjust`
- `ContrastAdjust`
- `WhiteBalanceAdjust`

## What this stage should do
- Fix semantic meaning for each control
- Fix stage order in the pipeline
- Preserve a fully no-op default path
- Prioritize safe single-image behavior

## What this stage should not do
- ToneRanges
- ToneCurve / Clip
- Rendering / Look
- HSL / Lab color editing
- Regional controls
- Batch / Roll controls
- Preset system
- Full dataset recording design

---

# v2
## Goal
Raise global editing from “basic” to “practical finishing quality”.

## Target features
- `ToneRangesAdjust`
- `ToneCurveAdjust`
- `SaturationAdjust`
- `ColorBalanceAdjust`
- `RenderingAdjust`

## Expected outcome
- Refine different tonal regions independently
- Shape clipping / curve character
- Push color intensity and color balance further
- Move from “convertable” to “finishable”

---

# v3
## Goal
Extend toward NLP / Capture One class higher-level editing capability.

## Target features
- `RegionWhiteBalanceAdjust`
- `HslAdjust` / `LabColorAdjust`
- `BatchAdjust`
- `RollConsistencyAdjust`
- `PresetAdjust`
- `StockAwareAdjust`
- Dataset / learning-assisted integration

## Expected outcome
- Improve frame-to-frame consistency
- Support roll-level editing workflows
- Enable more advanced tone/color refinement
- Provide a bridge toward future dataset / AI-assisted systems

---

## Initial Priority Order
The first controls whose requirements should be defined are:

1. `ExposureAdjust`
2. `WhiteBalanceAdjust`
3. `ContrastAdjust`

Then:

4. `ToneRangesAdjust`
5. `ToneCurveAdjust`
6. `SaturationAdjust`
7. `ColorBalanceAdjust`
8. `RenderingAdjust`

---

## Design Rules

### Rule 1
Do not mix conversion logic and editing logic.
Everything through auto-exposure belongs to the conversion foundation.
Editing begins after that.

### Rule 2
Default behavior must remain fully no-op.

### Rule 3
`None` means stage disabled.
`Some(neutral)` means enabled but visually neutral.
This distinction matters for future dataset / UI / preset semantics.

### Rule 4
Do not copy all NLP / Capture One features immediately.
The long-term target can be high-end, but implementation should proceed in small safe steps.

### Rule 5
v1 is not a “cheap simplified version”.
v1 is the stage where the core semantics of a long-term high-end editing system are defined safely.

---

## Current Conclusion
The editing system should be designed so that it can eventually grow into the following layers:

- Base Controls
- Tone Range Controls
- Tone Curve / Clip Controls
- Rendering / Look Controls
- Color Controls
- Regional Controls
- Batch / Roll Controls

However, implementation should proceed step by step, starting with Base Controls as the v1 core.

---

## Next Step
Next, define the per-feature requirements for the following v1 controls:

- `ExposureAdjust`
- `WhiteBalanceAdjust`
- `ContrastAdjust`

For each feature, define at minimum:

- purpose
- input meaning
- neutral / default
- stage position
- non-goals

Only after that should implementation begin.