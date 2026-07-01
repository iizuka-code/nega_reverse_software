# Editing Requirements v1

## Scope
This document defines the v1 editing-control requirements.

Included:
- ExposureAdjust
- WhiteBalanceAdjust
- ContrastAdjust

Excluded:
- BrightnessAdjust
- ToneRangesAdjust
- ToneCurveAdjust
- RenderingAdjust
- SaturationAdjust
- ColorBalanceAdjust
- Regional controls
- Batch / Roll controls

## Common Rules
- All v1 controls are global edits applied uniformly to a single image.
- All v1 controls belong to the editing layer, not the conversion foundation.
- Default behavior must remain fully no-op.
- `None` means the stage is disabled.
- `Some(neutral)` means the stage is enabled but visually neutral.
- v1 does not introduce local edit, masking, roll-level logic, preset logic, or dataset behavior changes.

## ExposureAdjust
- purpose:
  - Apply a relative exposure trim to the positive working image after auto-exposure has established the baseline.
- input meaning:
  - `ev: f32`
  - Positive values brighten the image.
  - Negative values darken the image.
  - The control is defined as a relative EV-style adjustment, not as a replacement for auto-exposure.
- neutral / default:
  - Neutral value is `0.0`.
  - Default config is `None`.
- stage position:
  - After `auto_expose`
  - Before `WhiteBalanceAdjust`
- non-goals:
  - Replacing or bypassing auto-exposure
  - Per-channel exposure control
  - Highlight recovery or highlight protection logic
  - Region-based exposure adjustment

## WhiteBalanceAdjust
- purpose:
  - Apply a global white-balance correction to the positive working image after exposure has been established.
- input meaning:
  - `temp: f32`
  - `tint: f32`
  - Positive / negative direction is defined by the internal editing model and should remain stable once implemented.
  - This control is a global post-conversion white-balance adjustment, not a pre-conversion sampling step.
- neutral / default:
  - Neutral value is `temp = 0.0`, `tint = 0.0`.
  - Default config is `None`.
- stage position:
  - After `ExposureAdjust`
  - Before `ContrastAdjust`
- non-goals:
  - Region-specific white balance
  - Film-border sampling logic
  - Stock-specific color presets
  - Advanced color-balance editing beyond a basic global WB model

## ContrastAdjust
- purpose:
  - Adjust the overall tonal separation / contrast of the positive working image after exposure and white balance have been established.
- input meaning:
  - `amount: f32`
  - Positive values increase contrast.
  - Negative values reduce contrast.
  - This is a global contrast control, not a full curve editor.
- neutral / default:
  - Neutral value is `0.0`.
  - Default config is `None`.
- stage position:
  - After `WhiteBalanceAdjust`
  - Before future tone-range or tone-curve controls
- non-goals:
  - Direct black-point / white-point editing
  - Full tone-curve editing
  - Highlight/shadow split control
  - Local contrast / clarity / texture adjustments

## Initial v1 Stage Order
The initial intended v1 editing order is:

1. `ExposureAdjust`
2. `WhiteBalanceAdjust`
3. `ContrastAdjust`

Conceptually, the full pipeline becomes:

1. prep
2. inversion / cap
3. auto-exposure
4. ExposureAdjust
5. conversion-stage white-balance normalization
6. WhiteBalanceAdjust
7. ContrastAdjust
8. optional metrics

Clarification:
- conversion-stage white-balance normalization still runs before editing-layer `WhiteBalanceAdjust`
- `WhiteBalanceAdjust` is an editing trim applied after that normalization, not a replacement for it

## Validation Expectations
For each v1 control, implementation must preserve the following expectations:

- `EditingConfig::default()` must remain fully no-op.
- Existing conversion behavior must remain unchanged when all v1 controls are disabled.
- Dataset schema and dataset event behavior must remain unchanged.
- CLI behavior must remain unchanged unless explicitly extended in a later step.
- Timing semantics must remain stable unless intentionally revised.

## Open Questions
The following points are intentionally left open for later refinement:

- Exact numeric range and clamp behavior for each control
- Exact mathematical implementation of ContrastAdjust
- Whether WhiteBalanceAdjust should operate in RGB, LMS, Lab-like, or another internal domain
- Whether future versions should allow ExposureAdjust override semantics in addition to relative trim semantics

## Current Conclusion
v1 editing should begin with three global controls:

- ExposureAdjust
- WhiteBalanceAdjust
- ContrastAdjust

These controls are not intended to match the full long-term editing system.
They are intended to define the minimum safe semantic core for future expansion.

- `temp` and `tint` are stable control identifiers only; user-visible scale and sign behavior are not yet defined.

- `amount` is a stable control identifier and direction only; scale, pivot, and response curve remain implementation-defined.
