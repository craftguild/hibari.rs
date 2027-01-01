/// <reference lib="webworker" />

const worker = /** @type {ServiceWorkerGlobalScope} */ (/** @type {unknown} */ (self));
/** @typedef {{url:string, data:ArrayBuffer, size:number|null, mime:string}} Saved */
/** @type {Map<string,Map<string,Saved>>} */
const active = new Map();

worker.addEventListener('install', event => event.waitUntil(worker.skipWaiting()));
worker.addEventListener('activate', event => event.waitUntil(worker.clients.claim()));
worker.addEventListener('message', event => {
  if (!event.source || !('id' in event.source)) return;
  const id = event.source.id;
  if (event.data === null) {
    active.delete(id);
    return;
  }
  const streams = active.get(id) ?? new Map();
  if (event.data.release) streams.delete(event.data.release);
  else {
    streams.set(event.data.url, event.data);
    event.ports[0]?.postMessage('ready');
  }
  if (streams.size) active.set(id, streams);
  else active.delete(id);
});

worker.addEventListener('fetch', event => {
  const streams = active.get(event.clientId);
  const saved = streams?.get(event.request.url);
  if (!saved || event.request.method !== 'GET') return;
  const range = event.request.headers.get('Range');
  const match = range?.match(/^bytes=(\d+)-(\d*)$/);
  if (range && !match) return;
  const start = Number(match?.[1] ?? 0);
  const end = Math.min(saved.size ?? Infinity, match?.[2] ? Number(match[2]) + 1 : Infinity);
  if (start >= end) return;
  if (!Number.isFinite(end) && start !== 0) return;
  // Chromium can reject a seek that mixes a synthetic response with a direct HTTP response.
  event.respondWith(serve(saved, start, end, Boolean(range), () => {
    if (streams?.get(saved.url) === saved) streams.delete(saved.url);
  }));
});

/** @param {Saved} saved @param {number} start @param {number} end @param {boolean} partial @param {() => void} discard */
async function serve(saved, start, end, partial, discard) {
  const prefix = new Uint8Array(saved.data).subarray(start, end);
  const boundary = start + prefix.byteLength;
  const cancel = new AbortController();
  /** @type {ReadableStreamDefaultReader<Uint8Array> | undefined} */
  let reader;
  // The server may have completed the conversion since the prefix was fetched.
  if (!Number.isFinite(end)) {
    const response = await fetch(`${saved.url}?start=${boundary}`, { signal: cancel.signal });
    if (response.status === 416) {
      end = boundary;
      saved.size = end;
    } else {
      if (!response.ok || !response.body) throw new Error('media stream unavailable');
      const remaining = response.headers.get('Content-Length');
      if (remaining !== null) {
        end = boundary + Number(remaining);
        saved.size = end;
      }
      reader = response.body.getReader();
    }
  }
  const bounded = Number.isFinite(end);
  const headers = new Headers({ 'Content-Type': saved.mime, 'Cache-Control': 'no-store' });
  if (bounded) {
    headers.set('Content-Length', String(end - start));
    headers.set('Accept-Ranges', 'bytes');
    if (partial) headers.set('Content-Range', `bytes ${start}-${end - 1}/${saved.size ?? '*'}`);
  }
  let offset = boundary;
  let retried = false;
  const body = new ReadableStream({
    start(controller) { if (prefix.byteLength) controller.enqueue(prefix); },
    async pull(controller) {
      if (offset === end) { controller.close(); return; }
      while (true) {
        try {
          if (!reader) {
            const response = await fetch(saved.url, {
              signal: cancel.signal, headers: { Range: `bytes=${offset}-${end - 1}` },
            });
            if (response.status !== 206 || !response.body) throw new Error('media range unavailable');
            const range = response.headers.get('Content-Range')?.match(/^bytes (\d+)-(\d+)\/(\d+|\*)$/);
            if (!range || Number(range[1]) !== offset || Number(range[2]) !== end - 1 ||
                (saved.size !== null && Number(range[3]) !== saved.size)) {
              await response.body.cancel();
              throw new Error('unexpected media range');
            }
            reader = response.body.getReader();
          }
          const { done, value } = await reader.read();
          if (done) {
            if (bounded && offset !== end) throw new Error('incomplete media range');
            controller.close();
          } else {
            offset += value.byteLength;
            controller.enqueue(value);
          }
          return;
        } catch (error) {
          if (cancel.signal.aborted) return;
          if (retried || !bounded) {
            // Do not start a new retry cycle if the browser requests this range again.
            discard();
            throw error;
          }
          retried = true;
          await reader?.cancel().catch(() => {});
          reader = undefined;
        }
      }
    },
    cancel() { cancel.abort(); },
  });
  return new Response(body, { headers, status: partial && bounded ? 206 : 200 });
}
