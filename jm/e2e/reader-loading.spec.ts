import { expect, test } from "@playwright/test";
import { nextPages, PagePriority } from "../src/reading/pageQueue";
import { ReaderLoadGovernor } from "../src/reading/loadGovernor";
import { installTauriMock } from "./support/tauriMock";

function transferWindow(governor: ReaderLoadGovernor, start: number, bytesPerSecond: number) {
  for (let elapsed = 250; elapsed <= 5_000; elapsed += 250) {
    governor.report("image", { phase: "progress", bytes: bytesPerSecond / 4 }, start + elapsed);
  }
}

function startTransfer(governor: ReaderLoadGovernor, at = 0) {
  expect(governor.tryAcquire("image", PagePriority.Visible, 4)).toBe(true);
  governor.report("image", { phase: "start", bytes: 0 }, at);
}

test("the viewport precedes directional prefetch, and adjacent pages precede backfill", () => {
  const viewport = { start: 49, end: 51, reverse: false };
  const forward = nextPages(100, viewport, true, 4, () => true);
  expect(forward.map(({ index }) => index)).toEqual([49, 50, 51, 52]);
  const reverse = nextPages(100, { ...viewport, reverse: true }, true, 4, () => true);
  expect(reverse.map(({ index }) => index)).toEqual([49, 50, 48, 47]);
  const tail = nextPages(100, viewport, true, 1, (index) => index < 49);
  const next = nextPages(12, { start: 0, end: 0, reverse: false }, false, 1, () => true);
  const governor = new ReaderLoadGovernor();
  governor.setDemand("adjacent", next[0].priority);
  expect(governor.tryAcquire("behind", tail[0].priority, 4)).toBe(false);
  expect(governor.tryAcquire("visible", forward[0].priority, 4)).toBe(true);
});

test("delayed segmentation at page 50 requests the visible page before the 12 overscan pages", async ({ page }) => {
  await installTauriMock(page, {
    continuousReading: true,
    readerImageDelayMs: 100,
    albumSeries: [
      { id: "11", sort: 1, images: Array.from({ length: 100 }, (_, i) => `${i + 1}.jpg`) },
      { id: "22", sort: 2, images: ["1.jpg"] },
    ],
    readProgress: { "123": { chapterId: "11", pageIndex: 50, updatedAt: 1 } },
  });
  await page.goto("/#/detail/123");
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__;
    const invoke = api.invoke;
    api.invoke = async (cmd: string, args: any) => {
      if (cmd === "api_segmentation_nums") await new Promise((resolve) => setTimeout(resolve, 150));
      return invoke(cmd, args);
    };
  });
  await page.getByRole("button", { name: "继续阅读", exact: true }).first().click();
  await expect(page.getByAltText("p51", { exact: true })).toBeVisible();
  await expect(page.locator('[data-reading-chapter="22"]')).toHaveCount(1);
  await expect(page.locator('[data-reading-chapter="22"]').getByAltText("p1", { exact: true })).toHaveCount(1);
  const first = await page.evaluate(() => (window as any).__mockInvokeCalls
    .filter(({ cmd }: any) => cmd === "api_image_descramble_file")
    .map(({ args }: any) => args.url.split("/photos/").pop()));
  expect(first.slice(0, 2)).toEqual(["11/50.jpg", "11/51.jpg"]);
  expect(first.indexOf("22/1.jpg")).toBeLessThan(6);
  expect(first).not.toContain("11/38.jpg");
});

test("a broken WebView image is refreshed only once, then exposes manual retry", async ({ page }) => {
  await installTauriMock(page, { chapterImages: { "123": ["1.jpg", "2.jpg"] } });
  await page.goto("/#/detail/123");
  await page.evaluate(() => {
    const api = (window as any).__TAURI_INTERNALS__;
    const invoke = api.invoke;
    const convert = api.convertFileSrc;
    let failures = 2;
    api.invoke = async (cmd: string, args: any) => {
      const result = await invoke(cmd, args);
      return cmd === "api_image_descramble_file" && args.url.endsWith("/1.jpg") ? "/broken.jpg" : result;
    };
    api.convertFileSrc = (path: string) => path === "/broken.jpg" && failures-- > 0
      ? "data:image/jpeg;base64,YWJj" : convert(path);
  });
  await page.getByRole("button", { name: "阅读", exact: true }).first().click();
  await expect(page.getByText("图片加载失败：图片无法解码")).toBeVisible();
  await expect(page.getByRole("button", { name: /加载完成/ })).toHaveCount(0);
  await expect(page.getByAltText("p2", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: /载入信息，已完成 1\/2，错误 1/ })).toBeVisible();
  await page.getByRole("button", { name: "重试", exact: true }).click();
  await expect(page.getByRole("button", { name: /加载完成/ })).toBeVisible();
  await expect.poll(() => page.getByAltText("p1", { exact: true }).evaluate((img) => (img as HTMLImageElement).naturalWidth)).toBe(1);
  const pages = await page.evaluate(() => (window as any).__mockInvokeCalls
    .filter(({ cmd }: any) => cmd === "api_image_descramble_file")
    .map(({ args }: any) => [args.url.split("/").pop(), args.forceRefresh]));
  expect(pages.filter(([name]: string[]) => name === "1.jpg")).toEqual([
    ["1.jpg", false], ["1.jpg", true], ["1.jpg", true],
  ]);
  expect(pages.filter(([name]: string[]) => name === "2.jpg")).toEqual([["2.jpg", false]]);
});

test("display speed counts short transfers after completion and expires each sample", () => {
  const governor = new ReaderLoadGovernor();
  startTransfer(governor);
  governor.report("image", { phase: "progress", bytes: 75 * 1024, elapsedMs: 100 }, 100);
  governor.report("image", { phase: "end", bytes: 0 }, 100);
  governor.release("image", 100);
  expect(governor.getDownloadSpeed(150)).toBe(100);

  startTransfer(governor, 200);
  governor.report("image", { phase: "progress", bytes: 150 * 1024, elapsedMs: 100 }, 300);
  governor.release("image", 300);
  expect(governor.getDownloadSpeed(450)).toBe(300);
  expect(governor.getDownloadSpeed(849)).toBe(300);
  expect(governor.getDownloadSpeed(850)).toBe(200);
  expect(governor.getDownloadSpeed(1050)).toBe(0);
  expect(governor.isParallel).toBe(false);
});

test("loading uses two speed thresholds and a fresh window before recovering", () => {
  const governor = new ReaderLoadGovernor();
  startTransfer(governor);
  transferWindow(governor, 0, 64 * 1024);
  expect(governor.isParallel).toBe(false);
  transferWindow(governor, 5_000, 256 * 1024);
  expect(governor.isParallel).toBe(false);
  transferWindow(governor, 10_000, 512 * 1024);
  expect(governor.isParallel).toBe(true);
  expect(governor.getDownloadSpeed(15_000)).toBe(512);
  transferWindow(governor, 15_000, 256 * 1024);
  expect(governor.isParallel).toBe(true);
  transferWindow(governor, 20_000, 64 * 1024);
  expect(governor.isParallel).toBe(false);
  governor.report("image", { phase: "progress", bytes: 8 * 1024 * 1024 }, 25_250);
  governor.tick(25_500);
  expect(governor.isParallel).toBe(false);
  governor.tick(30_000);
  expect(governor.isParallel).toBe(true);
});

test("a stalled request falls back without waiting for its completion", () => {
  const governor = new ReaderLoadGovernor();
  startTransfer(governor);
  transferWindow(governor, 0, 512 * 1024);
  expect(governor.isParallel).toBe(true);
  governor.tick(10_000);
  expect(governor.isParallel).toBe(false);
});

test("cached results and idle or CPU time do not count as network bandwidth", () => {
  const governor = new ReaderLoadGovernor();
  for (let index = 0; index < 100; index++) {
    expect(governor.tryAcquire(`cached-${index}`, PagePriority.Visible, 4)).toBe(true);
    governor.release(`cached-${index}`, index * 100);
  }
  expect(governor.isParallel).toBe(false);
  startTransfer(governor, 10_000);
  transferWindow(governor, 10_000, 512 * 1024);
  governor.report("image", { phase: "end", bytes: 0 }, 15_000);
  governor.tick(60_000);
  expect(governor.isParallel).toBe(true);
  governor.release("image", 60_000);
  startTransfer(governor, 60_000);
  governor.tick(65_000);
  expect(governor.isParallel).toBe(false);
});

test("an expired fast estimate cannot start a new parallel burst", () => {
  const governor = new ReaderLoadGovernor();
  startTransfer(governor);
  transferWindow(governor, 0, 512 * 1024);
  governor.release("image", 5_000);
  expect(governor.isParallel).toBe(true);
  expect(governor.tryAcquire("new-image", PagePriority.Visible, 4, 60_000)).toBe(true);
  expect(governor.isParallel).toBe(false);
  expect(governor.tryAcquire("second", PagePriority.Visible, 4, 60_000)).toBe(false);
});

test("cancellation releases the shared slot and late telemetry cannot change the new transfer", () => {
  const governor = new ReaderLoadGovernor();
  startTransfer(governor);
  governor.release("image", 100);
  expect(governor.tryAcquire("next-chapter", PagePriority.Visible, 4, 100)).toBe(true);
  governor.report("next-chapter", { phase: "start", bytes: 0 }, 100);
  governor.report("image", { phase: "progress", bytes: 100 * 1024 * 1024 }, 5_100);
  governor.tick(5_100);
  expect(governor.isParallel).toBe(false);
  expect(governor.getDownloadSpeed(5_100)).toBe(0);
  expect(governor.tryAcquire("second", PagePriority.Visible, 4, 5_100)).toBe(false);
});

test("all chapters share the limit and serial loading gives foreground work priority", () => {
  const governor = new ReaderLoadGovernor();
  governor.setDemand("current", PagePriority.Ahead);
  expect(governor.tryAcquire("prefetch", PagePriority.Adjacent, 4)).toBe(false);
  startTransfer(governor);
  expect(governor.tryAcquire("other-chapter", PagePriority.Visible, 4)).toBe(false);
  transferWindow(governor, 0, 512 * 1024);
  expect(governor.tryAcquire("second", PagePriority.Visible, 4)).toBe(true);
  expect(governor.tryAcquire("second", PagePriority.Visible, 4)).toBe(false);
  expect(governor.tryAcquire("third", PagePriority.Adjacent, 4)).toBe(true);
  expect(governor.tryAcquire("fourth", PagePriority.Adjacent, 4)).toBe(true);
  expect(governor.tryAcquire("fifth", PagePriority.Visible, 4)).toBe(false);
  governor.tick(10_000);
  governor.release("second", 10_000);
  governor.release("third", 10_000);
  governor.release("fourth", 10_000);
  expect(governor.tryAcquire("next", PagePriority.Visible, 4)).toBe(false);
  governor.release("image", 10_000);
  expect(governor.tryAcquire("prefetch", PagePriority.Adjacent, 4)).toBe(false);
  governor.removeDemand("current");
  expect(governor.tryAcquire("prefetch", PagePriority.Adjacent, 4)).toBe(true);
});

test("reader stays serial on a slow connection and ramps up only after recovery", async ({ page }) => {
  await installTauriMock(page, {
    continuousReading: true,
    readerImageDelayMs: 1_000,
    readerNetworkBytesPerSecond: 64 * 1024,
    albumSeries: [
      { id: "11", sort: 1, name: "One", images: Array.from({ length: 100 }, (_, i) => `${i + 1}.jpg`) },
      { id: "22", sort: 2, name: "Two" },
    ],
  });
  await page.goto("/#/detail/123");
  await page.clock.install();
  await page.getByRole("button", { name: "第1话：One", exact: true }).click();
  await expect.poll(() => page.evaluate(() => (window as any).__mockActiveReaderRequests)).toBe(1);
  await page.clock.runFor(7_000);
  expect(await page.evaluate(() => (window as any).__mockPeakReaderRequests)).toBe(1);
  await expect(page.locator('[data-reading-chapter="22"]')).toHaveCount(1);

  await page.evaluate(() => { (window as any).__mockReaderBytesPerSecond = 768 * 1024; });
  await page.clock.runFor(7_000);
  expect(await page.evaluate(() => (window as any).__mockPeakReaderRequests)).toBeGreaterThan(1);
  expect(await page.evaluate(() => (window as any).__mockPeakReaderRequests)).toBeLessThanOrEqual(4);

  await page.evaluate(() => { (window as any).__mockReaderBytesPerSecond = 8 * 1024; });
  await page.clock.runFor(8_000);
  expect(await page.evaluate(() => (window as any).__mockActiveReaderRequests)).toBeLessThanOrEqual(1);
  await page.evaluate(() => {
    (window as any).__mockPeakReaderRequests = (window as any).__mockActiveReaderRequests;
    (window as any).__mockReaderBytesPerSecond = 256 * 1024;
  });
  await page.clock.runFor(5_000);
  expect(await page.evaluate(() => (window as any).__mockPeakReaderRequests)).toBe(1);
});

test("compact reader bar keeps its width and fills by completed pages", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await installTauriMock(page, {
    chapterImages: { "123": ["1.jpg", "2.jpg"] },
    readerImageDelayMs: 2000,
    readerNetworkBytesPerSecond: 123456 * 1024,
  });
  await page.goto("/#/detail/123");
  await page.clock.install();
  await page.getByRole("button", { name: "阅读", exact: true }).first().click();
  const bar = page.getByRole("button", { name: /载入信息|加载完成/ });
  await expect(bar).toHaveAttribute("aria-expanded", "false");
  await expect(bar).not.toHaveText(/载入信息|展开|收起/);
  const width = await bar.evaluate((el) => el.offsetWidth);
  expect(width).toBe(112);
  const fill = bar.locator("span[aria-hidden] > span").first();
  await expect(fill).toHaveCSS("width", "0px");
  await page.clock.runFor(2500);
  await expect(bar).toHaveAccessibleName(/已完成 1\/2/);
  await expect(fill).toHaveCSS("width", `${width / 2}px`);
  await expect(bar.getByTitle("总下载速度")).toHaveText(/\d{6} k\/s/);
  expect(await bar.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  expect(await bar.evaluate((el) => el.offsetWidth)).toBe(width);
  await bar.click();
  await expect(bar).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByText("载入信息", { exact: true })).toBeVisible();
  await bar.click();
  await page.clock.runFor(3000);
  await expect(bar).toHaveText("加载完成");
  await expect(fill).toHaveCSS("width", `${width}px`);
  expect(await bar.evaluate((el) => el.offsetWidth)).toBe(width);
  await bar.click();
  await expect(bar).toHaveAttribute("aria-expanded", "true");
  await expect(page.getByText(/已完成 2 · 处理中 0 · 错误 0/)).toBeVisible();
});

test("reader displays the speed of an image that completes between UI refreshes", async ({ page }) => {
  await installTauriMock(page, {
    chapterImages: { "123": ["1.jpg"] },
    readerImageDelayMs: 100,
    readerNetworkBytesPerSecond: 750 * 1024,
  });
  await page.goto("/#/detail/123");
  await page.clock.install();
  await page.getByRole("button", { name: "阅读", exact: true }).first().click();
  await page.getByRole("button", { name: /载入信息/ }).waitFor();
  await page.clock.runFor(250);

  const completed = page.getByRole("button", { name: /加载完成/ });
  const speed = completed.getByTitle("总下载速度");
  await expect(speed).toHaveText("100 k/s");

  await page.clock.runFor(900);
  await expect(completed).toBeVisible();
  await expect(speed).toHaveCount(0);
});

test("concurrent image downloads display independent ring progress and speed", async ({ page }, testInfo) => {
  await installTauriMock(page, {
    chapterImages: { "123": ["1.jpg", "2.jpg", "3.jpg", "4.jpg", "5.jpg"] },
    readerImageDelayMs: 2_000,
    readerNetworkBytesPerSecond: 768 * 1024,
    readerImageTransfers: {
      "4.jpg": { bytesPerSecond: 256 * 1024, totalBytes: 512 * 1024 },
      "5.jpg": { bytesPerSecond: 96 * 1024 },
    },
  });
  await page.goto("/#/detail/123");
  await page.clock.install();
  await page.getByRole("button", { name: "阅读", exact: true }).first().click();
  const infoButton = page.getByRole("button", { name: /载入信息/ });
  await infoButton.click();
  await page.clock.runFor(7_200);

  const active = page.getByRole("group", { name: "正在加载的图片" });
  const fourth = active.getByRole("progressbar", { name: "第 4 页图片下载" });
  const fifth = active.getByRole("progressbar", { name: "第 5 页图片下载" });
  await expect(fourth).toHaveText("256 k/s");
  await expect(fourth).toHaveAttribute("aria-valuenow", /^(?:[1-9]|[1-9]\d)$/);
  await expect(fifth).toHaveText("96 k/s");
  expect(await fifth.getAttribute("aria-valuenow")).toBeNull();
  await expect(infoButton.getByTitle("总下载速度")).toHaveText("352 k/s");
  await expect(page.getByRole("progressbar", { name: "第 4 页图片下载" })).toHaveCount(2);
  await active.screenshot({ path: testInfo.outputPath("per-page-download-rings.png") });

  await page.clock.runFor(2_000);
  await expect(active).toHaveCount(0);
  await expect(page.getByRole("button", { name: /加载完成/ }).getByTitle("总下载速度")).toHaveCount(0);
  await expect(page.getByAltText("p4", { exact: true })).toBeAttached();
  await expect(page.getByAltText("p5", { exact: true })).toBeAttached();
});
