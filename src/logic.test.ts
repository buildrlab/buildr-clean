import { describe, expect, it } from "vitest";
import { ago, fileName, folderOf, short, size } from "./format";
import { treemap } from "./treemap";

describe("format", () => {
  it("writes sizes the way Finder does", () => {
    expect([0, 999, 1500, 2_345_000, 1_250_000_000, 250_000_000_000, 999_600_000].map(size)).toEqual(["0 B", "999 B", "2 KB", "2 MB", "1.3 GB", "250 GB", "1.0 GB"]);
  });
  it("handles paths from both systems", () => {
    expect(fileName("C:\\Users\\sam\\a.txt")).toBe("a.txt");
    expect(folderOf("/Users/sam/a.txt")).toBe("/Users/sam");
    expect(short("/Users/sam/a", "/Users/sam")).toBe("~/a");
  });
  it("says how long ago", () => {
    const now = 1e9;
    expect([0, now, now - 86400, now - 86400 * 10, now - 86400 * 100, now - 86400 * 800].map((t) => ago(t, now))).toEqual(["unknown", "today", "yesterday", "10 days ago", "3 months ago", "2 years ago"]);
  });
});

describe("treemap", () => {
  const boxes = treemap([50, 30, 10, 5, 5, 0].map((bytes) => ({ bytes })), 200, 100);
  it("gives each item its share of the area", () => {
    expect(boxes).toHaveLength(5);
    for (const b of boxes) expect(b.w * b.h).toBeCloseTo((b.item.bytes / 100) * 20000, 5);
  });
  it("stays inside and never overlaps", () => {
    for (const [i, a] of boxes.entries()) {
      expect(a.x + a.w).toBeLessThanOrEqual(200.001);
      expect(a.y + a.h).toBeLessThanOrEqual(100.001);
      for (const b of boxes.slice(i + 1)) {
        const over = Math.min(a.x + a.w, b.x + b.w) - Math.max(a.x, b.x) > 0.001 && Math.min(a.y + a.h, b.y + b.h) - Math.max(a.y, b.y) > 0.001;
        expect(over).toBe(false);
      }
    }
  });
  it("copes with nothing", () => expect(treemap([], 10, 10)).toEqual([]));
});
