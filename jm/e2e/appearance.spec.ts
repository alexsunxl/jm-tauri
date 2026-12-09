import { expect, test } from "@playwright/test";
import { installTauriMock } from "./support/tauriMock";

test.use({ viewport: { width: 390, height: 844 }, isMobile: true, hasTouch: true });

test("system appearance follows changes while explicit themes override it and persist", async ({ page }) => {
  await installTauriMock(page);
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/#/home/settings");
  const root = page.locator("html");
  const panel = page.getByText("账号", { exact: true }).locator("..");
  const systemTheme = page.getByRole("radio", { name: "跟随系统" });
  const light = page.getByRole("radio", { name: "浅色" });
  const dark = page.getByRole("radio", { name: "深色" });

  await expect(systemTheme).toBeChecked();
  await expect(root).toHaveAttribute("data-theme", "dark");
  await expect(panel).toHaveCSS("background-color", "rgb(27, 27, 31)");
  await expect(page.locator(".mobile-bottom-nav")).toHaveCSS("background-color", "rgba(27, 27, 31, 0.95)");
  await page.emulateMedia({ colorScheme: "light" });
  await expect(root).toHaveAttribute("data-theme", "light");

  await dark.check();
  await expect(root).toHaveAttribute("data-theme", "dark");
  await expect.poll(() => page.evaluate(() =>
    (window as any).__mockInvokeCalls.filter(({ cmd }: { cmd: string }) => cmd === "app_set_appearance").at(-1)?.args,
  )).toEqual({ mode: "dark", dark: true });
  await page.reload();
  await expect(dark).toBeChecked();
  await expect(root).toHaveAttribute("data-theme", "dark");

  await page.emulateMedia({ colorScheme: "dark" });
  await light.check();
  await expect(root).toHaveAttribute("data-theme", "light");
  await expect(panel).toHaveCSS("background-color", "rgb(255, 255, 255)");
  await systemTheme.check();
  await expect(root).toHaveAttribute("data-theme", "dark");
});

test("dark appearance also reaches comic detail and the reader on mobile", async ({ page }) => {
  await installTauriMock(page);
  await page.emulateMedia({ colorScheme: "dark" });
  await page.goto("/#/detail/123");
  await expect(page.getByText("信息", { exact: true }).locator("..")).toHaveCSS("background-color", "rgb(27, 27, 31)");
  await page.getByRole("button", { name: "阅读", exact: true }).first().tap();
  await expect(page.getByAltText("p1")).toBeVisible();
  await expect(page.locator(".safe-area-top").first()).toHaveCSS("background-color", "rgb(16, 16, 19)");
});
