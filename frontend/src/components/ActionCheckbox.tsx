import { Check } from "lucide-react";
import { cn } from "../lib/cn";

// The one checkbox used by the catch-up card and the action-items inbox. A
// button rather than an input so it can sit inside a row that also has links
// without the checkbox swallowing the link's focus target.
export function ActionCheckbox({
  checked,
  onChange,
  label,
}: {
  checked: boolean;
  onChange: (next: boolean) => void;
  label: string;
}) {
  return (
    <button
      type="button"
      role="checkbox"
      aria-checked={checked}
      aria-label={label}
      onClick={(e) => {
        e.preventDefault();
        e.stopPropagation();
        onChange(!checked);
      }}
      className={cn(
        "mt-0.5 w-[18px] h-[18px] shrink-0 grid place-items-center rounded-full border transition-colors",
        "focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-[var(--color-accent-text)]",
        checked
          ? "border-[var(--color-accent-text)] bg-[var(--color-accent-text)] text-[var(--color-canvas)]"
          : "border-[var(--color-line-visible)] bg-[var(--color-surface)] text-transparent hover:border-[var(--color-text-muted)]",
      )}
    >
      <Check size={11} strokeWidth={3} aria-hidden />
    </button>
  );
}
