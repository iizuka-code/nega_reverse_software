import { describe, expect, it } from "vitest";
import { notificationFromError, pushNotification } from "./notifications";

describe("notifications", () => {
  it("creates user notification from normalized app error", () => {
    const notification = notificationFromError({
      code: "exportFailed",
      message: "Export failed",
      detail: "Permission denied",
    });

    expect(notification.level).toBe("error");
    expect(notification.message).toBe("Export failed");
    expect(notification.detail).toBe("Permission denied");
  });


  it("explains RAW-disabled builds in user-facing language", () => {
    const notification = notificationFromError({
      code: "previewFailed",
      message: "RAW support not compiled (enable the 'raw' feature)",
    });

    expect(notification.message).toBe("このビルドはRAW読み込みに対応していません。");
    expect(notification.detail).toContain("16bit TIFF");
    expect(notification.detail).toContain("RAW support not compiled");
  });

  it("explains unsupported RAW variants without treating them as success", () => {
    const notification = notificationFromError({
      code: "previewFailed",
      message: "FFF body decode unsupported: neither TIFF/3F body nor LibRaw camera RAW path is available",
    });

    expect(notification.message).toBe("このRAWはまだ正しく読み込めません。");
    expect(notification.detail).toContain("成功扱いせず停止");
  });
  it("keeps only recent notifications", () => {
    const notifications = [1, 2, 3, 4, 5, 6].reduce(
      (items, index) =>
        pushNotification(items, {
          id: String(index),
          level: "info",
          message: `message ${index}`,
        }),
      [] as ReturnType<typeof pushNotification>,
    );

    expect(notifications.map((item) => item.id)).toEqual(["2", "3", "4", "5", "6"]);
  });
});

