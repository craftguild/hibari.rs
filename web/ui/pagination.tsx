import { ChevronLeft, ChevronRight } from "lucide-react";
import { itemCount } from "../format";
import { IconButton } from "./buttons";

export const pageSize = 50;

export function Pagination({ page, total, onChange }: {
  page: number;
  total: number;
  onChange(page: number): void;
}) {
  const last = Math.ceil(total / pageSize) - 1;
  return (
    <div className="flex min-h-9 shrink-0 items-center justify-between gap-2 border-t border-slate-100 px-3 py-1 text-xs text-slate-600 tabular-nums sm:px-4">
      <span aria-live="polite" aria-atomic="true">
        {last > 0 && (
          <span className="hidden sm:inline">
            {page * pageSize + 1} - {Math.min((page + 1) * pageSize, total)} of{" "}
          </span>
        )}
        <span id="count">{itemCount(total)}</span>
      </span>
      {last > 0 && <PageControls page={page} last={last} onChange={onChange} />}
    </div>
  );
}

function PageControls({ page, last, onChange }: {
  page: number;
  last: number;
  onChange(page: number): void;
}) {
  const pages = Array.from(new Set([0, page - 1, page, page + 1, last]))
    .filter(value => value >= 0 && value <= last)
    .sort((a, b) => a - b);

  return (
    <nav aria-label="Pagination" className="flex shrink-0 items-center gap-1">
      <IconButton aria-label="Previous page" disabled={page === 0} onClick={() => onChange(page - 1)}>
        <ChevronLeft size={18} aria-hidden />
      </IconButton>
      <span className="tabular-nums sm:hidden" aria-live="polite">Page {page + 1} of {last + 1}</span>
      {pages.map((value, index) => (
        <span key={value} className="hidden items-center gap-1 sm:inline-flex">
          {index > 0 && value > pages[index - 1] + 1 && <span aria-hidden>…</span>}
          <button
            type="button"
            aria-label={`Page ${value + 1}`}
            aria-current={value === page ? "page" : undefined}
            onClick={() => onChange(value)}
            className="h-9 min-w-9 rounded-control px-2 tabular-nums hover:bg-slate-100 aria-[current=page]:bg-violet-50 aria-[current=page]:text-violet-700"
          >
            {value + 1}
          </button>
        </span>
      ))}
      <IconButton aria-label="Next page" disabled={page === last} onClick={() => onChange(page + 1)}>
        <ChevronRight size={18} aria-hidden />
      </IconButton>
    </nav>
  );
}
