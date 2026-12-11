import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

for (const width of [320, 800]) {
  test(`detail actions keep their positions during loading and state changes at ${width}px`, async ({ page }) => {
    const title = "一部标题很长的漫画，用来确认作品信息始终有自己的空间，不会把收藏、缓存和阅读按钮挤到下一行";
    await page.setViewportSize({ width, height: 820 });
    await installTauriMock(page, {
      albumTitle: title,
      albumSeries: [{ id: "11", sort: 1, images: ["00001.jpg"] }, { id: "22", sort: 2, images: ["00001.jpg"] }],
      readProgress: { "123": { updatedAt: 1000, chapterId: "22", pageIndex: 1 } },
      blockedDetailRequests: ["api_album", "api_favorite_toggle", "api_local_favorite_toggle"],
      blockedReaderChapters: ["11"],
    });
    await page.goto("/#/detail/123");

    const actions = page.getByRole("group", { name: "漫画操作" });
    const geometry = () => actions.getByRole("button").evaluateAll((buttons) =>
      buttons.map((button) => {
        const { x, y, width, height } = button.getBoundingClientRect();
        return { x, y, width, height };
      }),
    );
    const release = (command: string) => page.evaluate((cmd) => (window as any).__mockReleaseDetailRequest(cmd), command);
    await expect(actions.getByRole("button", { name: "阅读", exact: true })).toBeDisabled();
    const initialGeometry = await geometry();
    expect(initialGeometry).toHaveLength(4);
    expect(initialGeometry.every((box) => box.x >= 0 && box.x + box.width <= width)).toBe(true);
    const [read, ...secondary] = initialGeometry;
    expect(secondary.every((box) => box.y === secondary[0].y && Math.abs(box.width - secondary[0].width) < 0.1)).toBe(true);
    if (width === 320) {
      expect(read.y + read.height).toBeLessThan(secondary[0].y);
      expect(read.width).toBeGreaterThan(secondary[0].width);
    } else {
      expect(read.y).toBe(secondary[0].y);
    }

    await release("api_album");
    await expect(page.getByRole("heading", { name: title })).toBeVisible();
    await expect(actions.getByRole("button", { name: "继续阅读" })).toBeEnabled();
    expect(await geometry()).toEqual(initialGeometry);

    await page.getByRole("button", { name: "清除", exact: true }).click();
    await expect(actions.getByRole("button", { name: "从第1话开始" })).toBeEnabled();
    expect(await geometry()).toEqual(initialGeometry);

    for (const [name, command] of [["本地收藏", "api_local_favorite_toggle"], ["在线收藏", "api_favorite_toggle"]]) {
      const favorite = actions.getByRole("button", { name, exact: true });
      await favorite.click();
      await expect(favorite).toHaveAttribute("aria-busy", "true");
      expect(await geometry()).toEqual(initialGeometry);
      await release(command);
      await expect(favorite).toHaveAttribute("aria-pressed", "true");
      await expect(favorite).toBeEnabled();
      expect(await geometry()).toEqual(initialGeometry);
      await favorite.click();
      await expect(favorite).toHaveAttribute("aria-pressed", "false");
    }

    const cache = actions.getByRole("button", { name: "一键缓存", exact: true });
    await cache.click();
    await expect(page.getByRole("form", { name: "选择缓存范围" })).toBeVisible();
    expect(await geometry()).toEqual(initialGeometry);
    await page.getByRole("button", { name: "开始缓存", exact: true }).click();
    await expect(cache).toHaveAttribute("aria-busy", "true");
    await expect(page.getByText("章节 0/2 · 本话图片 0/1", { exact: true })).toBeVisible();
    expect(await geometry()).toEqual(initialGeometry);
    await page.evaluate(() => (window as any).__mockReleaseChapterImages("11"));
    await expect(cache).toBeEnabled();
    expect(await geometry()).toEqual(initialGeometry);
  });
}
