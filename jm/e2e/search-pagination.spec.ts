import { expect, test } from "@playwright/test";
import type { Page } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

type SearchItem = { id: string; name: string };
type SearchReply = { total: number; content: SearchItem[] } | { error: string };
type SearchCall = { page: number; requestId: string; query: string; sort: string };
type SearchMock = {
  requests: SearchCall[];
  cancelled: string[];
  reply: (page: number, response: SearchReply) => void;
};
type SearchTestWindow = Window & { searchMock: SearchMock; __TAURI_INTERNALS__: {
  invoke: (command: string, args?: Record<string, unknown>) => Promise<unknown>;
} };

const item = (page: number) => ({ id: String(page), name: `结果 ${page}` });

async function openSearch(page: Page, total = 3) {
  await installTauriMock(page);
  await page.goto("/#/home/search");
  await page.evaluate(() => {
    const app = window as unknown as SearchTestWindow;
    const original = app.__TAURI_INTERNALS__.invoke;
    const pending = new Map<number, (response: SearchReply) => void>();
    const mock: SearchMock = {
      requests: [],
      cancelled: [],
      reply(page, response) {
        const finish = pending.get(page);
        if (!finish) throw new Error(`No pending request for page ${page}`);
        pending.delete(page);
        finish(response);
      },
    };
    app.searchMock = mock;
    app.__TAURI_INTERNALS__.invoke = async (command, args) => {
      if (command === "api_search_cancel") {
        mock.cancelled.push(String(args?.requestId));
        return;
      }
      if (command === "api_search") {
        const page = Number(args?.page);
        mock.requests.push({ page, requestId: String(args?.requestId), query: String(args?.searchQuery), sort: String(args?.sort) });
        const result = await new Promise<SearchReply>(resolve => pending.set(page, resolve));
        if ("error" in result) throw new Error(result.error);
        return result;
      }
      return original(command, args);
    };
  });
  await page.getByPlaceholder("输入关键词 / JM12345").fill("分页测试");
  await page.getByRole("button", { name: "搜索", exact: true }).click();
  await waitForRequests(page, [1]);
  await reply(page, 1, { total, content: [item(1)] });
  await expectDisplayed(page, 1);
}

function calls(page: Page) {
  return page.evaluate(() => {
    const mock = (window as unknown as SearchTestWindow).searchMock;
    return { requests: mock.requests, cancelled: mock.cancelled };
  });
}

async function waitForRequests(page: Page, expected: number[]) {
  await expect.poll(async () => (await calls(page)).requests.map((request) => request.page)).toEqual(expected);
}

function reply(page: Page, target: number, response: SearchReply) {
  return page.evaluate(({ target, response }) => {
    (window as unknown as SearchTestWindow).searchMock.reply(target, response);
  }, { target, response });
}

async function expectDisplayed(page: Page, number: number) {
  await expect(page).toHaveURL(new RegExp(`[?&]page=${number}$`));
  await expect(page.getByText(new RegExp(`^搜索 · 共 \\d+ 条 · 第 ${number} 页$`))).toBeVisible();
  await expect(page.getByRole("button", { name: item(number).name, exact: true })).toBeVisible();
}

test.describe("search pagination on mobile", () => {
  test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

  test("next remains usable when the reported total looks like one page", async ({ page }) => {
    await openSearch(page, 1);
    const next = page.getByRole("button", { name: "下一页" });
    await expect(next).toBeEnabled();
    await next.tap();
    await waitForRequests(page, [1, 2]);
    await expect(page.getByRole("status")).toHaveText("正在加载第 2 页…");
    await expectDisplayed(page, 1);
    await reply(page, 2, { total: 1, content: [item(2)] });
    await expectDisplayed(page, 2);
  });
});

test("rapid next clicks cancel page two and ignore its late response", async ({ page }) => {
  await openSearch(page);
  const next = page.getByRole("button", { name: "下一页" });
  const status = page.getByRole("status");
  await next.click();
  await waitForRequests(page, [1, 2]);
  await expect(status).toHaveText("正在加载第 2 页…");
  await expectDisplayed(page, 1);

  await next.click();
  await waitForRequests(page, [1, 2, 3]);
  await expect(status).toHaveText("已取消加载第 2 页，正在加载第 3 页…");
  const { requests } = await calls(page);
  await expect.poll(async () => (await calls(page)).cancelled).toEqual([requests[1].requestId]);
  await expectDisplayed(page, 1);

  await reply(page, 3, { total: 3, content: [item(3)] });
  await expectDisplayed(page, 3);
  await expect(next).toBeEnabled();
  await reply(page, 2, { total: 3, content: [item(2)] });
  await expectDisplayed(page, 3);
  await expect(page.getByRole("button", { name: item(2).name, exact: true })).toHaveCount(0);
  await expect(status).toBeEmpty();
});

test("a failed page keeps the current results and retry requests the same page", async ({ page }) => {
  await openSearch(page);
  await page.getByRole("button", { name: "下一页" }).click();
  await waitForRequests(page, [1, 2]);
  await reply(page, 2, { error: "网络超时" });
  await expect(page.getByRole("alert")).toHaveText("第 2 页加载失败：网络超时");
  await expectDisplayed(page, 1);

  await page.getByRole("button", { name: "重试第 2 页" }).click();
  await waitForRequests(page, [1, 2, 2]);
  const { requests, cancelled } = await calls(page);
  expect(requests[2].requestId).not.toBe(requests[1].requestId);
  expect(cancelled).toEqual([]);
  await expect(page.getByRole("status")).toHaveText("正在加载第 2 页…");
  await reply(page, 2, { total: 3, content: [item(2)] });
  await expectDisplayed(page, 2);
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("changing the sort after a failed search keeps the latest submitted query", async ({ page }) => {
  await openSearch(page);
  await page.getByPlaceholder("输入关键词 / JM12345").fill("新关键词");
  await page.getByRole("button", { name: "搜索", exact: true }).click();
  await waitForRequests(page, [1, 1]);
  await reply(page, 1, { error: "网络超时" });
  await expect(page.getByRole("alert")).toContainText("第 1 页加载失败");
  await expectDisplayed(page, 1);

  await page.getByRole("combobox").selectOption("mv");
  await waitForRequests(page, [1, 1, 1]);
  expect((await calls(page)).requests.at(-1)).toMatchObject({ query: "新关键词", sort: "mv" });
  await reply(page, 1, { total: 1, content: [{ id: "10", name: "新关键词的结果" }] });
  await expect(page).toHaveURL(/[?&]sort=mv&page=1$/);
  await expect(page.getByRole("button", { name: "新关键词的结果", exact: true })).toBeVisible();
});

test("previous while loading returns immediately to the displayed page", async ({ page }) => {
  await openSearch(page);
  await page.getByRole("button", { name: "下一页" }).click();
  await waitForRequests(page, [1, 2]);
  await page.getByRole("button", { name: "上一页" }).click();
  await expect(page.getByRole("status")).toHaveText("已取消加载第 2 页，当前显示第 1 页。");
  await reply(page, 2, { error: "login expired" });
  await expectDisplayed(page, 1);
  expect((await calls(page)).requests.map(({ page }) => page)).toEqual([1, 2]);
});

test("a duplicate server page is reported and does not advance the displayed page", async ({ page }) => {
  await openSearch(page);
  await page.getByRole("button", { name: "下一页" }).click();
  await waitForRequests(page, [1, 2]);
  await reply(page, 2, { total: 3, content: [item(1)] });
  await expect(page.getByRole("alert")).toHaveText("第 2 页加载失败：服务器返回了与当前页相同的结果");
  await expectDisplayed(page, 1);
  await expect(page.getByRole("button", { name: "重试第 2 页" })).toBeEnabled();
});

test("an empty page stays on the current page when the server confirms the end", async ({ page }) => {
  await openSearch(page, 1);
  const next = page.getByRole("button", { name: "下一页" });
  await next.click();
  await waitForRequests(page, [1, 2]);
  await reply(page, 2, { total: 1, content: [] });
  await expect(page.getByRole("status")).toHaveText("已到最后一页。");
  await expectDisplayed(page, 1);
  await expect(next).toBeDisabled();
});

test("a server that repeats the actual last page confirms the boundary", async ({ page }) => {
  await openSearch(page, 2);
  const next = page.getByRole("button", { name: "下一页" });
  await next.click();
  await waitForRequests(page, [1, 2]);
  await reply(page, 2, { total: 2, content: [item(2)] });
  await expectDisplayed(page, 2);

  await next.click();
  await waitForRequests(page, [1, 2, 3]);
  await reply(page, 3, { total: 2, content: [item(2)] });
  await expect(page.getByRole("status")).toHaveText("已到最后一页。");
  await expectDisplayed(page, 2);
  await expect(next).toBeDisabled();
});

test("skipping past the end displays the verified last page instead of the requested page", async ({ page }) => {
  await openSearch(page, 2);
  const next = page.getByRole("button", { name: "下一页" });
  const status = page.getByRole("status");
  await next.click();
  await waitForRequests(page, [1, 2]);
  await next.click();
  await waitForRequests(page, [1, 2, 3]);
  await expect(status).toHaveText("已取消加载第 2 页，正在加载第 3 页…");
  await reply(page, 2, { error: "cancelled" });
  await reply(page, 3, { total: 2, content: [item(2)] });
  await waitForRequests(page, [1, 2, 3, 2]);
  await expectDisplayed(page, 1);
  await reply(page, 2, { total: 2, content: [item(2)] });
  await expectDisplayed(page, 2);
  await expect(status).toHaveText("已到最后一页。");
  await expect(next).toBeDisabled();
});
