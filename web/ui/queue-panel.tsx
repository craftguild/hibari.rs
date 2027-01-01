import { AudioLines, ListMusic, ListPlus, Trash2, X } from "lucide-react";
import { useCallback, useLayoutEffect, useMemo, useRef, useState, type RefObject } from "react";
import type { QueuePageQuery, QueueRef } from "../generated/hibari/schema";
import type { Player } from "../player.js";
import { duration } from "../format";
import { IconButton } from "./buttons";
import { Cover } from "./cover";
import { rowHeight, useQueuePages } from "./queue-pages";
import { RowMenu, useRowMenu } from "./row-menu";

type Row = QueuePageQuery["queuePage"]["items"][number];

function QueueList({ player, input }: { player: Player; input: QueueRef }) {
  const list = useRef<HTMLDivElement>(null);
  const { rows, error, onScroll } = useQueuePages(player, input, list);
  const { bind, close: closeMenu, target } = useRowMenu<Row>();
  useLayoutEffect(() => closeMenu(), [input, closeMenu]);

  function edit(kind: "jump" | "remove", occurrence: string) {
    player.actions.submit({ kind, input, occurrence });
  }

  return (
    <>
      <div ref={list} onScroll={onScroll} className="min-h-0 flex-1 overflow-y-auto overscroll-contain [overflow-anchor:none]">
        {error && <p role="status" className="p-5 text-slate-600">Could not load the queue.</p>}
        {!rows && !error && <p role="status" className="p-5 text-slate-500">Loading queue…</p>}
        {rows?.map(row => {
          const { item, occurrence, manual } = row;
          const current = occurrence === input.current;
          return (
            <button key={occurrence} type="button" data-occurrence={occurrence}
              {...(current ? { onContextMenu: event => event.preventDefault() } : bind(row))}
              aria-current={current ? "true" : undefined}
              aria-haspopup={current ? undefined : "menu"}
              aria-keyshortcuts={current ? undefined : "Shift+F10"}
              aria-disabled={current || player.pending}
              onClick={() => { if (!current) edit("jump", occurrence); }}
              style={{ height: rowHeight }}
              className={"flex w-full items-center gap-3 px-4 text-left select-none [-webkit-touch-callout:none] focus-visible:-outline-offset-2 " +
                (current ? "bg-violet-50 text-violet-700" : "hover:bg-slate-50")}>
              <Cover item={item} current={current} />
              <span className="min-w-0 flex-1">
                <strong className="block truncate track-title">{item.title}</strong>
                {item.artist && <span className="block truncate text-slate-500">{item.artist}</span>}
              </span>
              {current ? <AudioLines size={16} aria-label="Now playing" /> :
                manual && <ListPlus size={16} aria-label="Manually added" className="text-violet-600" />}
              <time className="text-slate-500 tabular-nums">{duration(Number(item.durationMs) / 1000 || NaN)}</time>
            </button>
          );
        })}
      </div>
      {target && (
        <RowMenu target={target} close={closeMenu} commands={[{
          label: "Remove from Queue", icon: Trash2, disabled: player.pending,
          run: () => edit("remove", target!.item.occurrence),
        }]} />
      )}
    </>
  );
}

function QueuePanel({ player, trigger, close }: {
  player: Player | null;
  trigger: RefObject<HTMLButtonElement | null>;
  close(): void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const safeArea = useRef<HTMLDivElement>(null);
  const queue = player?.queue?.id;
  const session = player?.session;
  const current = player?.current?.occurrence;
  const input = useMemo(() => queue && session && current ? { session, queue, current } : null, [session, queue, current]);

  useLayoutEffect(() => {
    const panel = ref.current!;
    const button = trigger.current!;
    panel.showPopover();
    const viewport = window.visualViewport;
    const position = () => {
      const anchor = button.getBoundingClientRect();
      const center = anchor.left + anchor.width / 2;
      const mobile = window.innerWidth < 768;
      const padding = getComputedStyle(safeArea.current!);
      const gap = mobile ? 8 : 12;
      const top = Math.max(gap, parseFloat(padding.paddingTop));
      const start = Math.max(gap, parseFloat(padding.paddingLeft));
      const end = Math.max(gap, parseFloat(padding.paddingRight));
      const width = mobile ? window.innerWidth - start - end : 384;
      const left = Math.max(start, Math.min(center - width / 2, window.innerWidth - width - end));
      const height = Math.max(104, Math.min(mobile ? Infinity : 512, anchor.top - 12 - top));
      panel.style.width = width + "px";
      panel.style.height = height + "px";
      panel.style.left = left + "px";
      panel.style.top = Math.max(top, anchor.top - height - 12) + "px";
      panel.style.setProperty("--arrow", center - left + "px");
    };
    const observer = new ResizeObserver(position);
    observer.observe(button.closest("footer")!);
    position();
    panel.querySelector("button")?.focus({ preventScroll: true });
    window.addEventListener("resize", position);
    viewport?.addEventListener("resize", position);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", position);
      viewport?.removeEventListener("resize", position);
      panel.hidePopover();
    };
  }, [trigger]);

  return (
    <div ref={ref} id="queue-panel" popover="manual" role="dialog" aria-labelledby="queue-heading"
      className="fixed inset-auto m-0 overflow-visible rounded-control bg-white text-xs text-ink shadow-island">
      <div ref={safeArea} aria-hidden className="absolute invisible pt-[env(safe-area-inset-top)] pr-[env(safe-area-inset-right)] pl-[env(safe-area-inset-left)]" />
      <span aria-hidden className="absolute -bottom-1.5 left-[var(--arrow)] size-3 -translate-x-1/2 rotate-45 bg-white" />
      <div className="relative flex h-full flex-col overflow-hidden rounded-control bg-white">
        <header className="flex shrink-0 items-center justify-between border-b border-slate-100 py-1 pr-2 pl-4">
          <h2 id="queue-heading" className="text-lg font-semibold">Queue</h2>
          <IconButton aria-label="Close queue" onClick={close}><X size={19} aria-hidden /></IconButton>
        </header>
        {player && input ? <QueueList player={player} input={input} /> : (
          <div role="status" className="flex flex-1 flex-col items-center justify-center gap-2 text-slate-500">
            <ListMusic size={28} aria-hidden className="text-slate-400" />
            <p>Your queue is empty</p>
          </div>
        )}
      </div>
    </div>
  );
}

export function QueueButton({ player }: { player: Player | null }) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => {
    setOpen(false);
    trigger.current?.focus({ preventScroll: true });
  }, []);
  return (
    <>
      <IconButton id="queue" ref={trigger} title="Queue" aria-label="Queue" aria-expanded={open}
        aria-controls={open ? "queue-panel" : undefined} aria-haspopup="dialog" aria-pressed={open}
        onClick={() => setOpen(value => !value)}>
        <ListMusic size={19} aria-hidden />
      </IconButton>
      {open && <QueuePanel player={player} trigger={trigger} close={close} />}
    </>
  );
}
