import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

test("one account can add a tag in detail and remove it from online favorites", async ({ page }) => {
  await installTauriMock(page, { albumTags: { "123": ["東方"] } });
  await page.goto("/#/detail/123");
  const add = page.getByRole("button", { name: "收藏标签 東方", exact: true });
  await add.click();
  await expect(page.getByRole("button", { name: "取消收藏标签 東方", exact: true })).toHaveAttribute("aria-pressed", "true");

  await page.evaluate(() => { location.hash = "/home/favorites"; });
  const types = page.getByRole("group", { name: "收藏类型" });
  await expect(types.getByRole("button", { name: "漫画" })).toHaveAttribute("aria-pressed", "true");
  await types.getByRole("button", { name: "标签" }).click();
  await expect(page.getByText("收藏的标签", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "東方", exact: true })).toBeVisible();
  await page.getByRole("button", { name: "取消收藏标签 東方", exact: true }).click();
  await expect(page.getByText("还没有收藏标签，可在漫画详情页收藏。", { exact: true })).toBeVisible();

  await page.evaluate(() => { location.hash = "/detail/123"; });
  await expect(add).toHaveAttribute("aria-pressed", "false");
  await add.click();
  await page.getByRole("button", { name: "取消收藏标签 東方", exact: true }).click();
  await expect(add).toBeEnabled();
});

test("refresh reads account changes and opens a tag search", async ({ page }) => {
  await installTauriMock(page, { searchItems: [{ id: "321", name: "匹配的漫画", author: "作者" }] });
  await page.goto("/#/home/favorites?view=tags");
  await expect(page.getByText("还没有收藏标签，可在漫画详情页收藏。", { exact: true })).toBeVisible();

  await page.evaluate(() => (window as any).__mockAddOnlineFavoriteTag("東方"));
  await page.getByRole("button", { name: "刷新标签", exact: true }).click();
  await page.getByRole("button", { name: "東方", exact: true }).click();
  await expect(page).toHaveURL(/\/home\/search\?.*mode=tag/);
  await expect(page.getByText(/标签搜索 · 共 1 条/)).toBeVisible();
  await expect(page.getByRole("button", { name: "匹配的漫画" })).toBeVisible();
  await page.getByRole("combobox").selectOption("mv");
  await expect.poll(() => page.evaluate(() => (window as any).__mockInvokeCalls
    .filter(({ cmd }: { cmd: string }) => cmd === "api_search")
    .map(({ args }: { args: { searchQuery: string; sort: string; tagsOnly: boolean } }) => [args.searchQuery, args.sort, args.tagsOnly]))
  ).toEqual([["東方", "mr", true], ["東方", "mv", true]]);
});

test("a failed tag update keeps the previous state and allows retry", async ({ page }) => {
  await installTauriMock(page, { albumTags: { "123": ["東方"] }, failFirstOnlineTagUpdate: true });
  await page.goto("/#/detail/123");
  const add = page.getByRole("button", { name: "收藏标签 東方", exact: true });
  await add.click();
  await expect(page.getByText("标签收藏操作失败：同步超时")).toBeVisible();
  await expect(add).toHaveAttribute("aria-pressed", "false");
  await add.click();
  await expect(page.getByRole("button", { name: "取消收藏标签 東方", exact: true })).toBeEnabled();
});

test("guests see the account requirement and do not call the online tag endpoint", async ({ page }) => {
  await installTauriMock(page, { guest: true, albumTags: { "123": ["東方"] } });
  await page.goto("/#/home/favorites");
  await expect(page.getByText("登录账号后可查看在线漫画收藏。")).toBeVisible();
  await page.getByRole("group", { name: "收藏类型" }).getByRole("button", { name: "标签" }).click();
  await expect(page.getByText("登录账号后可查看收藏的标签。")).toBeVisible();
  await page.evaluate(() => { location.hash = "/detail/123"; });
  await expect(page.getByRole("button", { name: "東方", exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: /收藏标签 東方/ })).toHaveCount(0);
  expect(await page.evaluate(() => (window as any).__mockInvokeCalls
    .some(({ cmd }: { cmd: string }) => cmd.startsWith("api_online_favorite_tag")))).toBe(false);
});
