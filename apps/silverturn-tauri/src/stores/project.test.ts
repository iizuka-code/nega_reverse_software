import { describe, expect, it } from "vitest";
import {
  projectExportSettingsToSession,
  projectRecipesToMaps,
  sessionExportSettingsToProject,
} from "./project";

describe("project state helpers", () => {
  it("maps loaded project recipes into UI lookup maps", () => {
    const maps = projectRecipesToMaps([
      {
        imageId: 2,
        exposure: 0.5,
        negativeInversion: true,
        imageRegion: { x: 0.1, y: 0.2, width: 0.7, height: 0.6 },
        baseRegion: { x: 0, y: 0, width: 0.08, height: 1 },
        colorMixMatrix: [[1, -0.1, 0], [0, 1, -0.2], [-0.3, 0, 1]],
        renderPreset: "lab_soft",
        wbDensityPolicy: "add_density",
        cloneSource: { x: 0.1, y: 0.2 },
        retouchOperations: [
          {
            id: 9,
            imageId: 2,
            kind: "clone",
            source: { x: 0.1, y: 0.2 },
            target: { x: 0.4, y: 0.6 },
            radius: 0.08,
            feather: 0.2,
            opacity: 0.9,
            enabled: true,
          },
        ],
      },
    ]);

    expect(maps.exposureByImageId[2]).toBe(0.5);
    expect(maps.negativeInversionByImageId[2]).toBe(true);
    expect(maps.imageRegionByImageId[2]).toEqual({ x: 0.1, y: 0.2, width: 0.7, height: 0.6 });
    expect(maps.baseRegionByImageId[2]).toEqual({ x: 0, y: 0, width: 0.08, height: 1 });
    expect(maps.colorMixMatrixByImageId[2]).toEqual([
      [1, -0.1, 0],
      [0, 1, -0.2],
      [-0.3, 0, 1],
    ]);
    expect(maps.renderPresetByImageId[2]).toBe("lab_soft");
    expect(maps.wbDensityPolicyByImageId[2]).toBe("add_density");
    expect(maps.cloneSources[2]).toEqual({ x: 0.1, y: 0.2 });
    expect(maps.retouchOperationsByImageId[2]).toHaveLength(1);
  });

  it("fills sliceB parity defaults for old project recipes", () => {
    const maps = projectRecipesToMaps([
      {
        imageId: 4,
        exposure: 0,
        negativeInversion: false,
        imageRegion: null,
        baseRegion: null,
        colorMixMatrix: [[1, 0, 0], [0, 1, 0], [0, 0, 1]],
        cloneSource: null,
        retouchOperations: [],
      },
    ]);

    expect(maps.renderPresetByImageId[4]).toBe("standard");
    expect(maps.wbDensityPolicyByImageId[4]).toBe("neutral_density");
  });

  it("normalizes project export settings scope", () => {
    const fallback = {
      scope: "all" as const,
      outputDir: "exports",
      format: "png",
      quality: 90,
      resolutionMode: "original" as const,
      resize: null,
    };

    const loaded = projectExportSettingsToSession(
      { scope: "unknown", outputDir: "out", format: "jpg", quality: 80, resolutionMode: "high", resize: null },
      fallback,
    );

    expect(loaded.scope).toBe("all");
    expect(loaded.resolutionMode).toBe("high");
  });

  it("serializes session export settings for project save", () => {
    expect(
      sessionExportSettingsToProject({
        scope: "selected",
        outputDir: "exports",
        format: "tiff",
        quality: null,
        resolutionMode: "medium",
        resize: null,
      }),
    ).toEqual({
      scope: "selected",
      outputDir: "exports",
      format: "tiff",
      quality: null,
      resolutionMode: "medium",
      resize: null,
    });
  });
});

