import { test, expect } from "./fixture.mjs";
import { open } from "./timeline.mjs";

test.use({ pluginFixtures: true });

const inView = (locator) =>
  locator.evaluate((element) => {
    const box = element.getBoundingClientRect();
    return box.top >= 0 && box.bottom <= window.innerHeight;
  });

test("a draft's link previews scroll in place and never push the input or Send out of the window", async ({
  page,
  app,
}) => {
  await page.setViewportSize({ width: 1280, height: 720 });
  await open(page, app);
  const composer = page.getByRole("textbox", {
    name: "Message #Alpha",
    exact: true,
  });
  const send = page.getByRole("button", { name: "Send message" });
  await composer.click();
  await composer.pressSequentially(
    [1, 2, 3, 4, 5, 6].map((n) => `https://pages.example/${n}`).join(" "),
  );
  const previews = page
    .locator("[data-link-previews]")
    .filter({ has: page.locator("[data-page-card]") });
  const cards = previews.locator("[data-page-card]");
  await expect(cards).toHaveCount(3);
  await previews.getByRole("button", { name: "Show 3 more previews" }).click();
  await expect(cards).toHaveCount(6);

  // Six cards are far taller than the window allows, so the group scrolls.
  expect(await inView(composer)).toBe(true);
  expect(await inView(send)).toBe(true);

  // The fold button at the end of the list is reached by scrolling the group.
  const fewer = previews.getByRole("button", { name: "Show fewer previews" });
  await fewer.scrollIntoViewIfNeeded();
  expect(
    await previews.evaluate((element) => element.scrollTop),
  ).toBeGreaterThan(0);
  expect(await inView(composer)).toBe(true);
  await page.screenshot({ path: test.info().outputPath("expanded.png") });
  await fewer.click();
  await expect(cards).toHaveCount(3);
  expect(await inView(send)).toBe(true);
});

test("removing a draft labeled link's preview keeps its label", async ({
  page,
  app,
}) => {
  await open(page, app);
  const composer = page.getByRole("textbox", {
    name: "Message #Alpha",
    exact: true,
  });
  await composer.click();
  await composer.pressSequentially("See [docs](https://pages.example/1) ");
  const card = page.locator("[data-link-previews] [data-page-card]");
  await expect(card).toHaveCount(1);
  await card.getByRole("button", { name: "Remove preview" }).click();
  await expect(card).toHaveCount(0);
  await expect(composer).toHaveJSProperty(
    "value",
    "See [docs](<https://pages.example/1>) ",
  );
});
