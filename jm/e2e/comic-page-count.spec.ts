import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

test("comic 1496233 recovers a cached zero and displays its 59 chapter pages", async ({ page }) => {
  await installTauriMock(page, {
    cachedComicPageCounts: { "1496233": 0 },
    chapterImages: { "1496233": Array.from({ length: 59 }, (_, index) => `${index + 1}.jpg`) },
  });
  await page.goto("/#/detail/1496233");
  await expect(page.getByText("漫画页数：59", { exact: true })).toBeVisible();
});

test("page count uses the chapter ID when it differs from the album ID", async ({ page }) => {
  await installTauriMock(page, {
    albumSeries: [{ id: "456", sort: 1 }],
    chapterImages: { "123": [], "456": ["1.jpg", "2.jpg", "3.jpg"] },
  });
  await page.goto("/#/detail/123");
  await expect(page.getByText("漫画页数：3", { exact: true })).toBeVisible();
});

test("an empty chapter shows an unknown page count instead of zero", async ({ page }) => {
  await installTauriMock(page, { chapterImages: { "123": [] }, comicPageCountDelayMs: 1_000 });
  await page.goto("/#/detail/123");
  const countRow = page.getByText("漫画页数：", { exact: true }).locator("..");
  await expect(countRow.locator(".animate-spin")).toBeVisible();
  await expect(countRow).toHaveText("漫画页数：—");
});

test("a known album total is shown if the chapter count is unavailable", async ({ page }) => {
  await installTauriMock(page, { albumTotalPhotos: 59, chapterImages: { "1496233": [] } });
  await page.goto("/#/detail/1496233");
  await expect(page.getByText("漫画页数：59", { exact: true })).toBeVisible();
});
