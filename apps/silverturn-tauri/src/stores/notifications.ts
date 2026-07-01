import type { AppError, AppNotification, NotificationLevel } from "../types/domain";

export function createNotification(
  level: NotificationLevel,
  message: string,
  detail?: string,
): AppNotification {
  return {
    id: `${Date.now()}-${Math.random().toString(16).slice(2)}`,
    level,
    message,
    detail,
  };
}

export function userFacingError(error: AppError): Pick<AppNotification, "message" | "detail"> {
  const rawText = `${error.message} ${error.detail ?? ""}`;
  const normalized = rawText.toLowerCase();

  if (normalized.includes("raw support not compiled")) {
    return {
      message: "このビルドはRAW読み込みに対応していません。",
      detail:
        "RAW対応版を使うか、Phocus / Lightroom / カメラメーカー純正ソフトから16bit TIFFへ書き出して読み込んでください。元のエラー: " +
        error.message,
    };
  }

  if (
    error.code === "previewFailed" &&
    (normalized.includes("unsupported") ||
      normalized.includes("unrecognized extension") ||
      normalized.includes("libraw") ||
      normalized.includes("fff body decode"))
  ) {
    return {
      message: "このRAWはまだ正しく読み込めません。",
      detail:
        "別形式の埋め込みプレビューを成功扱いせず停止しました。16bit TIFFへ変換して読み込むか、RAW_TRACEを有効にして詳細ログを確認してください。元のエラー: " +
        error.message,
    };
  }

  if (error.code === "previewFailed") {
    return {
      message: "プレビュー生成に失敗しました。",
      detail: error.detail ?? error.message,
    };
  }

  return {
    message: error.message,
    detail: error.detail ?? error.code,
  };
}

export function notificationFromError(error: AppError): AppNotification {
  const friendly = userFacingError(error);
  return createNotification("error", friendly.message, friendly.detail);
}

export function pushNotification(
  notifications: AppNotification[],
  notification: AppNotification,
  max = 5,
): AppNotification[] {
  return [...notifications, notification].slice(-max);
}
