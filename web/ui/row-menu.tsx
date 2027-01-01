import type { LucideIcon } from "lucide-react";
import { Fragment, useCallback, useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";

export interface MenuTarget<T> {
  item: T;
  x: number;
  y: number;
  anchor: HTMLElement;
}

export function useRowMenu<T>() {
  const [target, setTarget] = useState<MenuTarget<T>>();
  const timer = useRef<number | undefined>(undefined);
  const start = useRef({ x: 0, y: 0 });
  const held = useRef(false);
  const touching = useRef(false);
  const close = useCallback(() => setTarget(undefined), []);
  const cancel = useCallback(() => window.clearTimeout(timer.current), []);
  useEffect(() => cancel, [cancel]);

  const bind = useCallback((item: T) => ({
    onContextMenu(event: MouseEvent<HTMLElement>) {
      event.preventDefault();
      cancel();
      if (!held.current && !touching.current) setTarget({ item, anchor: event.currentTarget, x: event.clientX, y: event.clientY });
    },
    onKeyDown(event: KeyboardEvent<HTMLElement>) {
      if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
      event.preventDefault();
      event.stopPropagation();
      const box = (event.currentTarget.querySelector(".tree-row") ?? event.currentTarget).getBoundingClientRect();
      setTarget({ item, anchor: event.currentTarget, x: Math.max(8, box.left + 12), y: box.bottom });
    },
    onPointerDown(event: PointerEvent<HTMLElement>) {
      held.current = false;
      cancel();
      touching.current = event.pointerType === "touch";
      if (!touching.current) return;
      const { clientX: x, clientY: y, currentTarget: anchor } = event;
      start.current = { x, y };
      timer.current = window.setTimeout(() => {
        held.current = true;
        setTarget({ item, anchor, x, y });
      }, 500);
    },
    onPointerMove(event: PointerEvent<HTMLElement>) {
      if (Math.hypot(event.clientX - start.current.x, event.clientY - start.current.y) > 10) cancel();
    },
    onPointerUp() {
      touching.current = false;
      cancel();
    },
    onPointerCancel() {
      touching.current = false;
      cancel();
    },
    onClickCapture(event: MouseEvent<HTMLElement>) {
      if (held.current && event.detail !== 0) {
        event.preventDefault();
        event.stopPropagation();
        held.current = false;
      }
    },
  }), [cancel]);
  return { target, bind, close };
}

interface Command {
  label: string;
  icon?: LucideIcon;
  disabled?: boolean;
  separatorBefore?: boolean;
  run(): void;
}

export function RowMenu({ target, commands, close, closeOnScroll = false }: {
  target: MenuTarget<unknown>;
  commands: Command[];
  close(): void;
  closeOnScroll?: boolean;
}) {
  const popup = useRef<HTMLDivElement>(null);
  const { x, y, anchor } = target;
  useLayoutEffect(() => {
    const menu = popup.current!;
    menu.showPopover();
    const position = () => {
      const box = menu.getBoundingClientRect();
      menu.style.left = Math.max(8, Math.min(x, window.innerWidth - box.width - 8)) + "px";
      menu.style.top = Math.max(8, Math.min(y, window.innerHeight - box.height - 8)) + "px";
    };
    position();
    menu.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus({ preventScroll: true });
    const dismiss = (event: Event) => {
      if (!menu.contains(event.target as Node)) close();
    };
    // A scroll that revealed the row before opening the menu can be delivered a frame later.
    const origin = anchor.getBoundingClientRect();
    const scroll = (event: Event) => {
      if (event.target instanceof Element && event.target.contains(anchor)) {
        const current = anchor.getBoundingClientRect();
        if (current.left === origin.left && current.top === origin.top) return;
      }
      dismiss(event);
    };
    const wheel = (event: WheelEvent) => {
      if (event.ctrlKey || (menu.contains(event.target as Node) && menu.scrollHeight > menu.clientHeight)) return;
      close();
    };
    document.addEventListener("pointerdown", dismiss);
    if (closeOnScroll) {
      window.addEventListener("scroll", scroll, true);
      window.addEventListener("wheel", wheel, { capture: true, passive: true });
    }
    window.addEventListener("resize", position);
    return () => {
      document.removeEventListener("pointerdown", dismiss);
      if (closeOnScroll) {
        window.removeEventListener("scroll", scroll, true);
        window.removeEventListener("wheel", wheel, true);
      }
      window.removeEventListener("resize", position);
      menu.hidePopover();
    };
  }, [anchor, x, y, close, closeOnScroll]);

  function dismiss() {
    close();
    const focus = anchor.closest<HTMLElement>('button, [role="treeitem"]') ?? anchor.querySelector("button");
    focus?.focus({ preventScroll: true });
  }

  function navigate(event: KeyboardEvent<HTMLDivElement>) {
    const buttons = Array.from(event.currentTarget.querySelectorAll<HTMLButtonElement>("button:not(:disabled)"));
    const index = buttons.indexOf(event.target as HTMLButtonElement);
    if (event.key === "Escape") {
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    } else if (["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) {
      event.preventDefault();
      const next = event.key === "Home" ? 0 : event.key === "End" ? buttons.length - 1 :
        (buttons.length + index + (event.key === "ArrowDown" ? 1 : -1)) % buttons.length;
      buttons[next]?.focus();
    } else if (event.key === "Tab") {
      dismiss();
    }
  }

  return (
    <div ref={popup} popover="manual" role="menu" aria-label="Media actions"
      onKeyDown={navigate} onContextMenu={event => event.preventDefault()}
      className="fixed inset-auto m-0 max-h-[calc(100dvh-1rem)] w-56 max-w-[calc(100vw-1rem)] overflow-y-auto rounded-control bg-white p-1.5 text-xs text-slate-700 shadow-island">
      {commands.map(({ label, icon: Icon, disabled, separatorBefore, run }) => (
        <Fragment key={label}>
          {separatorBefore && <div role="separator" className="mx-2 my-1 h-px bg-slate-200" />}
          <button type="button" role="menuitem" disabled={disabled}
            className="flex h-10 w-full items-center gap-2 rounded-control px-3 text-left hover:bg-violet-50 focus-visible:-outline-offset-2 disabled:text-slate-400"
            onClick={() => {
              dismiss();
              run();
            }}>
            {Icon && <Icon size={16} aria-hidden />}{label}
          </button>
        </Fragment>
      ))}
    </div>
  );
}
