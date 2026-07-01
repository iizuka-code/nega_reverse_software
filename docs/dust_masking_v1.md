# Dust Masking V1

## Goal

Provide a first practical dust-detection pass for lab workflows without coupling the engine to a host application.

## Current Behavior

- `silverturn --dust-mask` runs a heuristic dust detector on the converted positive image.
- For each source image, the CLI writes:
  - `<run>_<name>_pos.tiff`
  - `<run>_<name>_dust_mask.tiff`
  - `<run>_<name>_dust_mask.xmp`
  - `<run>_<name>_dust_mask.json`
- The mask TIFF is white-on-black and padded slightly around each detected spot so manual cleanup is easier.
- The XMP sidecar embeds the same mask as base64 PNG under a custom `https://silverturn.local/ns/dust-mask/1.0/` namespace.
- The XMP `outputMode` is `legacy_plus_xmp`: TIFF and JSON outputs remain available, and XMP is added alongside them.
- The JSON sidecar records detector settings, candidate counts, spot rectangles, confidence, and polarity.

## Detection Strategy

- Use local luminance anomaly detection against a small neighborhood.
- Keep only compact connected components so edges and large scene structures are ignored.
- Dilate the retained components to produce a more usable retouching mask.

## Intended Workflow

- Review the positive TIFF as usual.
- Load the dust mask TIFF as a reference matte or overlay in downstream tools.
- Use the XMP sidecar when a workflow wants the mask and report bundled into a single metadata file.
- Use the JSON file when you need spot counts or bounding boxes for automation and QA.

## Limitations

- This is a host-neutral mask export, not a Lightroom, Camera Raw, or DaVinci native mask adapter yet.
- The detector is heuristic and may need per-lab tuning for different scanners, formats, and grain structures.
- Detection currently runs on the converted positive image rather than RAW-domain infrared or defect channels.
