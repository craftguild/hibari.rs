import { memo, useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Search } from "lucide-react";
import type { Status } from "../catalog";
import type { BrowseNode } from "../directory";
import type { AudioInput, LibraryInput, LibraryQuery, LibrarySortKey } from "../generated/hibari/schema";
import { api } from "../graphql";
import type { Item, Player } from "../player.js";
import { loadSort, saveSort } from "../library-sort";
import { Admin } from "./admin";
import { MediaTable } from "./media-table";
import { LibraryNavigation } from "./library-navigation";
import { Toggle } from "./fields";
import { useRowMenu } from "./row-menu";
import { TrackMenu } from "./track-menu";
import { Pagination } from "./pagination";

interface LibraryProps {
  revision: string | null;
  settings?: AudioInput;
  crossfadeSeconds: number;
  onAdmin(open: boolean): void;
  player: Player | null;
  pending: boolean;
  currentId: string | undefined;
  status: Status | null;
  onError(message: string): void;
}

export const Library = memo(function Library({ revision, status, player, pending, currentId, onError, onAdmin, settings, crossfadeSeconds }: LibraryProps) {
  const [query, setQuery] = useState("");
  const [byArtist, setByArtist] = useState(false);
  const [folder, setFolder] = useState<BrowseNode>();
  const [artist, setArtist] = useState<BrowseNode>();
  const [audioOnly, setAudioOnly] = useState(false);
  const [page, setPage] = useState(0);
  const [sort, setSort] = useState(loadSort);
  const { bind, close: closeMenu, target } = useRowMenu<Item>();
  const list = useRef<HTMLDivElement>(null);
  const selected = byArtist ? artist : folder;
  const setSelection = byArtist ? setArtist : setFolder;
  const addGroup = useCallback((node?: BrowseNode) => {
    if (!player || player.pending || revision === null) return;
    onError("");
    const selection: LibraryInput = {
      search: query, musicOnly: audioOnly, page: 0, sort: null,
      folder: byArtist ? null : node?.id ?? null,
      artist: byArtist ? node?.id ?? null : null,
    };
    player.actions.submit({ kind: "add", item: null, selection, revision });
  }, [player, revision, query, audioOnly, byArtist, onError]);
  const navigation = useMemo(() => (
    <LibraryNavigation
      revision={revision}
      selected={selected}
      byArtist={byArtist}
      onAdd={addGroup}
      disabled={!player || pending || revision === null}
      onSwitch={artists => {
        setByArtist(artists);
        setPage(0);
      }}
      onSelect={node => {
        setSelection(node);
        setPage(0);
      }}
    />
  ), [revision, selected, byArtist, setSelection, addGroup, player, pending]);
  const input = useMemo<LibraryInput>(() => ({
    search: query, page, musicOnly: audioOnly, sort,
    folder: byArtist ? null : folder?.id ?? null,
    artist: byArtist ? artist?.id ?? null : null,
  }), [query, page, audioOnly, byArtist, folder, artist, sort]);
  const [result, setResult] = useState<LibraryQuery["library"] | null>(null);
  const [loading, setLoading] = useState(true);
  useEffect(() => {
    if (revision === null) return;
    const controller = new AbortController();
    const { signal } = controller;
    setLoading(true);
    api.Library({ input }, { signal }).then(({ library }) => {
      if (signal.aborted) return;
      setResult(library);
      setLoading(false);
    }).catch(() => {
      if (!signal.aborted) onError("Could not load the library.");
    });
    return () => controller.abort();
  }, [revision, input, onError]);

  const currentPage = result?.page ?? 0;
  const rows = result?.items ?? [];
  useLayoutEffect(() => {
    closeMenu();
    if (list.current) list.current.scrollTop = 0;
  }, [input, currentPage, closeMenu]);

  const select = useCallback((item: Item) => {
    if (!player || player.pending || !result || loading) return;
    onError("");
    player.open(input, item.id, result.revision).catch(error => onError(error.message));
  }, [player, result, loading, input, onError]);

  function changeSort(key: LibrarySortKey) {
    const next = key !== sort?.key ? { key, direction: "ASC" } as const :
      sort.direction === "ASC" ? { key, direction: "DESC" } as const : null;
    setSort(next);
    setPage(0);
    saveSort(next);
  }

  function changeAudio(checked: boolean) {
    setAudioOnly(checked);
    setPage(0);
    player?.setAudioOnly(checked).catch(error => {
      setAudioOnly(!checked);
      onError(error.message);
    });
  }

  return (
    <section id="library" aria-labelledby="library-heading" className="flex min-h-[19rem] flex-1 flex-col gap-4 md:min-h-0 md:gap-5">
      <div className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-[inherit] md:grid-cols-[var(--tree-width)_minmax(0,1fr)_auto_auto]">
        <h1 id="library-heading" className="text-2xl font-semibold tracking-tight sm:text-[1.75rem] sm:leading-10">Library</h1>
        <div className="relative col-start-1 row-start-2 md:col-start-2 md:row-start-1">
          <Search size={18} aria-hidden className="pointer-events-none absolute top-1/2 left-3.5 -translate-y-1/2 text-slate-400" />
          <input
            id="search"
            type="search"
            autoComplete="off"
            className="field pr-3 pl-10 shadow-control placeholder:text-slate-500 sm:h-10"
            placeholder="Title, artist or album"
            aria-label="Search library"
            value={query}
            onChange={event => {
              setQuery(event.target.value);
              setPage(0);
            }}
          />
        </div>
        <Toggle id="audio-only" label="Music Only" checked={audioOnly} disabled={pending} onChange={changeAudio} />
        <Admin crossfadeSeconds={crossfadeSeconds} status={status} player={player} pending={pending} onAdmin={onAdmin} />
      </div>
      <div className="grid min-h-0 flex-1 grid-rows-[auto_minmax(0,1fr)] gap-[inherit] max-md:[container-type:size] md:grid-cols-[var(--tree-width)_minmax(0,1fr)] md:grid-rows-[minmax(0,1fr)]">
        {navigation}
        <div id="media-list" aria-busy={pending || loading} className="flex min-h-0 min-w-0 flex-col overflow-hidden rounded-control border border-slate-100 bg-white shadow-panel">
          <div ref={list} className="min-h-0 flex-1 overflow-auto scroll-pt-10">
            <MediaTable
              rows={rows}
              currentId={currentId}
              disabled={!player || loading}
              original={settings?.format === "ORIGINAL"}
              sort={sort}
              onSort={changeSort}
              onPlay={select}
              onMenu={bind}
            />
            {!rows.length && (
              <p id="empty" role="status" className="px-5 py-10 text-center text-xs text-slate-500">
                {!result ? "Loading library…" : status?.count ? "No matching items." : "No media found. Check your folders in Admin."}
              </p>
            )}
          </div>
          {result && <Pagination total={result.total} page={currentPage} onChange={setPage} />}
        </div>
      </div>
      <TrackMenu
        target={target}
        close={closeMenu}
        disabled={!player || pending || loading || !result ||
          Boolean(target && !target.item.video && !target.item.convertible && settings?.format !== "ORIGINAL")}
        add={item => {
          if (!player || !result) return;
          onError("");
          player.actions.submit({ kind: "add", item, selection: input, revision: result.revision });
        }}
      />
    </section>
  );
});
