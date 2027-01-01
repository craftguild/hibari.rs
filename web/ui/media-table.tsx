import { ChevronDown, ChevronUp, CircleAlert } from "lucide-react";
import { memo } from "react";
import type { LibrarySortInput, LibrarySortKey } from "../generated/hibari/schema";
import type { Item } from "../player.js";
import { duration } from "../format";
import { Cover } from "./cover";
import type { useRowMenu } from "./row-menu";
import { FormatBadge } from "./format-badge";

const columns: Record<LibrarySortKey, string> = {
  TITLE: "Title", ALBUM: "Album", ARTIST: "Artist", DURATION: "Duration",
};

function Headings({ sort, onSort }: { sort: LibrarySortInput | null; onSort(key: LibrarySortKey): void }) {
  const Chevron = sort?.direction === "DESC" ? ChevronDown : ChevronUp;
  return (
    <thead>
      <tr>
        {Object.entries(columns).map(([key, label]) => {
          const active = sort?.key === key;
          return (
            <th
              key={key}
              scope="col"
              aria-sort={active ? (sort.direction === "ASC" ? "ascending" : "descending") : undefined}
            >
              <button
                type="button"
                onClick={() => onSort(key as LibrarySortKey)}
                className={`flex h-10 w-full items-center justify-between gap-1 px-3 font-medium hover:text-violet-700 focus-visible:-outline-offset-2 ${active ? "text-violet-700" : ""}`}
              >
                {label}
                <span
                  aria-hidden="true"
                  className={`inline-flex size-5 shrink-0 items-center justify-center rounded-control bg-violet-100 ${active ? "" : "invisible"}`}
                >
                  <Chevron size={16} />
                </span>
              </button>
            </th>
          );
        })}
        <th scope="col"><span className="sr-only">Format</span></th>
      </tr>
    </thead>
  );
}

const Track = memo(function Track({ item, current, disabled, unavailable, onPlay, onMenu }: {
  item: Item;
  current: boolean;
  disabled: boolean;
  unavailable: boolean;
  onPlay(item: Item): void;
  onMenu: ReturnType<typeof useRowMenu<Item>>["bind"];
}) {
  const reason = "Audio conversion unavailable";
  const blocked = disabled || unavailable;
  const description = unavailable ? `unavailable-${item.id}` : undefined;
  return (
    <tr
      {...onMenu(item)}
      className={`track select-none [-webkit-touch-callout:none] text-slate-600 transition-colors ${unavailable ? "opacity-60" : "cursor-pointer hover:bg-violet-50/70"}`}
      aria-current={current}
      data-id={item.id}
      onClick={blocked ? undefined : () => onPlay(item)}
      title={unavailable ? reason : undefined}
    >
      <td>
        <button
          type="button"
          disabled={blocked}
          aria-haspopup="menu"
          aria-keyshortcuts="Shift+F10"
          aria-describedby={description}
          className="flex w-full items-center gap-3 py-3 text-left focus-visible:-outline-offset-2"
        >
          <Cover item={item} current={current} />
          <strong title={item.title} className={`truncate track-title ${current ? "text-violet-700" : "text-ink"}`}>
            {item.title}
          </strong>
        </button>
      </td>
      <td><span className="block truncate" title={item.album}>{item.album.trim() || "—"}</span></td>
      <td><span className="block truncate" title={item.artist}>{item.artist.trim() || "—"}</span></td>
      <td className="text-right tabular-nums">
        <time>{duration(Number(item.durationMs) / 1000 || NaN)}</time>
      </td>
      <td className="text-right">
        {unavailable && (
          <span id={description} className="mr-1 inline-block align-middle text-amber-700">
            <CircleAlert size={14} aria-hidden />
            <span className="sr-only">{reason}</span>
          </span>
        )}
        <FormatBadge item={item} />
      </td>
    </tr>
  );
});

export function MediaTable({ rows, currentId, disabled, original, sort, onSort, onPlay, onMenu }: {
  rows: Item[];
  currentId?: string;
  disabled: boolean;
  original: boolean;
  sort: LibrarySortInput | null;
  onSort(key: LibrarySortKey): void;
  onPlay(item: Item): void;
  onMenu: ReturnType<typeof useRowMenu<Item>>["bind"];
}) {
  return (
    <table className="media-table w-full min-w-[42rem] table-fixed border-separate border-spacing-0 text-xs" aria-label="Media">
      <colgroup>
        <col className="w-[34%]" />
        <col className="w-[22%]" />
        <col />
        <col className="w-24" />
        <col className="w-24" />
      </colgroup>
      <Headings sort={sort} onSort={onSort} />
      <tbody id="tracks">
        {rows.map(item => (
          <Track
            key={item.id}
            item={item}
            current={item.id === currentId}
            disabled={disabled}
            unavailable={!item.video && !item.convertible && !original}
            onPlay={onPlay}
            onMenu={onMenu}
          />
        ))}
      </tbody>
    </table>
  );
}
