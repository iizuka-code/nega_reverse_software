# Current Status

## Repo
- Path: C:\Users\staff\Desktop\ConvertCodex
- Branch: chore/move-project-to-convertcodex

## Current Goal
Add coarse internal stage timing inside the core conversion pipeline to break down convert_ms.

## Latest Measured Result
- Input: C:\Users\staff\Desktop\ConvertOutput\TestExcute\TestRaw\DSCF9922.tif
- load_ms=345
- convert_ms=6701
- export_prep_ms=245
- write_ms=141
- other_ms=13
- total_ms=7447

## Current Constraints
- measurement only
- no optimization yet
- do not intentionally change image pixels
- do not intentionally change conversion behavior
- do not change dataset schema or dataset event behavior
- avoid broad refactors

## Next Step
Implement coarse internal stage timing inside silverturn-core pipeline.

## Next Candidate
editing parameter structure design.

## Reopen Commands
```powershell
cd C:\Users\staff\Desktop\ConvertCodex
pwd
git rev-parse --show-toplevel
git branch --show-current
cargo check

# Current Status

## Repo
- Path: C:\Users\staff\Desktop\ConvertCodex
- Branch: chore/move-project-to-convertcodex

## Overall Direction
This project is being developed in two parallel tracks:
1. build a stable, maintainable, measurable Rust-based film negative conversion core
2. gradually turn it into a practical film inversion and editing tool that can be used in real digitization work

Negative Lab Pro is a reference point for editing experience and practical usability, but this project should follow its own architecture and workflow.

## Current Position
The project is currently in the measurement and architecture phase.
The immediate focus is to break down `convert_ms` inside the core pipeline so the real bottlenecks are visible before optimization starts.

At the same time, the long-term direction is not just “a converter that works,” but “a film inversion tool with editing controls that is good enough for real lab work.”

## What Is Already Done
- Claude prototype frozen
- RAW support made optional by default
- TIFF I/O moved into `silverturn-io`
- minimal `silverturn-app` boundary added
- `silverturn-vision` and `silverturn-dataset` contract crates added
- dataset seam added
- expensive diagnostics reduced in normal runs
- overall timing added
- run directory management added

## What We Are Doing Now
We are adding coarse internal stage timing inside the core pipeline to break down `convert_ms` and identify which parts of the conversion path are actually expensive.

This is measurement only.
No optimization has started yet.

This work is also part of the larger goal of making the software usable for real film digitization work, where editing quality and repeatable control matter.

## Next Steps
- add coarse stage timing inside `silverturn-core`
- run `cargo check`
- run `cargo test`
- run a release test and inspect the timing breakdown
- identify the dominant internal stage
- after that, define the minimum practical editing feature set to prioritize next

## Expected Internal Stage Boundaries
- prep / base-removal
- inversion / cap
- auto-exposure
- white balance
- optional metrics

## Latest Measured Result
- Input: C:\Users\staff\Desktop\ConvertOutput\TestExcute\TestRaw\DSCF9922.tif
- load_ms=345
- convert_ms=6701
- export_prep_ms=245
- write_ms=141
- other_ms=13
- total_ms=7447

## Interpretation
- `convert_ms` is the dominant cost
- I/O is not currently the main bottleneck
- the next correct step is internal stage timing
- optimization should wait until measurement is clearer

## Practical Editing Direction
After the current timing work, the project should increasingly prioritize practical editing functionality for film inversion.

The first editing features to clarify and eventually strengthen are:
- exposure control
- white balance control
- contrast control
- highlight / shadow control
- color cast correction
- reusable presets or parameter sets

The goal is not only clean architecture, but a tool that can produce usable real-world digitization results.

## Rules To Keep
- do not intentionally change image pixels during timing work
- do not intentionally change conversion behavior during timing work
- do not change dataset schema or dataset event behavior
- avoid broad refactors
- keep patches small and reviewable
- measure first, optimize later

## Reopen Commands
```powershell
cd C:\Users\staff\Desktop\ConvertCodex
pwd
git rev-parse --show-toplevel
git branch --show-current
cargo check

## Editing Structure Direction
Editing features should be introduced as separate adjustment stages so they can be added, changed, disabled, or removed later without forcing a broad refactor.

Planned first-stage editing units:
- ExposureAdjust
- WhiteBalanceAdjust
- ContrastAdjust
- HighlightShadowAdjust
- ColorCastAdjust

See also: docs/editing_system_map.md

For v1, the active requirement scope is limited to ExposureAdjust, WhiteBalanceAdjust, and ContrastAdjust.
Other editing units currently present in the parameter scaffold remain future candidates and are not part of v1 implementation scope.