import { Check, ChevronDown } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";

interface Option {
  id: string;
  name: string;
}

interface Props<T extends Option> {
  id: string;
  label: string;
  options: T[];
  selected: string;
  fallback?: string;
  onSelect(option: T): void;
}

export function Dropdown<T extends Option>({ id, label, options, selected, fallback, onSelect }: Props<T>) {
  const [open, setOpen] = useState(false);
  const menu = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const popup = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const button = trigger.current;
    const list = popup.current;
    if (!open || !button || !list) return;

    // Keep the list in the dialog's focus order while escaping its scroll container.
    list.showPopover?.();
    const viewport = window.visualViewport;
    const position = () => {
      const box = button.getBoundingClientRect();
      const top = viewport?.offsetTop ?? 0;
      const height = viewport?.height ?? window.innerHeight;
      const gap = 8;
      const above = Math.max(0, box.top - top - gap - 8);
      const below = Math.max(0, top + height - box.bottom - gap - 8);
      const limit = Math.min(216, height * 0.4);
      const down = below >= Math.min(limit, list.scrollHeight) || below >= above;
      list.style.left = `${box.left}px`;
      list.style.width = `${box.width}px`;
      list.style.maxHeight = `${Math.min(limit, down ? below : above)}px`;
      list.style.top = `${down ? box.bottom + gap : box.top - gap - list.getBoundingClientRect().height}px`;
    };
    const resize = () => {
      button.scrollIntoView({ block: "nearest" });
      position();
    };
    position();
    const option = list.querySelector<HTMLButtonElement>('[aria-selected="true"]');
    (option ?? list.querySelector("button"))?.focus();
    const observer = new ResizeObserver(position);
    observer.observe(button);
    window.addEventListener("resize", resize);
    document.addEventListener("scroll", position, true);
    viewport?.addEventListener("resize", position);
    viewport?.addEventListener("scroll", position);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", resize);
      document.removeEventListener("scroll", position, true);
      viewport?.removeEventListener("resize", position);
      viewport?.removeEventListener("scroll", position);
      list.hidePopover?.();
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    function dismiss(event: PointerEvent) {
      if (!menu.current?.contains(event.target as Node)) setOpen(false);
    }
    document.addEventListener("pointerdown", dismiss);
    return () => document.removeEventListener("pointerdown", dismiss);
  }, [open]);

  function choose(option: T) {
    setOpen(false);
    trigger.current?.focus();
    onSelect(option);
  }

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    if (event.key === "Escape" && open) {
      event.preventDefault();
      setOpen(false);
      trigger.current?.focus();
      return;
    }
    if (!open) return;
    const rows = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>('[role="option"]'));
    const index = rows.indexOf(event.target as HTMLButtonElement);
    const target = { ArrowUp: rows[index - 1], ArrowDown: rows[index + 1], Home: rows[0], End: rows.at(-1) };
    if (event.key in target) {
      event.preventDefault();
      target[event.key as keyof typeof target]?.focus();
    }
  }

  const current = options.find(option => option.id === selected)?.name ?? fallback;
  return (
    <div
      ref={menu}
      className="relative"
      onKeyDown={navigate}
      onBlur={event => {
        if (!event.currentTarget.contains(event.relatedTarget)) setOpen(false);
      }}
    >
      <button
        type="button"
        ref={trigger}
        aria-label={label}
        aria-describedby={id + "-value"}
        aria-expanded={open}
        aria-controls={id}
        aria-haspopup="listbox"
        className="field flex items-center gap-2 px-3 text-left shadow-control"
        onClick={() => setOpen(!open)}
      >
        <span id={id + "-value"} className="flex-1 truncate">{current}</span>
        <ChevronDown size={16} aria-hidden className={open ? "rotate-180" : ""} />
      </button>
      {open && (
        <div
          ref={popup}
          id={id}
          role="listbox"
          aria-label={label}
          popover="manual"
          className="fixed inset-auto m-0 overflow-y-auto overscroll-contain rounded-control bg-white p-2 text-ink shadow-panel"
        >
          {options.map(option => (
            <button
              key={option.id}
              role="option"
              type="button"
              tabIndex={-1}
              aria-selected={option.id === selected}
              className="flex h-10 w-full items-center justify-between gap-2 rounded-control px-3 text-left hover:bg-slate-50 focus-visible:-outline-offset-2 aria-selected:bg-violet-50 aria-selected:text-violet-700"
              onClick={() => choose(option)}
            >
              <span className="truncate">{option.name}</span>
              {option.id === selected && <Check size={16} aria-hidden />}
            </button>
          ))}
        </div>
      )}
    </div>
  );
}
