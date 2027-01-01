import { createClient } from "graphql-ws";
import { getSdk, UpdatesDocument } from "./generated/hibari/operations";
import type { UpdatesSubscription } from "./generated/hibari/schema";

type Options = Pick<RequestInit, "signal" | "keepalive">;

export class GraphError extends Error {
  constructor(message: string, readonly code?: string) {
    super(message);
  }
}

export const api = getSdk<Options>(async <R, V>(query: string, variables?: V, options?: Options): Promise<R> => {
  const response = await fetch("/graphql", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ query, variables }),
    ...options,
  });
  if (!response.ok) throw new Error("Could not reach the server.");
  const result: { data?: R; errors?: { message: string; extensions?: { code: string } }[] } = await response.json();
  const error = result.errors?.[0];
  if (error) throw new GraphError(error.message, error.extensions?.code);
  if (!result.data) throw new Error("Missing server response.");
  return result.data;
});

export function subscribe(onUpdate: (data: UpdatesSubscription["updates"]) => void, disconnected: () => void) {
  const client = createClient({
    url: () => new URL("/graphql", location.href).href.replace(/^http/, "ws"),
    retryAttempts: Infinity,
    on: { closed: disconnected },
  });
  const stop = client.subscribe<UpdatesSubscription>({ query: UpdatesDocument }, {
    next: result => {
      if (result.data) onUpdate(result.data.updates);
      else disconnected();
    },
    error: disconnected,
    complete: disconnected,
  });
  return () => {
    stop();
    void client.dispose();
  };
}
