import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import type { QueuePageQuery, QueueRef } from "../generated/hibari/schema";
import { api, GraphError } from "../graphql";
import type { Player } from "../player.js";

type Page = QueuePageQuery["queuePage"];
export const rowHeight = 56;
const pageLimit = 3;

interface Window {
  input: QueueRef;
  pages: Page[];
  // Keep only the cursors of pages that have scrolled out of view.
  cursors: string[];
  scrollTop: number;
}

export function useQueuePages(player: Player, input: QueueRef, list: RefObject<HTMLDivElement | null>) {
  const [view, setView] = useState<Window>();
  const [error, setError] = useState(false);
  const current = useRef<Window>(undefined);
  const scroll = useRef<() => void>(undefined);
  const repeat = player.repeat;

  useLayoutEffect(() => {
    current.current = view;
    if (list.current && view) list.current.scrollTop = view.scrollTop;
  }, [view, list]);

  useLayoutEffect(() => {
    const element = list.current!;
    const controller = new AbortController();
    const { signal } = controller;
    let loading = false;
    setError(false);

    async function fetchPage(after: string | null = null) {
      return (await api.QueuePage({ input, after }, { signal })).queuePage;
    }

    async function refresh() {
      await player.sync;
      if (signal.aborted) return;
      const previous = current.current;
      const preserve = previous?.input.queue === input.queue && repeat !== "one";
      const rows = preserve ? previous.pages.flatMap(page => page.items) : [];
      let cursors = preserve && element.scrollTop >= rowHeight ? previous.cursors : [];
      const after = cursors.at(-1);
      // When playback moves, keep the visible occurrence in place even across a page boundary.
      let pages = [await fetchPage(after).catch(error => {
        if (!after || !(error instanceof GraphError) || error.code !== "STALE_POSITION") throw error;
        cursors = [];
        return fetchPage();
      })];
      while (!signal.aborted) {
        // A scroll during a page request supersedes the previous anchor.
        const offset = preserve ? element.scrollTop : 0;
        if (offset < rowHeight && cursors.length) {
          cursors = [];
          pages = [await fetchPage()];
          continue;
        }
        const anchor = offset >= rowHeight ? rows[Math.floor(offset / rowHeight)] : undefined;
        const index = pages.flatMap(page => page.items).findIndex(row => row.occurrence === anchor?.occurrence);
        const next = pages.at(-1)?.next;
        if (anchor && index < 0 && pages.length < pageLimit && next) {
          pages.push(await fetchPage(next));
          continue;
        }
        const scrollTop = index < 0 ? 0 : index * rowHeight + offset % rowHeight;
        setView({ input, pages, cursors, scrollTop });
        return;
      }
    }

    async function extend() {
      const window = current.current;
      if (!window || window.input !== input) return;
      const { pages, cursors } = window;
      const up = element.scrollTop < 2 * rowHeight && cursors.length > 0;
      const down = element.scrollHeight - element.clientHeight - element.scrollTop < 2 * rowHeight;
      const after = up ? cursors.at(-2) : pages.at(-1)?.next;
      if (!up && (!down || !after)) return;
      const page = await fetchPage(after);
      if (signal.aborted) return;
      const next = up ? [page, ...pages] : [...pages, page];
      const dropped = next.length > pageLimit && !up ? next[0] : undefined;
      const scrollTop = element.scrollTop + rowHeight * (up ? page.items.length : -(dropped?.items.length ?? 0));
      const history = up ? cursors.slice(0, -1) : dropped ? [...cursors, dropped.next!] : cursors;
      setView({ input, pages: up ? next.slice(0, pageLimit) : next.slice(-pageLimit), cursors: history, scrollTop });
    }

    function load(task: () => Promise<void>) {
      if (loading || signal.aborted) return;
      loading = true;
      task().catch(() => {
        if (!signal.aborted) setError(true);
      }).finally(() => { loading = false; });
    }
    scroll.current = () => load(extend);
    load(refresh);
    return () => controller.abort();
  }, [input, list, player, repeat]);

  return { rows: view?.pages.flatMap(page => page.items), error, onScroll: () => scroll.current?.() };
}
