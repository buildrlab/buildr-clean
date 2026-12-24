/** Sizes count in thousands, as Finder does and as disks are sold. */
export function size(bytes: number): string {
  const units = ["B", "KB", "MB", "GB", "TB"];
  let n = bytes, i = 0;
  while (n >= 999.5 && i < units.length - 1) { n /= 1000; i++; }
  return `${i >= 3 && n < 100 ? n.toFixed(1) : Math.round(n)} ${units[i]}`;
}

export const count = (n: number, one: string, many = `${one}s`) => `${n.toLocaleString()} ${n === 1 ? one : many}`;

export function ago(seconds: number, now = Date.now() / 1000): string {
  if (!seconds) return "unknown";
  const days = Math.floor((now - seconds) / 86400);
  if (days < 1) return "today";
  if (days === 1) return "yesterday";
  if (days < 60) return `${days} days ago`;
  if (days < 730) return `${Math.round(days / 30.4)} months ago`;
  return `${Math.floor(days / 365)} years ago`;
}

export const when = (seconds: number) =>
  new Date(seconds * 1000).toLocaleString(undefined, { day: "numeric", month: "short", hour: "2-digit", minute: "2-digit" });

/** Shortens a path for reading: the home folder becomes ~. */
export function short(path: string, home: string): string {
  return path.startsWith(home) ? `~${path.slice(home.length)}` : path;
}

export const fileName = (path: string) => path.split(/[\\/]/).pop() || path;
export const folderOf = (path: string) => path.slice(0, Math.max(0, path.length - fileName(path).length - 1));
export const sum = <T,>(list: T[], of: (t: T) => number) => list.reduce((n, t) => n + of(t), 0);
