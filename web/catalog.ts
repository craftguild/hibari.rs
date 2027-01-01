import { useEffect, useState } from "react";
import { api, subscribe } from "./graphql";
import type { StatusQuery } from "./generated/hibari/schema";

export type Status = StatusQuery["status"];

export function useCatalog(adminOpen: boolean) {
  const [revision, setRevision] = useState<string | null>(null);
  const [change, setChange] = useState(0);
  const [status, setStatus] = useState<Status | null>(null);
  const [error, setError] = useState("");

  useEffect(() => {
    let connected = false;
    return subscribe(update => {
      setRevision(update.revision);
      setChange(value => value + 1);
      if (!connected) {
        setError("");
        connected = true;
      }
    }, () => {
      connected = false;
      setRevision(null);
      setError("Connection to the server lost. Reconnecting…");
    });
  }, []);

  const refresh = adminOpen || !status ? change : 0;
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    api.Status({}, { signal }).then(({ status }) => {
      if (!signal.aborted) {
        setStatus(status);
        setError("");
      }
    }).catch(() => {
      if (!signal.aborted) setError("Start hibari server to load the library.");
    });
    return () => controller.abort();
  }, [refresh]);

  return { revision, status, error };
}
