# Tauri RAW Regression Checklist

This checklist is for the Tauri UI manual RAW pass. Keep it focused on whether the UI can load, fail, and report RAW handling honestly.

## Formats

Test one representative file for each group when available:

- RW2
- FFF
- ARW
- CR3
- CR2
- NEF
- RAF
- ORF
- DNG
- PNG / TIFF / JPEG control files

## Procedure

1. Launch the Tauri app.
2. Open a folder containing the test set.
3. Confirm the image list appears and unsupported/missing files are not silently hidden.
4. Select one file at a time.
5. Confirm the source preview appears before any inversion is applied.
6. If preview generation fails, confirm the preview pane and notification show a friendly error.
7. Press the explicit inversion button only after source preview is visible.
8. Confirm processed preview appears only after that explicit action.
9. Export one selected image with Original and one with Low resolution.
10. Confirm export status says the original source is replayed, not the preview/proxy.

## Expected Friendly Errors

- RAW support not compiled:
  - Message: このビルドはRAW読み込みに対応していません。
  - Guidance should mention using a RAW-capable build or converting to 16bit TIFF.
- Unsupported RAW/FFF variant:
  - Message: このRAWはまだ正しく読み込めません。
  - Guidance should mention that SilverTurn did not treat a thumbnail/preview as a successful body decode.

## Notes

- Set `SILVERTURN_RAW_TRACE=1` for decoder path logs when diagnosing RAW failures.
- Set `SILVERTURN_GPU_TRACE=1` only when GPU routing also needs investigation.
- A browser `localhost refused` page is not an acceptable RAW failure surface; the app should stay open and show an in-app error.
## Run Log: 2026-06-25 Supplied RW2/FFF Samples

Inputs:

- `C:\Users\windo\Downloads\2119_ota_#2204\2119_ota_#2204\IMG_0148.rw2`
- `C:\Users\windo\Downloads\2114_ota_#2202__mm kodak ultramax400：RICOH GR1V_\2114_ota_#2202__mm kodak ultramax400・啌ICOH GR1V_\繧ｷ繧吶Ι繝輔ｙ_0125.fff`

Observed current debug CLI result:

- `target\debug\silverturn.exe --input ...IMG_0148.rw2 --output tmp\silverturn_raw_probe_rw2 --export-resolution low --display-gamma --verbose`
- Failed before decode with `unsupported format: RAW support not compiled (enable the 'raw' feature)`.
- `cargo build -p silverturn-cli --features raw` fails because `rsraw-sys` does not support the MSVC target.
- `cargo build -p silverturn-cli --features libraw_vendor` fails because `libraw_rs_vendor` passes Unix-style flags such as `-Wno-deprecated-declarations` and `-pthread` to MSVC `cl.exe`.
- `cargo +stable-x86_64-pc-windows-gnu build -p silverturn-cli --features libraw_vendor` from the OneDrive/non-ASCII workspace fails in the GNU linker. Retrying with `CARGO_TARGET_DIR` under `%TEMP%` progressed through LibRaw but then stalled with only `cargo` remaining; the process was stopped.

Comparison with the known RAW-capable CLI:

- `silverturn-raw-remake-nlp-sliceB.exe` successfully exported the RW2 sample.
- RW2 output: `tmp\silverturn_raw_probe_old_rw2\run-001\run-001_IMG_0148_pos.tiff`, `6024x4016`.
- `silverturn-raw-remake-nlp-sliceB.exe` also exported the FFF sample, but the decode path used the TIFF/IFD preview body.
- FFF log: LibRaw detected a `11904x8842` Hasselblad body, while TIFF/IFD decode selected `1295x971`.
- FFF output: `tmp\silverturn_raw_probe_old_fff\run-001\run-001_繧ｷ繧吶Ι繝輔ｙ_0125_pos.tiff`, `1295x971`.

Conclusion:

- The supplied RW2 is valid and works in a RAW-enabled SilverTurn build.
- The supplied FFF is readable in the legacy RAW-enabled build only through the embedded TIFF/IFD preview path, so it still does not satisfy full-resolution FFF body decode.
- The current debug CLI/Tauri development path is not RAW-capable until the Windows RAW-enabled build path is restored. The next implementation slice should prioritize a reliable RAW-capable build from an ASCII workspace, then rerun this checklist against RW2 and FFF.
Additional build attempt:

- Retried from an ASCII-only temporary source copy at `%TEMP%\silverturn_raw_src_20260625_probe` with `CARGO_TARGET_DIR=%TEMP%\silverturn_raw_target_20260625_probe`.
- GNU build progressed through `rsraw-sys` and `libraw_rs_vendor`, but stalled after image dependency compilation with only `cargo` remaining and no `rustc`/`gcc` child process; the process was stopped.
- This confirms the next fix should provide a deterministic RAW-enabled Windows build script/path rather than relying on the normal workspace path.
Build path slice 2026-06-25:

- Added `scripts/build_raw_windows_gnu.ps1` as the canonical Windows RAW build entry point.
- The script forces the GNU toolchain, mirrors the repository into an ASCII work root, uses an ASCII Cargo target directory, and copies `silverturn-raw-current.exe`, `silverturn-ui-raw-current.exe`, or `silverturn-tauri-raw-current.exe` back to the selected output directory.
- Use `pwsh -File scripts/build_raw_windows_gnu.ps1 -Package Cli -Feature raw -Release` before rerunning the supplied RW2/FFF probes.
- In this Codex sandbox, direct RAW builds still stalled near the end of dependency compilation with only `cargo` remaining. The script documents and standardizes the required environment so the next slice can focus on the stall itself or run outside the sandboxed process host.

## Run Log: 2026-06-25 RAW GNU Release Build Success

Build command:

- `pwsh -NoProfile -File scripts\build_raw_windows_gnu.ps1 -Package Cli -Feature libraw_vendor -Release -WorkRoot C:\tmp\SilverTurnRawBuild2 -OutputDir D:\User\Codex_dev`
- `pwsh -NoProfile -File scripts\build_raw_windows_gnu.ps1 -Package Tauri -Feature libraw_vendor -Release -WorkRoot C:\tmp\SilverTurnRawTauriBuild2 -OutputDir D:\User\Codex_dev`

Artifacts:

- `D:\User\Codex_dev\silverturn-raw-current.exe` (`7,876,217` bytes, 2026-06-25 19:13:57)
- `D:\User\Codex_dev\silverturn-tauri-raw-current.exe` (`38,530,079` bytes, 2026-06-25 19:53:46)

Verification:

- RW2 input: `C:\Users\windo\Downloads\2119_ota_#2204\2119_ota_#2204\IMG_0148.rw2`
- RW2 output: `tmp\silverturn_raw_current_rw2\run-001\run-001_IMG_0148_pos.tiff`
- RW2 result: success, `6024x4016`, `145,155,654` bytes.
- FFF input: `C:\Users\windo\Downloads\2114_ota_#2202__mm kodak ultramax400：RICOH GR1V_\2114_ota_#2202__mm kodak ultramax400・啌ICOH GR1V_\繧ｷ繧吶Ι繝輔ｙ_0125.fff`
- FFF output: `tmp\silverturn_raw_current_fff\run-001\run-001_繧ｷ繧吶Ι繝輔ｙ_0125_pos.tiff`
- FFF result: command succeeded, but output remains `1295x971`; this is still preview/IFD-sized, not the full `11904x8842` FFF body path.

Conclusion:

- The Windows GNU RAW-capable build path is now working for the CLI and Tauri executable outputs.
- The supplied RW2 sample is confirmed to decode/export in the current RAW-capable build.
- FFF full-resolution body decode remains unresolved; the current build still behaves like the previous RAW-capable legacy build and produces the small preview-sized output.
