export interface Box<T> { item: T; x: number; y: number; w: number; h: number }

/** Squarified treemap: rectangles whose areas match the sizes and that stay close to square. */
export function treemap<T extends { bytes: number }>(items: T[], width: number, height: number): Box<T>[] {
  const list = items.filter((i) => i.bytes > 0).sort((a, b) => b.bytes - a.bytes);
  const total = list.reduce((n, i) => n + i.bytes, 0);
  if (!total || width <= 0 || height <= 0) return [];
  const scale = (width * height) / total;
  const out: Box<T>[] = [];
  let x = 0, y = 0, w = width, h = height, start = 0;
  while (start < list.length) {
    const side = Math.min(w, h);
    let end = start, area = 0, worst = Infinity;
    // Keep adding to this row while its boxes get squarer.
    while (end < list.length) {
      const next = area + list[end].bytes * scale;
      const thick = next / side;
      const ratio = Math.max(...[list[start], list[end]].map((i) => {
        const long = (i.bytes * scale) / thick;
        return Math.max(long / thick, thick / long);
      }));
      if (ratio > worst) break;
      worst = ratio;
      area = next;
      end++;
    }
    const thick = area / side;
    let at = 0;
    for (const item of list.slice(start, end)) {
      const long = (item.bytes * scale) / thick;
      out.push(w >= h ? { item, x, y: y + at, w: thick, h: long } : { item, x: x + at, y, w: long, h: thick });
      at += long;
    }
    if (w >= h) { x += thick; w -= thick; } else { y += thick; h -= thick; }
    start = end;
  }
  return out;
}
