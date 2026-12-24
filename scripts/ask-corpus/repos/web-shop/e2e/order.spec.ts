import { expect, test } from "@playwright/test";

test("guest can order", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", { name: "カートに入れる" }).first().click();
  await page.getByRole("link", { name: "購入手続き" }).click();
  await page.getByRole("textbox").fill("guest@example.com");
  await page.getByRole("button", { name: "注文する" }).click();
  await expect(page.getByText("ありがとうございました")).toBeVisible();
});
