import type { ComponentProps } from "react";

export function IconButton({
  primary = false,
  pending = false,
  disabled = false,
  ...props
}: ComponentProps<"button"> & { primary?: boolean; pending?: boolean }) {
  return (
    <button
      type="button"
      {...props}
      disabled={disabled || pending}
      className={
        "inline-flex size-10 shrink-0 items-center justify-center rounded-control transition-colors disabled:cursor-default " +
        (disabled ? "opacity-40 " : "") +
        (primary ? "bg-violet-600 text-white hover:bg-violet-700" :
          "text-slate-600 enabled:hover:bg-violet-50 enabled:hover:text-violet-700 aria-pressed:bg-violet-100 aria-pressed:text-violet-700")
      }
    />
  );
}
