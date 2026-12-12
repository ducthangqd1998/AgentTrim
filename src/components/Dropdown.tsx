import { useEffect, useId, useRef, useState } from "preact/hooks";
import { Check, ChevronsUpDown } from "lucide-preact";
import type { Provider } from "../inventory";
import { ProviderIcon } from "./ProviderIcon";

export type SelectOption<T extends string> = {
  value: T;
  label: string;
  provider?: Provider;
  swatch?: string;
};

export function Dropdown<T extends string>({
  label,
  value,
  options,
  onChange,
  align = "left",
  disabled = false,
}: {
  label: string;
  value: T;
  options: readonly SelectOption<T>[];
  onChange: (value: T) => void;
  align?: "left" | "right";
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [dropUp, setDropUp] = useState(false);
  const [activeIndex, setActiveIndex] = useState(() =>
    Math.max(
      0,
      options.findIndex((opt) => opt.value === value),
    ),
  );
  const rootRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const listId = useId();
  const optionId = (idx: number) => `${listId}-option-${idx}`;
  const selected = options.find((opt) => opt.value === value) ?? options[0];

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (event: MouseEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        setOpen(false);
        triggerRef.current?.focus();
      }
    };
    document.addEventListener("mousedown", onPointerDown);
    document.addEventListener("keydown", onKeyDown);
    return () => {
      document.removeEventListener("mousedown", onPointerDown);
      document.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  function openMenu() {
    const rect = triggerRef.current?.getBoundingClientRect();
    if (rect) {
      const spaceBelow = window.innerHeight - rect.bottom - 36;
      const estimatedHeight = Math.min(options.length * 28 + 16, 260);
      setDropUp(spaceBelow < estimatedHeight && rect.top > spaceBelow);
    } else {
      setDropUp(false);
    }
    const idx = options.findIndex((opt) => opt.value === value);
    setActiveIndex(idx >= 0 ? idx : 0);
    setOpen(true);
  }

  function selectOption(opt: SelectOption<T>) {
    onChange(opt.value);
    setOpen(false);
    triggerRef.current?.focus();
  }

  function onTriggerKeyDown(event: KeyboardEvent) {
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) {
        openMenu();
      } else {
        setActiveIndex((prev) =>
          event.key === "ArrowDown"
            ? (prev + 1) % options.length
            : (prev - 1 + options.length) % options.length,
        );
      }
    } else if (event.key === "Home" && open) {
      event.preventDefault();
      setActiveIndex(0);
    } else if (event.key === "End" && open) {
      event.preventDefault();
      setActiveIndex(options.length - 1);
    } else if ((event.key === "Enter" || event.key === " ") && open) {
      event.preventDefault();
      const opt = options[activeIndex];
      if (opt) selectOption(opt);
    } else if (event.key === "Tab" && open) {
      setOpen(false);
    }
  }

  return (
    <div class="dropdown" ref={rootRef}>
      <button
        ref={triggerRef}
        type="button"
        class="dropdown-trigger"
        role="combobox"
        aria-haspopup="listbox"
        aria-expanded={open}
        aria-controls={listId}
        aria-activedescendant={open ? optionId(activeIndex) : undefined}
        aria-label={label}
        disabled={disabled}
        onClick={() => (open ? setOpen(false) : openMenu())}
        onKeyDown={onTriggerKeyDown}
      >
        {selected.provider && (
          <ProviderIcon provider={selected.provider} size={14} />
        )}
        {selected.swatch && (
          <span
            class="dropdown-swatch"
            style={{ backgroundColor: selected.swatch }}
            aria-hidden="true"
          />
        )}
        <span class="dropdown-value">{selected.label}</span>
        <span class="dropdown-chevron-cap" aria-hidden="true">
          <ChevronsUpDown size={11} strokeWidth={2.2} />
        </span>
      </button>
      {open && (
        <ul
          id={listId}
          class={`dropdown-menu${align === "right" ? " align-right" : ""}${dropUp ? " drop-up" : ""}`}
          role="listbox"
          aria-label={label}
        >
          {options.map((opt, idx) => {
            const isSelected = opt.value === value;
            const isActive = idx === activeIndex;
            return (
              <li
                key={opt.value}
                id={optionId(idx)}
                role="option"
                aria-selected={isSelected}
                class={`dropdown-option ${isActive ? "active" : ""} ${isSelected ? "selected" : ""}`}
                onMouseEnter={() => setActiveIndex(idx)}
                onMouseDown={(event) => {
                  event.preventDefault();
                  selectOption(opt);
                }}
              >
                <span class="dropdown-check" aria-hidden="true">
                  {isSelected && <Check size={13} strokeWidth={2.5} />}
                </span>
                {opt.provider && (
                  <ProviderIcon provider={opt.provider} size={15} />
                )}
                {opt.swatch && (
                  <span
                    class="dropdown-swatch"
                    style={{ backgroundColor: opt.swatch }}
                    aria-hidden="true"
                  />
                )}
                <span class="dropdown-option-label">{opt.label}</span>
              </li>
            );
          })}
        </ul>
      )}
    </div>
  );
}
