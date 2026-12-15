import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

const offline = {
  albumError: "无法连接服务器",
  offlineAlbum: {
    id: "201", series_id: "100", name: "离线测试",
    series: [{ id: "201", sort: 1 }, { id: "202", sort: 2 }, { id: "203", sort: 3 }],
  },
  offlineChapterImages: { "202": ["1.jpg", "2.jpg", "3.jpg"], "203": ["1.jpg"] },
};

for (const route of ["local_favorites", "favorites", "history"]) {
  test(`${route} resumes a cached chapter via its work id when the API fails`, async ({ page }) => {
    await installTauriMock(page, {
      ...offline,
      favorites: [{ aid: "202", title: "本地", author: "A", addedAt: 1, updatedAt: 1, coverUrl: "" }],
      onlineFavorites: [{ id: "202", name: "在线" }],
      cachedFavoriteTags: { "202": [] },
      readProgress: { "202": { chapterId: "202", pageIndex: 2, updatedAt: 3 } },
    });
    await page.goto(`/#/home/${route}`);
    await page.getByRole("button", { name: "继续阅读", exact: true }).first().click();
    await expect(page).toHaveURL(/#\/reading\/100\/202/);
    await expect(page.getByAltText("p2")).toBeVisible();
    const calls = await page.evaluate(() => (window as any).__mockInvokeCalls);
    expect(calls.find((c: any) => c.cmd === "api_image_descramble_file").args).toMatchObject({
      aid: "100", url: expect.stringContaining("/202/2.jpg"),
    });
    expect(calls.some((c: any) => ["api_chapter", "api_chapter_scramble_id"].includes(c.cmd))).toBe(false);
    await page.keyboard.press("Backspace");
    await expect(page).toHaveURL(new RegExp("#/home/" + route));
  });
}

test("a cached detail opened by chapter id starts at the first chapter in a partial download", async ({ page }) => {
  await installTauriMock(page, offline);
  await page.goto("/#/detail/203");
  await expect(page.getByText("离线缓存", { exact: true })).toBeVisible();
  await expect(page.getByText("作品ID：100", { exact: true })).toBeVisible();
  await page.getByRole("group", { name: "漫画操作" }).getByRole("button", { name: "阅读", exact: true }).click();
  await expect(page).toHaveURL(/#\/reading\/100\/202/);
  await expect(page.getByAltText("p1")).toBeVisible();
  await page.keyboard.press("ArrowRight");
  await expect(page).toHaveURL(/#\/reading\/100\/203/);
  await expect(page.getByAltText("p1")).toBeVisible();
  const remote = await page.evaluate(() => (window as any).__mockInvokeCalls.filter((c: any) =>
    ["api_chapter", "api_chapter_scramble_id", "api_comments"].includes(c.cmd)));
  expect(remote).toEqual([]);
});

test("signed-out history reads local pages only and keeps missing chapters offline", async ({ page }) => {
  await installTauriMock(page, {
    ...offline, noSession: true,
    readProgress: { "100": { updatedAt: 1, chapterId: "202", pageIndex: 1 } },
  });
  await page.goto("/#/home/history");
  await page.getByRole("button", { name: "继续阅读", exact: true }).click();
  await expect(page.getByAltText("p1")).toBeVisible();
  await page.keyboard.press("ArrowLeft");
  await expect(page.getByRole("alert")).toContainText("当前章节没有可用的离线缓存");
  const calls = await page.evaluate(() => (window as any).__mockInvokeCalls);
  expect(calls.some((c: any) => ["api_album", "api_chapter", "api_chapter_scramble_id"].includes(c.cmd))).toBe(false);
  expect(calls.find((c: any) => c.cmd === "api_image_descramble_file").args.cacheOnly).toBe(true);
});

test("an unavailable album without local data retains its original error", async ({ page }) => {
  await installTauriMock(page, {
    albumError: "无法连接服务器", readProgress: { "999": { updatedAt: 1, chapterId: "999" } },
  });
  await page.goto("/#/home/history");
  await page.getByRole("button", { name: "继续阅读", exact: true }).click();
  await expect(page.getByText(/读取漫画信息失败：.*无法连接服务器/)).toBeVisible();
  await expect(page).toHaveURL(/#\/home\/history/);
});

test("an offline resume never substitutes a different chapter for missing saved progress", async ({ page }) => {
  await installTauriMock(page, {
    ...offline,
    readProgress: { "100": { updatedAt: 1, chapterId: "201", pageIndex: 20 } },
  });
  await page.goto("/#/home/history");
  await page.evaluate(() => Object.defineProperty(navigator, "onLine", { value: false }));
  await page.getByRole("button", { name: "继续阅读", exact: true }).click();
  await expect(page).toHaveURL(/#\/reading\/100\/201/);
  await expect(page.getByRole("alert")).toContainText("当前章节没有可用的离线缓存");
  const calls = await page.evaluate(() => (window as any).__mockInvokeCalls);
  expect(calls.some((c: any) => ["api_album", "api_chapter", "api_read_progress_upsert"].includes(c.cmd))).toBe(false);
});
