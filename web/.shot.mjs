import { chromium } from "playwright";
const [,, tag, ...stories] = process.argv;
const browser = await chromium.launch();
const sizes = { desk: { width: 1440, height: 900 }, phone: { width: 390, height: 844 } };
for (const spec of stories) {
  const [id, size, open] = spec.split(":");
  const page = await browser.newPage({ viewport: sizes[size], hasTouch: size === "phone", isMobile: size === "phone" });
  await page.goto(`http://localhost:6107/iframe.html?id=${id}&viewMode=story`, { waitUntil: "networkidle" });
  await page.waitForTimeout(2500);
  if (open === "open") {
    await page.locator('header [title="Questions"]').first().click();
    await page.waitForTimeout(1500);
  }
  const out = `${process.env.TMPDIR}/shots/${tag}-${id.split("--")[1]}-${size}${open ? "-open" : ""}.png`;
  await page.screenshot({ path: out });
  console.log(out);
  await page.close();
}
await browser.close();
