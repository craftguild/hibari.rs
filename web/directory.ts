import { useEffect, useState } from "react";
import { api } from "./graphql";
import type { NavigationFragment } from "./generated/hibari/schema";

export type BrowseNode = NavigationFragment["nodes"][number];

export function useNodes(revision: string | null, byArtist: boolean, parent: string | null) {
  const [nodes, setNodes] = useState<BrowseNode[]>([]);
  const [page, setPage] = useState(0);
  const [loadedRevision, setLoadedRevision] = useState(revision);
  const [total, setTotal] = useState(0);
  const [error, setError] = useState(false);
  useEffect(() => {
    if (revision === null) return;
    if (revision !== loadedRevision && page > 0) {
      setPage(0);
      return;
    }
    const controller = new AbortController();
    const { signal } = controller;
    const request = byArtist
      ? api.Artists({ page }, { signal }).then(data => data.artists)
      : api.Folders({ parent, page }, { signal }).then(data => data.folders);
    request.then(data => {
      if (signal.aborted) return;
      setLoadedRevision(data.revision);
      setTotal(data.total);
      setNodes(previous => page === 0 ? data.nodes : [...previous, ...data.nodes]);
      setError(false);
    }).catch(() => {
      if (!signal.aborted) setError(true);
    });
    return () => controller.abort();
  }, [revision, loadedRevision, parent, byArtist, page]);

  return {
    nodes, error,
    more: nodes.length < total ? () => setPage(page + 1) : undefined,
  };
}
