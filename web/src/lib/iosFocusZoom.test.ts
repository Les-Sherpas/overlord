import { afterEach, describe, expect, it } from "vitest";
import { stopIosFocusZoom } from "./iosFocusZoom";

const VIEWPORT = "width=device-width, initial-scale=1.0";
const IPHONE =
  "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1";
const IPAD_AS_MAC =
  "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15";
const ANDROID =
  "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Mobile Safari/537.36";

function viewport(): HTMLMetaElement {
  document.head.innerHTML = `<meta name="viewport" content="${VIEWPORT}" />`;
  return document.head.querySelector("meta") as HTMLMetaElement;
}

afterEach(() => {
  document.head.innerHTML = "";
});

describe("stopIosFocusZoom", () => {
  it("caps the scale on an iPhone, once", () => {
    const meta = viewport();
    stopIosFocusZoom(document, { maxTouchPoints: 5, userAgent: IPHONE });
    stopIosFocusZoom(document, { maxTouchPoints: 5, userAgent: IPHONE });
    expect(meta.content).toBe(`${VIEWPORT}, maximum-scale=1`);
  });

  it("caps it on an iPad, whose agent reads as a Mac's but has touch", () => {
    const meta = viewport();
    stopIosFocusZoom(document, { maxTouchPoints: 5, userAgent: IPAD_AS_MAC });
    expect(meta.content).toBe(`${VIEWPORT}, maximum-scale=1`);
  });

  it("leaves a Macintosh reporting exactly one touch point free to zoom", () => {
    const meta = viewport();
    stopIosFocusZoom(document, { maxTouchPoints: 1, userAgent: IPAD_AS_MAC });
    expect(meta.content).toBe(VIEWPORT);
  });

  it("leaves a Mac and an Android phone free to zoom", () => {
    const meta = viewport();
    stopIosFocusZoom(document, { maxTouchPoints: 0, userAgent: IPAD_AS_MAC });
    stopIosFocusZoom(document, { maxTouchPoints: 5, userAgent: ANDROID });
    expect(meta.content).toBe(VIEWPORT);
  });
});
