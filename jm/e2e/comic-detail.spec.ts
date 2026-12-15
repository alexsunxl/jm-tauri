import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

const chapters = [
  { id: "202", sort: 1, images: ["00001.jpg"] },
  { id: "203", sort: 2, images: ["00001.jpg"] },
];

test("comment paging and replies use the work ID and refresh details after sending", async ({ page }) => {
  await installTauriMock(page, {
    albumSeriesId: "100",
    albumSeries: chapters,
    commentPages: [
      [{ CID: 7, username: "甲", content: "<b>第一条</b><img src='data:text/plain,blocked'>" }],
      [{ cid: "8", username: "乙", content: "第二条", replies: [{ comment_id: 9, username: "丙", content: "跟帖" }] }],
    ],
  });
  await page.goto("/#/detail/202");
  await expect(page.getByText("第一条", { exact: true })).toBeVisible();
  await expect(page.getByAltText("comment", { exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: "下一页" }).click();
  await expect(page.getByText("跟帖", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "回复", exact: true }).last().click();
  await expect(page.getByText("回复 @ 丙")).toBeVisible();
  const input = page.getByPlaceholder("写下你的评论...");
  await input.fill("  收到  ");
  await page.getByRole("button", { name: "发送", exact: true }).click();
  await expect(page.getByText("评论已发送")).toBeVisible();
  await expect(input).toHaveValue("");
  await expect(page.getByText("第一条", { exact: true })).toBeVisible();
  const calls = await page.evaluate(() => (window as any).__mockInvokeCalls as Array<{ cmd: string; args: unknown }>);
  const send = calls.findIndex(({ cmd }) => cmd === "api_comment_send");
  expect(calls[send].args).toMatchObject({ aid: "100", comment: "收到", commentId: "9" });
  expect(calls.slice(send + 1).map(({ cmd }) => cmd)).toEqual(expect.arrayContaining(["api_album", "api_comments"]));
});

test("local favorites use the same work in detail and reader menus", async ({ page }) => {
  await installTauriMock(page, {
    albumSeriesId: "100",
    albumSeries: chapters,
  });
  await page.goto("/#/detail/202");
  const group = page.getByRole("group", { name: "漫画操作" });
  const favorite = group.getByRole("button", { name: "本地收藏" });
  await favorite.click();
  await expect(favorite).toHaveAttribute("aria-pressed", "true");
  await group.getByRole("button", { name: "从第1话开始", exact: true }).click();
  await expect(page).toHaveURL(/\/reading\/100\/202/);
  await expect(page.locator('[data-reading-chapter="202"] img[alt="p1"]')).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator(".fixed.left-0.right-0.bottom-0.z-50")).toHaveClass(/opacity-100/);
  await page.getByRole("button", { name: "取消本地", exact: true }).click();
  await expect(page.getByText("已取消本地收藏")).toBeVisible();
  await page.getByRole("button", { name: "返回详情" }).click();
  await expect(favorite).toHaveAttribute("aria-pressed", "false");
  const aids = await page.evaluate(() => (window as any).__mockInvokeCalls
    .filter((call: { cmd: string }) => call.cmd === "api_local_favorite_toggle")
    .map((call: { args: { aid: string } }) => call.args.aid));
  expect(aids).toEqual(["100", "100"]);
});
