import type {
  CloneSourcesByImageId,
  ColorMixMatrix,
  ExportRequest,
  ImageId,
  ImageRect,
  ProjectEditRecipe,
  ProjectExportSettings,
  RenderPreset,
  RetouchOperationsByImageId,
  WbDensityPolicy,
} from "../types/domain";
import { createIdentityColorMixMatrix } from "./session";
import {
  DEFAULT_RENDER_PRESET as DEFAULT_RENDER_PRESET_VALUE,
  DEFAULT_WB_DENSITY_POLICY as DEFAULT_WB_DENSITY_POLICY_VALUE,
} from "../types/domain";

export type ProjectRecipeMaps = {
  exposureByImageId: Record<ImageId, number>;
  negativeInversionByImageId: Record<ImageId, boolean>;
  imageRegionByImageId: Record<ImageId, ImageRect>;
  baseRegionByImageId: Record<ImageId, ImageRect>;
  colorMixMatrixByImageId: Record<ImageId, ColorMixMatrix>;
  renderPresetByImageId: Record<ImageId, RenderPreset>;
  wbDensityPolicyByImageId: Record<ImageId, WbDensityPolicy>;
  cloneSources: CloneSourcesByImageId;
  retouchOperationsByImageId: RetouchOperationsByImageId;
};

export function projectRecipesToMaps(recipes: ProjectEditRecipe[]): ProjectRecipeMaps {
  const exposureByImageId: Record<ImageId, number> = {};
  const negativeInversionByImageId: Record<ImageId, boolean> = {};
  const imageRegionByImageId: Record<ImageId, ImageRect> = {};
  const baseRegionByImageId: Record<ImageId, ImageRect> = {};
  const colorMixMatrixByImageId: Record<ImageId, ColorMixMatrix> = {};
  const renderPresetByImageId: Record<ImageId, RenderPreset> = {};
  const wbDensityPolicyByImageId: Record<ImageId, WbDensityPolicy> = {};
  const cloneSources: CloneSourcesByImageId = {};
  const retouchOperationsByImageId: RetouchOperationsByImageId = {};
  for (const recipe of recipes) {
    exposureByImageId[recipe.imageId] = recipe.exposure;
    negativeInversionByImageId[recipe.imageId] = recipe.negativeInversion;
    if (recipe.imageRegion) {
      imageRegionByImageId[recipe.imageId] = recipe.imageRegion;
    }
    if (recipe.baseRegion) {
      baseRegionByImageId[recipe.imageId] = recipe.baseRegion;
    }
    colorMixMatrixByImageId[recipe.imageId] =
      recipe.colorMixMatrix ?? createIdentityColorMixMatrix();
    renderPresetByImageId[recipe.imageId] = recipe.renderPreset ?? DEFAULT_RENDER_PRESET_VALUE;
    wbDensityPolicyByImageId[recipe.imageId] =
      recipe.wbDensityPolicy ?? DEFAULT_WB_DENSITY_POLICY_VALUE;
    if (recipe.cloneSource) {
      cloneSources[recipe.imageId] = recipe.cloneSource;
    }
    retouchOperationsByImageId[recipe.imageId] = recipe.retouchOperations;
  }
  return {
    exposureByImageId,
    negativeInversionByImageId,
    imageRegionByImageId,
    baseRegionByImageId,
    colorMixMatrixByImageId,
    renderPresetByImageId,
    wbDensityPolicyByImageId,
    cloneSources,
    retouchOperationsByImageId,
  };
}

export function projectExportSettingsToSession(
  settings: ProjectExportSettings | null | undefined,
  fallback: Omit<ExportRequest, "imageIds"> & { scope: "selected" | "all" },
): Omit<ExportRequest, "imageIds"> & { scope: "selected" | "all" } {
  if (!settings) {
    return fallback;
  }
  return {
    ...fallback,
    scope: settings.scope === "selected" ? "selected" : "all",
    outputDir: settings.outputDir,
    format: settings.format,
    quality: settings.quality ?? null,
    resolutionMode: settings.resolutionMode ?? fallback.resolutionMode ?? "original",
    resize: settings.resize ?? null,
  };
}

export function sessionExportSettingsToProject(
  settings: Omit<ExportRequest, "imageIds"> & { scope: "selected" | "all" },
): ProjectExportSettings {
  return {
    scope: settings.scope,
    outputDir: settings.outputDir,
    format: settings.format,
    quality: settings.quality ?? null,
    resolutionMode: settings.resolutionMode ?? "original",
    resize: settings.resize ?? null,
  };
}

