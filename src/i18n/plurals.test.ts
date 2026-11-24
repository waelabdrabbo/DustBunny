import { afterEach, describe, expect, it } from "vitest";
import i18n, { setLanguage } from "./index";

describe("i18n CLDR pluralization", () => {
  afterEach(async () => {
    await setLanguage("en");
  });

  it("resolves English singular and plural forms", async () => {
    await setLanguage("en");
    expect(i18n.t("debloat.changeCount", { count: 1 })).toBe("1 change");
    expect(i18n.t("debloat.changeCount", { count: 3 })).toBe("3 changes");
    expect(i18n.t("home.volume", { count: 1 })).toBe("1 volume");
    expect(i18n.t("home.volume", { count: 2 })).toBe("2 volumes");
  });

  it("resolves all six Arabic CLDR plural forms", async () => {
    await setLanguage("ar");
    expect(i18n.t("debloat.changeCount", { count: 0 })).toBe("لا توجد تغييرات");
    expect(i18n.t("debloat.changeCount", { count: 1 })).toBe("تغيير واحد");
    expect(i18n.t("debloat.changeCount", { count: 2 })).toBe("تغييران");
    expect(i18n.t("debloat.changeCount", { count: 5 })).toBe("5 تغييرات");
    expect(i18n.t("debloat.changeCount", { count: 15 })).toBe("15 تغييرًا");
    expect(i18n.t("debloat.changeCount", { count: 100 })).toBe("100 تغيير");

    expect(i18n.t("common.pathsCopied", { count: 2 })).toBe("تم نسخ مسارين");
    expect(i18n.t("common.pathsCopied", { count: 4 })).toBe("تم نسخ 4 مسارات");
    expect(i18n.t("common.pathsCopied", { count: 12 })).toBe(
      "تم نسخ 12 مسارًا",
    );

    expect(
      i18n.t("cleanup.confirmPermanentBody", { count: 1, size: "10 MB" }),
    ).toBe("سيُحذف عنصر واحد (10 MB) من القرص فورًا. لا يمكن التراجع عن هذا.");
    expect(
      i18n.t("cleanup.confirmPermanentBody", { count: 15, size: "10 MB" }),
    ).toBe("سيُحذف 15 عنصرًا (10 MB) من القرص فورًا. لا يمكن التراجع عن هذا.");
  });
});
