import { expect, test, type Page } from "@playwright/test";

import { installTauriMock } from "./support/tauriMock";

// 通过合成 TouchEvent 模拟"在底部上拉"手势（桌面 chromium 无真实触摸）。
async function pullUpToNextChapter(page: Page) {
  await page.evaluate(() => {
    const root = document.querySelector("div.safe-area-top") as HTMLElement | null;
    if (!root) throw new Error("reader root not found");
    window.scrollTo(0, document.documentElement.scrollHeight);
    const makeTouch = (y: number) =>
      new Touch({ identifier: 1, target: root, clientX: 100, clientY: y });
    const fire = (type: string, y: number | null) =>
      root.dispatchEvent(
        new TouchEvent(type, {
          bubbles: true,
          cancelable: true,
          touches: y == null ? [] : [makeTouch(y)],
          changedTouches: y == null ? [] : [makeTouch(y)],
        }),
      );
    fire("touchstart", window.innerHeight - 10);
    fire("touchmove", window.innerHeight - 200);
    fire("touchend", null);
  });
}

test("home latest updates render as cards and open detail", async ({ page }) => {
  await installTauriMock(page, {
    latestItems: [
      { id: "50001", name: "Recent Alpha", author: "Home Author", category: { title: "短篇" } },
      { aid: "50002", title: "Recent Beta", authors: ["Author B"] },
    ],
  });

  await page.goto("/#/home/home");

  await expect(page.getByText("Recent Alpha", { exact: true })).toBeVisible();
  await expect(page.getByText("作者：Home Author", { exact: true })).toBeVisible();
  await expect(page.getByText("AID：50001", { exact: true })).toBeVisible();

  await page.getByText("Recent Alpha", { exact: true }).click();
  await expect(page).toHaveURL(/\/#\/detail\/50001$/);
  await expect(page.getByText("AID 50001", { exact: true })).toBeVisible();
});

test("home latest restores persisted data while SWR revalidates", async ({ page }) => {
  await installTauriMock(page, {
    latestItems: [{ id: "50003", name: "Persisted Recent", author: "Cached Author" }],
    latestDelayMs: 800,
  });

  await page.goto("/#/home/home");
  await expect(page.getByText("Persisted Recent", { exact: true })).toBeVisible();
  await expect
    .poll(() => page.evaluate(() => localStorage.getItem("jm_home_latest_v1:10001")))
    .not.toBeNull();

  await page.reload();
  await expect(page.getByText("Persisted Recent", { exact: true })).toBeVisible({ timeout: 300 });
  await expect(page.getByRole("status", { name: "最近更新加载中" })).toHaveCount(0);

  await expect
    .poll(() =>
      page.evaluate(() =>
        ((window as any).__mockInvokeCalls as Array<{ cmd: string }>).filter((call) => call.cmd === "api_latest")
          .length,
      ),
    )
    .toBeGreaterThan(0);
});

test("search input stays editable during IME composition and returns results", async ({ page }) => {
  await installTauriMock(page, {
    searchItems: [
      { id: "1298961", name: "长十郎大战黑土", author: "臭弟弟" },
      { id: "1246367", name: "黑土本子 重制版", author: "EEGOES" },
    ],
  });

  await page.goto("/#/home/search");

  const input = page.getByPlaceholder("输入关键词 / JM12345");
  await expect(input).toBeVisible();

  await input.click();
  await input.dispatchEvent("compositionstart");
  await input.fill("黑土");
  await expect(input).toHaveValue("黑土");
  await input.dispatchEvent("compositionend", { data: "黑土" });

  await page.getByRole("button", { name: "搜索", exact: true }).click();
  await expect(page.getByText("长十郎大战黑土")).toBeVisible();
});

test("desktop reader shortcuts show menu and navigate back", async ({ page }) => {
  await installTauriMock(page);

  await page.goto("/#/reading/123/456?ct=Desktop%20Reader");

  const menu = page.locator(".fixed.left-0.right-0.bottom-0.z-50");
  await expect(menu).toHaveClass(/opacity-0/);

  await page.keyboard.press("Escape");
  await expect(menu).toHaveClass(/opacity-100/);

  await page.keyboard.press("Escape");
  await expect(menu).toHaveClass(/opacity-0/);

  await page.keyboard.press("Escape");
  await expect(menu).toHaveClass(/opacity-100/);

  await page.keyboard.press("Backspace");
  await expect(page).toHaveURL(/\/#\/detail\/123$/);

  const cancelCalls = await page.evaluate(() => {
    const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
    return calls.filter((x) => x.cmd === "api_read_cancel").length;
  });
  expect(cancelCalls).toBeGreaterThan(0);
});

test("desktop reader arrow keys navigate chapters", async ({ page }) => {
  await installTauriMock(page, {
    albumSeries: [
      { id: "11", sort: 1, name: "One", images: ["00001.jpg"] },
      { id: "22", sort: 2, name: "Two", images: ["00001.jpg"] },
      { id: "33", sort: 3, name: "Three", images: ["00001.jpg"] },
    ],
  });

  await page.goto("/#/detail/123");
  await page.getByRole("button", { name: "第2话：Two", exact: true }).click();
  await expect(page).toHaveURL(/\/#\/reading\/123\/22/);
  await expect(page.getByAltText("p1")).toBeVisible();

  await page.keyboard.press("ArrowRight");
  await expect(page.getByText("正在切换到下一话 第3话：Three", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/#\/reading\/123\/33/);

  await page.keyboard.press("ArrowLeft");
  await expect(page.getByText("正在切换到上一话 第2话：Two", { exact: true })).toBeVisible();
  await expect(page).toHaveURL(/\/#\/reading\/123\/22/);

  // A second key can arrive before React commits the first route change.
  await expect(page.locator('[data-reading-chapter="22"][data-reading-active="true"]')).toBeVisible();
  const paths = await page.evaluate(() => ["ArrowRight", "ArrowLeft"].map((key) => {
    window.dispatchEvent(new KeyboardEvent("keydown", { key }));
    return location.hash.split("?")[0];
  }));
  expect(paths).toEqual(["#/reading/123/33", "#/reading/123/22"]);
});

test("history page works without login with local records and server hint", async ({ page }) => {
  await installTauriMock(page, {
    noSession: true,
    readProgress: {
      "20001": { updatedAt: 500, chapterId: "20001", pageIndex: 3 },
    },
  });

  await page.goto("/#/home/history");

  await expect(page).toHaveURL(/\/#\/home\/history$/);
  await expect(page.getByText("本地记录", { exact: true })).toBeVisible();
  await expect(page.getByText("服务端记录", { exact: true })).toBeVisible();
  await expect(page.getByText("AID 20001")).toBeVisible();
  await expect(page.getByText(/未登录：无法查看服务端浏览记录/)).toBeVisible();

  const calls = await page.evaluate(() => {
    const mockCalls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
    return mockCalls.filter((x) => x.cmd === "api_history").length;
  });
  expect(calls).toBe(0);
});

test("unauthenticated users land on history instead of login", async ({ page }) => {
  await installTauriMock(page, { noSession: true });

  await page.goto("/");

  await expect(page).toHaveURL(/\/#\/home\/history/);
  await expect(page.getByText("服务端记录", { exact: true })).toBeVisible();
});

test("history page shows server records and paginates", async ({ page }) => {
  await installTauriMock(page, {
    historyItems: [
      { id: "11001", name: "Server Alpha", author: "SA" },
      { id: "11002", name: "Server Beta", author: "SB" },
    ],
    historyTotal: 4,
  });

  await page.goto("/#/home/history");

  await expect(page.getByText("Server Alpha")).toBeVisible();
  await expect(page.getByText("Server Beta")).toBeVisible();

  await page.getByRole("button", { name: "下一页", exact: true }).click();

  await expect
    .poll(async () =>
      page.evaluate(() => {
        const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
        return calls.filter((x) => x.cmd === "api_history").map((x) => String(x.args?.page ?? ""));
      }),
    )
    .toContain("2");
});

test("history page stays on page when server session expires", async ({ page }) => {
  await installTauriMock(page, {
    historyError: "request failed, code=401, HTTP_STATUS=401",
  });

  await page.goto("/#/home/history");

  await expect(page.getByText(/未登录：无法查看服务端浏览记录/)).toBeVisible();
  await expect(page).toHaveURL(/\/#\/home\/history$/);
});

test("history page skips server fetch for guest session", async ({ page }) => {
  await installTauriMock(page, { guest: true });

  await page.goto("/#/home/history");

  await expect(page.getByText(/未登录：无法查看服务端浏览记录/)).toBeVisible();

  const calls = await page.evaluate(() => {
    const mockCalls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
    return mockCalls.filter((x) => x.cmd === "api_history").length;
  });
  expect(calls).toBe(0);
});

test("login from history hint returns to history with server records", async ({ page }) => {
  await installTauriMock(page, {
    noSession: true,
    historyItems: [{ id: "12001", name: "After Login", author: "AL" }],
  });

  await page.goto("/#/home/history");

  await expect(page.getByText(/未登录：无法查看服务端浏览记录/)).toBeVisible();
  await page.getByRole("button", { name: "去登录", exact: true }).click();
  await expect(page).toHaveURL(/\/#\/login/);

  await page.locator('input[autocomplete="username"]').fill("e2e-user");
  await page.locator('input[autocomplete="current-password"]').fill("pass123");
  await page.getByRole("button", { name: "登录", exact: true }).last().click();

  await expect(page).toHaveURL(/\/#\/home\/history$/);
  await expect(page.getByText("After Login")).toBeVisible();
});

test("continue reading from history opens reader and records progress", async ({ page }) => {
  await installTauriMock(page, {
    readProgress: {
      "30001": { updatedAt: 700, chapterId: "30001", pageIndex: 1 },
    },
  });

  await page.goto("/#/home/history");

  const continueBtn = page.getByRole("button", { name: "继续阅读", exact: true }).first();
  await expect(continueBtn).toBeVisible();
  await continueBtn.click();

  await expect(page).toHaveURL(/\/#\/reading\/30001\/30001/);

  const img = page.locator("img").first();
  await expect(img).toBeVisible();

  await expect
    .poll(async () =>
      page.evaluate(() => {
        const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
        return calls.filter((x) => x.cmd === "api_read_progress_upsert").length;
      }),
    )
    .toBeGreaterThan(0);
});

test("continuous reading checkbox hides pull-up to next chapter", async ({ page }) => {
  await installTauriMock(page, {
    readProgress: { "123": { updatedAt: 800, chapterId: "11", pageIndex: 1 } },
    albumSeries: [
      { id: "11", sort: 1, name: "第1话", images: ["00001.jpg"] },
      { id: "22", sort: 2, name: "第2话", images: ["00001.jpg"] },
      { id: "33", sort: 3, name: "第3话", images: ["00001.jpg"] },
    ],
  });

  await page.goto("/#/home/history");
  await page.getByRole("button", { name: "继续阅读", exact: true }).first().click();
  await expect(page).toHaveURL(/\/#\/reading\/123\/11/);
  await expect(page.getByAltText("p1")).toBeVisible();

  // 默认关闭：上拉手势切到第2话
  await pullUpToNextChapter(page);
  await expect(page).toHaveURL(/\/#\/reading\/123\/22/);

  // 开启连续阅读：上拉手势被隐藏，不再切话
  await page.keyboard.press("Escape");
  const checkbox = page.getByLabel("连续阅读");
  await expect(checkbox).toBeVisible();
  await checkbox.check();
  await expect(checkbox).toBeChecked();

  await pullUpToNextChapter(page);
  await expect(page).toHaveURL(/\/#\/reading\/123\/22/);

  // 关闭后手势恢复：reload 让阅读器回到 URL 章节（连续模式下活跃段可能已移动而 URL 不变）
  await checkbox.uncheck();
  await expect(checkbox).not.toBeChecked();
  await page.reload();
  await expect(page.getByAltText("p1")).toBeVisible();
  await pullUpToNextChapter(page);
  await expect(page).toHaveURL(/\/#\/reading\/123\/33/);
});

test("continuous reader waits for entry images then preloads without scrolling near the end", async ({ page }) => {
  await installTauriMock(page, {
    continuousReading: true,
    blockedReaderChapters: ["22"],
    albumSeries: [
      { id: "11", sort: 1, name: "One" },
      { id: "22", sort: 2, name: "Two", images: Array.from({ length: 40 }, (_, i) => `${i + 1}.jpg`) },
      { id: "33", sort: 3, name: "Three" },
    ],
  });

  await page.goto("/#/detail/123");
  await page.getByRole("button", { name: "第2话：Two", exact: true }).click();
  await expect.poll(() => page.evaluate(() =>
    (window as any).__mockInvokeCalls.some((call: any) =>
      call.cmd === "api_image_descramble_file" && call.args.url.includes("/photos/22/")),
  )).toBe(true);
  await expect(page.locator("[data-reading-chapter]")).toHaveCount(1);
  expect(await page.evaluate(() =>
    [...new Set((window as any).__mockInvokeCalls
      .filter((call: any) => call.cmd === "api_chapter")
      .map((call: any) => call.args.id))],
  )).toEqual(["22"]);

  await page.evaluate(() => (window as any).__mockReleaseChapterImages("22"));
  const current = page.locator('[data-reading-chapter="22"]');
  await expect(current.getByAltText("p1", { exact: true })).toBeVisible();
  await expect(page.locator('[data-reading-chapter="33"]')).toHaveCount(1);
  await expect.poll(() => page.evaluate(() =>
    (window as any).__mockInvokeCalls.some((call: any) =>
      call.cmd === "api_image_descramble_file" && call.args.url.includes("/photos/33/")),
  )).toBe(true);
  await expect(page.locator('[data-reading-chapter="11"]')).toHaveCount(0);
  await expect(current).toHaveAttribute("data-reading-active", "true");
  expect(await page.evaluate(() => window.scrollY)).toBe(0);
});

test("continuous reader restores the target position before preloading the next chapter", async ({ page }) => {
  await installTauriMock(page, {
    continuousReading: true,
    blockedReaderChapters: ["22", "33"],
    albumSeries: [
      { id: "11", sort: 1, name: "One" },
      { id: "22", sort: 2, name: "Two", images: Array.from({ length: 40 }, (_, i) => `${i + 1}.jpg`) },
      { id: "33", sort: 3, name: "Three" },
    ],
    readProgress: { "123": { updatedAt: 123456, chapterId: "22", pageIndex: 7 } },
  });

  await page.goto("/#/detail/123");
  await page.getByRole("button", { name: "继续阅读", exact: true }).first().click();
  const current = page.locator('[data-reading-chapter="22"]');
  await expect(current).toHaveAttribute("data-reading-active", "true");
  await expect.poll(() => page.evaluate(() => window.scrollY)).toBeGreaterThan(1000);
  await expect(page.locator("[data-reading-chapter]")).toHaveCount(1);
  await expect.poll(() => page.evaluate(() =>
    JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}")["123"]?.pageIndex,
  )).toBe(7);

  await page.evaluate(() => (window as any).__mockReleaseChapterImages("22"));
  await expect(page.locator('[data-reading-chapter="33"]')).toHaveCount(1);
  await expect.poll(() => page.evaluate(() =>
    (window as any).__mockInvokeCalls.some((call: any) =>
      call.cmd === "api_image_descramble_file" && call.args.url.includes("/photos/33/")),
  )).toBe(true);
  // Images before p7 can finish after the next chapter starts. The section's
  // height may change, but the page being read must remain at the same position.
  const restored = current.getByAltText("p7", { exact: true });
  const topBeforeNextImage = await restored.evaluate((node) => node.getBoundingClientRect().top);
  expect(Math.abs(topBeforeNextImage)).toBeLessThan(2);
  await page.evaluate(() => (window as any).__mockReleaseChapterImages("33"));
  await expect(page.locator('[data-reading-chapter="33"]').getByAltText("p1")).toHaveCount(1);
  await expect(current).toHaveAttribute("data-reading-active", "true");
  await expect(page.locator('[data-reading-chapter="11"]')).toHaveCount(0);
  await expect(current.getByAltText("p1", { exact: true })).toHaveCount(1);
  await expect.poll(() => restored.evaluate((node) => node.getBoundingClientRect().top)).toBe(topBeforeNextImage);
  await expect(page.getByText("7/40", { exact: true })).toBeVisible();
});

test("continuous reader preloads and keeps adjacent chapters scrollable both ways", async ({ page }) => {
  await installTauriMock(page, {
    continuousReading: true,
    albumSeries: [
      { id: "11", sort: 1, name: "One", images: ["00001.jpg"] },
      { id: "22", sort: 2, name: "Two", images: ["00001.jpg"] },
      { id: "33", sort: 3, name: "Three", images: ["00001.jpg"] },
    ],
  });

  await page.goto("/#/detail/123");
  await page.getByRole("button", { name: "第1话：One", exact: true }).click();
  await expect(page).toHaveURL(/\/#\/reading\/123\/11/);

  const chapter11 = page.locator('[data-reading-chapter="11"]');
  const chapter22 = page.locator('[data-reading-chapter="22"]');
  const chapter33 = page.locator('[data-reading-chapter="33"]');
  await expect(chapter11).toHaveCount(1);
  await expect(chapter22).toHaveCount(1);
  await expect(chapter11.getByText("第1话：One", { exact: true })).toBeVisible();
  await expect(chapter11.getByAltText("p1")).toBeVisible();
  await expect(chapter22.getByAltText("p1")).toHaveCount(1);
  await expect
    .poll(() =>
      page.evaluate(() => {
        const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
        const loadedChapters = new Set(
          calls
            .filter((call) => call.cmd === "api_image_descramble_file")
            .map((call) => String(call.args?.url).match(/\/photos\/(\d+)\//)?.[1])
            .filter(Boolean),
        );
        return loadedChapters.size;
      }),
    )
    .toBeGreaterThanOrEqual(2);
  await expect
    .poll(() =>
      page.evaluate(() => {
        const progress = JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}");
        return progress["123"]?.chapterId;
      }),
    )
    .toBe("11");

  await chapter22.evaluate((node) => node.scrollIntoView({ block: "start" }));
  await expect(chapter22).toHaveAttribute("data-reading-active", "true");
  await expect
    .poll(() =>
      page.evaluate(() => {
        const progress = JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}");
        return progress["123"]?.chapterId;
      }),
    )
    .toBe("22");
  await expect(chapter33).toHaveCount(1);
  await expect(chapter11).toHaveCount(1);

  await chapter33.evaluate((node) => node.scrollIntoView({ block: "start" }));
  await expect(chapter33).toHaveAttribute("data-reading-active", "true");
  await expect
    .poll(() =>
      page.evaluate(() => {
        const progress = JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}");
        return progress["123"]?.chapterId;
      }),
    )
    .toBe("33");
  await expect(chapter11).toHaveCount(0);
  await expect(chapter22).toHaveCount(1);

  await chapter22.evaluate((node) => node.scrollIntoView({ block: "start" }));
  await expect(chapter22).toHaveAttribute("data-reading-active", "true");
  await expect
    .poll(() =>
      page.evaluate(() => {
        const progress = JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}");
        return progress["123"]?.chapterId;
      }),
    )
    .toBe("22");
  await expect(chapter11).toHaveCount(1);
  await expect(chapter33).toHaveCount(1);
});

test("single chapter uses 阅读 on detail and hides the chapter title in the reader", async ({ page }) => {
  await installTauriMock(page, {
    continuousReading: true,
    albumSeries: [{ id: "123", sort: 1, name: "第1话" }],
  });
  await page.goto("/#/detail/123");
  await expect(page.getByText("类型：单话")).toBeVisible();
  const read = page.getByRole("button", { name: "阅读", exact: true });
  await expect(read).toHaveCount(2);
  await expect(page.getByRole("button", { name: /第1话/ })).toHaveCount(0);
  await read.last().click();
  await expect(page).toHaveURL(/\/#\/reading\/123\/123/);
  await expect(page.getByAltText("p1")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.getByRole("button", { name: "返回详情" })).toBeVisible();
  await expect(page.getByText(/第1话/)).toHaveCount(0);
});

test("reader uses valid offline pages when the chapter response is empty", async ({ page }) => {
  await installTauriMock(page, {
    chapterImages: { "1496233": [] },
    offlineChapterImages: { "1496233": ["00001.jpg"] },
  });
  await page.goto("/#/reading/1496233/1496233");

  await expect(page.getByAltText("p1")).toBeVisible();
  await expect(page.getByRole("button", { name: "重试章节" })).toHaveCount(0);
  expect(await page.evaluate(() => {
    const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: { chapter?: { images: string[] } } }>;
    return calls.some(({ cmd, args }) =>
      cmd === "api_read_offline_cache_upsert_chapter" && args.chapter?.images.length === 0,
    );
  })).toBe(false);
});

test("reader rejects empty offline data and can retry the chapter", async ({ page }) => {
  await installTauriMock(page, {
    chapterImages: { "1496233": [] },
    offlineChapterImages: { "1496233": [] },
  });
  await page.goto("/#/reading/1496233/1496233");

  await expect(page.getByRole("alert")).toContainText("未返回可用的图片列表");
  await page.evaluate(() => (window as any).__mockSetChapterImages("1496233", ["00001.jpg"]));
  await page.getByRole("button", { name: "重试章节" }).click();

  await expect(page.getByAltText("p1")).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("detail keeps work and chapter ids separate across reading navigation", async ({ page }) => {
  await installTauriMock(page, {
    latestItems: [{ id: "202", name: "ID Split Entry", author: "mock" }],
    albumId: "202",
    albumSeriesId: "100",
    albumSeries: [
      { id: "201", sort: 1, name: "One", images: ["00001.jpg"] },
      { id: "202", sort: 2, name: "Two", images: ["00001.jpg"] },
    ],
  });

  await page.goto("/#/home/home");
  await page.getByText("ID Split Entry", { exact: true }).click();
  await expect(page).toHaveURL(/\/#\/detail\/202$/);
  await expect(page.getByText("作品ID：100", { exact: true })).toBeVisible();
  await expect(page.getByText("入口ID：202", { exact: true })).toBeVisible();
  await expect(page.getByText("类型：多话 · 共 2 话", { exact: true })).toBeVisible();

  const progressBeforeReading = await page.evaluate(() =>
    JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}"),
  );
  expect(progressBeforeReading).toEqual({});

  await page.getByRole("button", { name: "从第1话开始", exact: true }).click();
  await expect(page).toHaveURL(/\/#\/reading\/100\/201/);
  await expect(page.getByAltText("p1")).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const all = JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}");
        return all["100"]?.chapterId;
      }),
    )
    .toBe("201");

  await page.keyboard.press("ArrowRight");
  await expect(page).toHaveURL(/\/#\/reading\/100\/202/);
  await page.keyboard.press("Backspace");
  await expect(page).toHaveURL(/\/#\/detail\/202$/);
  await page.getByRole("button", { name: "返回", exact: true }).click();
  await expect(page).toHaveURL(/\/#\/home\/home$/);
});

test("detail migrates aliased progress to the canonical work id", async ({ page }) => {
  await installTauriMock(page, {
    albumId: "202",
    albumSeriesId: "100",
    albumSeries: [
      { id: "201", sort: 1, name: "One", images: ["00001.jpg"] },
      { id: "202", sort: 2, name: "Two", images: ["00001.jpg"] },
    ],
    readProgress: {
      "202": {
        updatedAt: 123456,
        chapterId: "202",
        pageIndex: 7,
      },
    },
  });

  await page.goto("/#/detail/202");
  await expect(page.getByRole("button", { name: "继续阅读", exact: true }).first()).toBeVisible();
  await expect
    .poll(() =>
      page.evaluate(() => {
        const all = JSON.parse(localStorage.getItem("jm_read_progress_v1") ?? "{}");
        return {
          canonicalChapter: all["100"]?.chapterId,
          canonicalPage: all["100"]?.pageIndex,
          aliasExists: Boolean(all["202"]),
        };
      }),
    )
    .toEqual({ canonicalChapter: "202", canonicalPage: 7, aliasExists: false });
});

test("local favorites filter/sort tabs persist in localStorage", async ({ page }) => {
  await installTauriMock(page, {
    favorites: [
      {
        aid: "10001",
        title: "Alpha",
        author: "A",
        coverUrl: "",
        addedAt: 100,
        updatedAt: 100,
        latestChapterSort: "12",
      },
      {
        aid: "10002",
        title: "Beta",
        author: "B",
        coverUrl: "",
        addedAt: 200,
        updatedAt: 200,
        latestChapterSort: null,
      },
    ],
    readProgress: {
      "10001": { updatedAt: 300, chapterId: "10001", pageIndex: 1 },
      "10002": { updatedAt: 50, chapterId: "10002", pageIndex: 1 },
    },
  });

  await page.goto("/#/home/local_favorites");
  await expect(page.getByRole("button", { name: "多话", exact: true })).toBeVisible();

  await page.getByRole("button", { name: "多话", exact: true }).click();
  await page.getByRole("button", { name: "收藏时间", exact: true }).click();

  await expect(page.getByRole("button", { name: "多话", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(page.getByRole("button", { name: "收藏时间", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );

  await expect
    .poll(async () =>
      page.evaluate(() => ({
        typeFilter: localStorage.getItem("jm_type_local_favorites"),
        sortMode: localStorage.getItem("jm_sort_local_favorites"),
      })),
    )
    .toEqual({ typeFilter: "multi", sortMode: "addedAt" });

  await page.reload();

  await expect(page.getByRole("button", { name: "多话", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );
  await expect(page.getByRole("button", { name: "收藏时间", exact: true })).toHaveAttribute(
    "aria-pressed",
    "true",
  );

  const calls = await page.evaluate(() => (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>);
  const calledKinds = calls
    .filter((x) => x.cmd === "api_local_favorites_list")
    .map((x) => x.args?.kind)
    .filter(Boolean);
  expect(calledKinds).toContain("multi");
});

test("local favorites list clamps long content without horizontal overflow", async ({ page }) => {
  const longTitle =
    "[超長漢化組] アンソロジー 寝取られ報告されながら驚くアンソロジー " +
    "非常に長いタイトル".repeat(12);
  const longAuthor = [
    "218",
    "akagaisahito",
    "akinosora",
    "asukaren",
    "crow",
    "glycogen",
    "hinamori",
    "hiroaki",
    "hizukiakira",
    "kakinonashiko",
    "kamushi",
    "karl",
    "kosyo",
    "kumaashis",
    "kuriharakenshirou",
    "kuronomiki",
    "mutsutake",
    "verylongauthornamewithoutbreakpoints".repeat(8),
  ].join(", ");

  await installTauriMock(page, {
    favorites: [
      {
        aid: "777001",
        title: longTitle,
        author: longAuthor,
        coverUrl: "",
        addedAt: 100,
        updatedAt: 100,
        latestChapterSort: null,
      },
    ],
  });

  await page.goto("/#/home/local_favorites");
  await expect(page.getByText(/AID：777001/)).toBeVisible();

  const overflow = await page.evaluate(() => ({
    html: document.documentElement.scrollWidth - document.documentElement.clientWidth,
    body: document.body.scrollWidth - document.body.clientWidth,
  }));
  expect(overflow.html).toBeLessThanOrEqual(1);
  expect(overflow.body).toBeLessThanOrEqual(1);
});

test("settings release build auto-checks update and downloads with progress", async ({ page }) => {
  await installTauriMock(page, {
    appVersion: "0.1.25+jm-20260312-000000",
    updateCheckInfo: {
      currentVersion: "0.1.25+jm-20260312-000000",
      currentTag: "jm-20260312-000000",
      latestTag: "jm-20260312-010000",
      hasUpdate: true,
      asset: {
        name: "jm.apk",
        url: "https://example.com/jm.apk",
        size: 123456,
      },
      isDev: false,
      compareMode: "tag",
      releaseUrl: "https://github.com/alexsunxl/jm-tauri/releases/latest",
    },
    updateDownloadPath: "/tmp/jm.apk",
  });

  await page.goto("/#/home/settings");

  await expect(page.getByText(/版本：0\.1\.25\+jm-20260312-000000（release）/)).toBeVisible();
  await expect
    .poll(async () => {
      return page.evaluate(() => {
        const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
        return calls.filter((x) => x.cmd === "app_update_check").length;
      });
    })
    .toBeGreaterThan(0);

  await page.getByRole("button", { name: "自动更新", exact: true }).click();
  await expect(page.getByText(/正在下载\.\.\./)).toBeVisible();
  await expect(page.getByText(/正在下载\.\.\.\s*\d+%/)).toBeVisible();

  await expect
    .poll(async () => {
      return page.evaluate(() => {
        const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
        const downloadCalls = calls.filter((x) => x.cmd === "app_update_download").length;
        const openCalls = calls.filter((x) => x.cmd === "app_update_open").length;
        return { downloadCalls, openCalls };
      });
    })
    .toEqual({ downloadCalls: 1, openCalls: 1 });
});

test("local favorites multi tab can trigger latest chapter scan", async ({ page }) => {
  await installTauriMock(page, {
    favorites: [
      {
        aid: "30001",
        title: "Gamma",
        author: "G",
        coverUrl: "",
        addedAt: 100,
        updatedAt: 100,
        latestChapterSort: "33",
      },
      {
        aid: "30002",
        title: "Delta",
        author: "D",
        coverUrl: "",
        addedAt: 90,
        updatedAt: 90,
        latestChapterSort: "40",
      },
    ],
  });

  await page.goto("/#/home/local_favorites");

  await expect(page.getByRole("button", { name: "扫描多话最新章节", exact: true })).toHaveCount(0);

  await page.getByRole("button", { name: "多话", exact: true }).click();
  const scanBtn = page.getByRole("button", { name: "扫描多话最新章节", exact: true });
  await expect(scanBtn).toBeVisible();

  await scanBtn.click();

  const scanModal = page.locator(".fixed.inset-0.z-50");
  await expect(scanModal.getByText("扫描多话最新章节", { exact: true })).toBeVisible();
  await expect(scanModal.getByText(/进度：/)).toBeVisible();

  await expect
    .poll(async () =>
      page.evaluate(() => {
        const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
        const scanCount = calls.filter((x) => x.cmd === "api_local_favorites_scan_latest").length;
        const multiListCount = calls.filter(
          (x) => x.cmd === "api_local_favorites_list" && x.args?.kind === "multi",
        ).length;
        return { scanCount, multiListCount };
      }),
    )
    .toEqual({ scanCount: 1, multiListCount: 2 });

  await expect(scanModal.getByText("Gamma", { exact: true })).toBeVisible();
  await expect(scanModal.getByText("扫描完成，最新第33话")).toBeVisible();
  await expect(scanModal.getByText(/进度：\s*2\/2/)).toBeVisible();
  await scanModal.getByRole("button", { name: "关闭", exact: true }).click();
  await expect(scanModal).toHaveCount(0);
});

test("local favorites scan can be cancelled mid-run", async ({ page }) => {
  await installTauriMock(page, {
    favorites: [
      {
        aid: "41001",
        title: "Alpha One",
        author: "Author A",
        coverUrl: "",
        addedAt: 100,
        updatedAt: 100,
        latestChapterSort: "12",
      },
      {
        aid: "41002",
        title: "Beta Two",
        author: "Author B",
        coverUrl: "",
        addedAt: 99,
        updatedAt: 99,
        latestChapterSort: "13",
      },
      {
        aid: "41003",
        title: "Gamma Three",
        author: "Author C",
        coverUrl: "",
        addedAt: 98,
        updatedAt: 98,
        latestChapterSort: "14",
      },
    ],
    scanDelayMs: 220,
  });

  await page.goto("/#/home/local_favorites");
  await page.getByRole("button", { name: "多话", exact: true }).click();
  await page.getByRole("button", { name: "扫描多话最新章节", exact: true }).click();

  const scanModal = page.locator(".fixed.inset-0.z-50");
  await expect(scanModal.getByText("扫描中...", { exact: true })).toBeVisible();

  await scanModal.getByRole("button", { name: "取消扫描", exact: true }).click();

  await expect
    .poll(async () => {
      return page.evaluate(() => {
        const calls = (window as any).__mockInvokeCalls as Array<{ cmd: string; args: any }>;
        const cancelCalls = calls.filter((x) => x.cmd === "api_local_favorites_scan_cancel").length;
        return cancelCalls;
      });
    })
    .toBe(1);

  await expect(scanModal.getByText("扫描已取消").first()).toBeVisible();
  await expect(scanModal.getByRole("button", { name: "关闭", exact: true })).toBeVisible();

  await scanModal.getByRole("button", { name: "关闭", exact: true }).click();
  await expect(scanModal).toHaveCount(0);
});
