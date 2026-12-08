import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

test("cover 1496473 retries a broken cached image and reuses the recovered one", async ({ page }) => {
  await installTauriMock(page);
  const cachePath = "/mock-cover/1496473.jpg";
  let damagedLoads = 0;
  await page.route("**/mock-cover/1496473.jpg*", async (route) => {
    if (new URL(route.request().url()).searchParams.has("cover-retry")) {
      await route.fulfill({
        contentType: "image/svg+xml",
        body: '<svg xmlns="http://www.w3.org/2000/svg" width="3" height="4"><rect width="3" height="4" fill="red"/></svg>',
      });
    } else {
      damagedLoads += 1;
      await route.fulfill({ contentType: "image/jpeg", body: "broken cover" });
    }
  });
  await page.goto("/#/home/history");
  await page.evaluate((path) => {
    const bridge = (window as any).__TAURI_INTERNALS__;
    const original = bridge.invoke;
    const convertFileSrc = bridge.convertFileSrc;
    bridge.invoke = async (command: string, args: { url?: string }) => {
      if (command === "api_cover_cache" && args?.url?.includes("1496473_3x4.jpg")) {
        (window as any).__mockInvokeCalls.push({ cmd: command, args });
        return path;
      }
      return original(command, args);
    };
    bridge.convertFileSrc = (file: string, protocol: string) => file === path ? file : convertFileSrc(file, protocol);
  }, cachePath);
  const cover = page.getByRole("img", { name: "AID 1496473", exact: true });
  const coverCalls = () => page.evaluate(() => (window as any).__mockInvokeCalls.filter(
    (call: { cmd: string; args: { url?: string } }) => call.cmd === "api_cover_cache" && call.args.url?.includes("1496473_3x4.jpg"),
  ).length);

  await page.evaluate(() => { window.location.hash = "/detail/1496473"; });
  await expect(cover).toHaveAttribute("src", /cover-retry=/);
  await expect.poll(() => cover.evaluate((element: HTMLImageElement) => element.naturalWidth)).toBe(3);
  expect(damagedLoads).toBe(1);
  expect(await coverCalls()).toBe(2);

  await page.evaluate(() => { window.location.hash = "/home/history"; });
  await expect(cover).toHaveCount(0);
  await page.evaluate(() => { window.location.hash = "/detail/1496473"; });
  await expect(cover).toHaveAttribute("src", /cover-retry=/);
  await expect.poll(() => cover.evaluate((element: HTMLImageElement) => element.naturalWidth)).toBe(3);
  expect(await coverCalls()).toBe(2);
});
