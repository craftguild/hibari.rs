export function duration(time: number) {
  if (!Number.isFinite(time) || time < 0) return "–:–";
  const minutes = Math.floor(time / 60);
  return `${minutes}:${String(Math.floor(time % 60)).padStart(2, "0")}`;
}

export function size(bytes: number) {
  return `${(bytes / 1048576).toLocaleString("en-US", { maximumFractionDigits: 1 })} MiB`;
}

export function itemCount(count: number) {
  return `${count.toLocaleString("en-US")} ${count === 1 ? "item" : "items"}`;
}
