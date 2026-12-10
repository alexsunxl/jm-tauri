import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

test("domain settings report partial failures and preserve a manual choice during detection", async ({ page }) => {
  const preferred = "https://a.example.com";
  const working = "https://b.example.com";
  await installTauriMock(page, {
    domainChecks: [
      { base: preferred, kind: "latest", status: "ok", ms: 18, httpStatus: 200 },
      { base: preferred, kind: "reading", status: "emptyImages", ms: 20, httpStatus: 200 },
      { base: working, kind: "latest", status: "ok", ms: 100, httpStatus: 200 },
      { base: working, kind: "reading", status: "ok", ms: 135, httpStatus: 200 },
    ],
  });
  await page.goto("/#/home/settings");
  const domains = page.getByRole("region", { name: "API 域名" });
  const manual = domains.getByRole("radio", { name: preferred });
  const automatic = domains.getByRole("radio", { name: "自动选择" });
  await expect(automatic).toBeChecked();
  await domains.getByRole("button", { name: "检测域名" }).click();

  await expect(domains.getByText("列表 · 正常 18 ms")).toBeVisible();
  await expect(domains.getByText("阅读 · 图片列表为空（HTTP 200）")).toBeVisible();
  await expect(domains.getByText("阅读 · 检测中…")).toBeVisible();
  await manual.check();
  await expect(manual).toBeChecked();

  await page.evaluate(() => (window as any).__mockFinishDomainChecks());
  await expect(domains.getByText("阅读 · 正常 135 ms")).toBeVisible();
  await page.evaluate(([base, fallback]) => {
    (window as any).__mockReadingDomain(base, fallback);
  }, [working, preferred]);
  await expect(domains.getByText(`阅读实际使用 · ${working}`)).toBeVisible();
  await expect(domains.getByText(`已从 ${preferred} 自动切换`)).toBeVisible();
  await expect(manual).toBeChecked();

  await domains.getByRole("button", { name: "更新列表" }).click();
  await expect(manual).toBeChecked();
  await page.reload();
  await expect(manual).toBeChecked();
  await automatic.check();
  await expect(automatic).toBeChecked();
  await page.reload();
  await expect(automatic).toBeChecked();
});
