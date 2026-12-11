import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

const CHAPTERS = [
  { id: "33", sort: 3, images: ["00001.jpg"] },
  { id: "11", sort: 1, images: ["00001.jpg"] },
  { id: "22", sort: 2, images: ["00001.jpg"] },
];

function requestedChapters(page: Page) {
  return page.evaluate(() => {
    const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: { id?: string } }>;
    return calls.filter(({ cmd }) => cmd === "api_chapter").map(({ args }) => args.id);
  });
}

test("caches from the selected chapter, with live speed and progress in settings", async ({ page }) => {
  await page.setViewportSize({ width: 350, height: 800 });
  await installTauriMock(page, {
    albumTitle: "缓存测试漫画",
    albumSeries: CHAPTERS,
    blockedReaderChapters: ["33"],
    readerImageDelayMs: 1_100,
    readerNetworkBytesPerSecond: 256 * 1024,
  });
  await page.goto("/#/detail/123");
  await page.getByRole("button", { name: "一键缓存" }).click();
  const picker = page.getByLabel("从哪一话开始缓存");
  await expect(picker.locator("option")).toHaveText(["第1话", "第2话", "第3话"]);
  await picker.selectOption("22");
  await expect(page.getByText("到最后一话，共 2 话")).toBeVisible();
  expect(await requestedChapters(page)).toEqual([]);
  await page.getByRole("button", { name: "开始缓存" }).click();
  const job = page.getByRole("region", { name: "缓存下载" });
  await expect(job.getByLabel("下载速度")).toHaveText(/^[1-9][0-9]* k\/s$/);
  expect(await requestedChapters(page)).toEqual(["22"]);

  await page.evaluate(() => { location.hash = "/home/settings"; });
  await expect(job.getByText("缓存测试漫画")).toBeVisible();
  await expect(job.getByText("章节 1/2 · 本话图片 0/1")).toBeVisible();
  await expect(job.getByLabel("下载速度")).toHaveText("0 k/s");
  await page.evaluate(() => (window as any).__mockReleaseChapterImages("33"));
  await expect(job.getByText("缓存完成", { exact: true })).toBeVisible();
  await expect(job.getByText("章节 2/2 · 已缓存 2 张")).toBeVisible();
  expect(await requestedChapters(page)).toEqual(["22", "33"]);
});

test("can stop a multi-chapter task before it requests the remaining chapters", async ({ page }) => {
  await installTauriMock(page, { albumSeries: CHAPTERS, blockedReaderChapters: ["11"] });
  await page.goto("/#/detail/123");
  await page.getByRole("button", { name: "一键缓存" }).click();
  await page.getByRole("button", { name: "开始缓存" }).click();
  const job = page.getByRole("region", { name: "缓存下载" });
  await expect(job.getByText("章节 0/3 · 本话图片 0/1")).toBeVisible();
  await job.getByRole("button", { name: "停止缓存" }).click();
  await expect(job.getByText("正在停止")).toBeVisible();
  await page.evaluate(() => (window as any).__mockReleaseChapterImages("11"));
  await expect(job.getByText("已停止", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "一键缓存" })).toBeEnabled();
  expect(await requestedChapters(page)).toEqual(["11"]);
  const cancellationSent = await page.evaluate(() => {
    const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: { readKey?: string } }>;
    const readKey = calls.find(({ cmd }) => cmd === "api_image_descramble_file")?.args.readKey;
    return Boolean(readKey && calls.some(({ cmd, args }) => cmd === "api_read_cancel" && args.readKey === readKey));
  });
  expect(cancellationSent).toBe(true);
});

test("stopping during preparation cancels both chapter requests", async ({ page }) => {
  await installTauriMock(page, { albumSeries: CHAPTERS, blockCachePreparation: true });
  await page.goto("/#/detail/123");
  const cacheButton = page.getByRole("button", { name: "一键缓存" });
  await cacheButton.click();
  await page.getByRole("button", { name: "开始缓存" }).click();
  const panel = page.getByRole("region", { name: "缓存下载" });
  await expect(panel.getByText("正在准备章节", { exact: true })).toBeVisible();
  const preparation = () => page.evaluate(() => {
    const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: { readKey?: string } }>;
    return calls.filter(({ cmd }) => cmd === "api_chapter" || cmd === "api_chapter_scramble_id");
  });
  await expect.poll(async () => (await preparation()).length).toBe(2);
  const keys = (await preparation()).map(({ args }) => args.readKey);
  expect(keys[0]).toMatch(/^cache:/);
  expect(keys[1]).toBe(keys[0]);
  await panel.getByRole("button", { name: "停止缓存" }).click();
  await expect(panel.getByText("已停止", { exact: true })).toBeVisible();
  await expect(cacheButton).toBeEnabled();
  expect(await requestedChapters(page)).toEqual(["11"]);
});

test("single chapters start directly and cache management shows titles with a legacy fallback", async ({ page }) => {
  await installTauriMock(page, {
    cacheItems: [
      { aid: "123", title: "有标题的本", bytes: 1024, files: 3 },
      { aid: "456", bytes: 512, files: 2 },
    ],
  });
  await page.goto("/#/detail/123");
  await page.getByRole("button", { name: "一键缓存" }).click();
  await expect(page.getByRole("form", { name: "选择缓存范围" })).toHaveCount(0);
  await expect(page.getByRole("region", { name: "缓存下载" }).getByText("缓存完成", { exact: true })).toBeVisible();
  expect(await requestedChapters(page)).toEqual(["123"]);

  await page.evaluate(() => { location.hash = "/home/settings"; });
  const manager = page.getByRole("region", { name: "缓存管理" });
  await expect(manager.getByText("2 本 · 5 个文件")).toBeVisible();
  await manager.getByText("缓存详情", { exact: true }).click();
  await expect(manager.getByText("有标题的本")).toBeVisible();
  await expect(manager.getByText("漫画 456")).toBeVisible();
  await manager.getByRole("button", { name: "删除 有标题的本 的缓存" }).click();
  await expect(manager.getByText("1 本 · 2 个文件")).toBeVisible();
});
