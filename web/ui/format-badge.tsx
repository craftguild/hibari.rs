import type { Entry, Item } from "../player.js";

export function originalFormat(item: Item) {
  const container = item.mime.split("/")[1].replace("x-", "").toUpperCase();
  const names: Record<string, string> = {
    MPEG: item.audio, QUICKTIME: "MOV", MSVIDEO: "AVI", MATROSKA: item.video ? "MKV" : "MKA", MP2T: "TS",
  };
  return names[container] ?? container;
}

export function FormatBadge({ item, entry }: { item: Item; entry?: Entry }) {
  const format = entry && entry.profile !== "original"
    ? entry.profile.split("-")[0].toUpperCase()
    : originalFormat(item);
  return (
    <span
      id={entry ? "format" : undefined}
      className="inline-block max-w-24 shrink-0 truncate rounded-control bg-slate-100 px-2 py-0.5 align-middle text-xs font-medium text-slate-600"
    >
      {format}
    </span>
  );
}
