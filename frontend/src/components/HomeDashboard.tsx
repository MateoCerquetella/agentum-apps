import { useMemo, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { ArrowRight, RefreshCw, Sparkles } from "lucide-react";
import type { Dashboard, DashboardDay, DashboardHour, Note } from "../lib/ipc";
import type { ActionItem } from "../lib/actionItems";
import { setActionDone } from "../lib/actionItems";
import { ActionCheckbox } from "./ActionCheckbox";
import { cn } from "../lib/cn";

// The brief is the only text the local model writes. Everything else here is
// a graph or a checkbox: the user asked for the brief and the action items,
// not a wall of generated prose.
export function HomeDashboard({
  dashboard,
  loading,
  error,
  notes,
  openActions,
  doneCount,
  weekMeetings,
  onRegenerate,
}: {
  dashboard: Dashboard | null;
  loading: boolean;
  error: string | null;
  notes: Note[];
  openActions: ActionItem[];
  doneCount: number;
  weekMeetings: number;
  onRegenerate: () => void;
}) {
  const noteById = useMemo(() => {
    const map = new Map<string, Note>();
    for (const note of notes) map.set(note.id, note);
    return map;
  }, [notes]);
  const titleFor = (id: string) => noteById.get(id)?.title.trim() || "Untitled";
  const days = dashboard?.days ?? fallbackDays(notes);
  const hourly = dashboard?.hoursByHour ?? fallbackHours(notes);
  const stats = dashboard?.stats;
  const meetings = stats?.meetings ?? weekMeetings;
  const people = stats?.people ?? 0;

  return (
    <div className="flex flex-col gap-4">
      <Brief
        dashboard={dashboard}
        loading={loading}
        error={error}
        onRegenerate={onRegenerate}
      />

      <div className="grid gap-3 sm:grid-cols-3">
        <Stat label="Meetings" value={String(meetings)} note="last 7 days" />
        <Stat
          label="Recorded"
          value={stats ? formatHours(stats.hours) : "…"}
          note="audio this week"
        />
        <Stat label="People" value={stats ? String(people) : "…"} note="named voices" />
      </div>

      <div className="grid gap-3 md:grid-cols-2">
        <ChartCard title="Meetings per day" note="last 7 days">
          <Bars
            values={days.map((d) => d.meetings)}
            labels={days.map((d) => weekday(d.date))}
            tone="var(--color-accent-text)"
            format={(v) => `${v} meeting${v === 1 ? "" : "s"}`}
          />
        </ChartCard>
        <ChartCard title="Hours recorded" note="last 7 days">
          <Bars
            values={days.map((d) => d.hours)}
            labels={days.map((d) => weekday(d.date))}
            tone="var(--color-interactive)"
            format={(v) => `${v.toFixed(1)} h`}
          />
        </ChartCard>
        <ChartCard title="When you meet" note="by hour of day">
          <Bars
            values={hourly.map((h) => h.meetings)}
            labels={hourly.map((h) => (h.hour % 6 === 0 ? String(h.hour) : ""))}
            tone="var(--color-success)"
            format={(v) => `${v} meeting${v === 1 ? "" : "s"}`}
            compact
          />
        </ChartCard>
        <ChartCard title="Completion" note={`${openActions.length} open · ${doneCount} done`}>
          <ActionRing open={openActions.length} done={doneCount} />
        </ChartCard>
      </div>

      <Actions items={openActions} doneCount={doneCount} titleFor={titleFor} />
    </div>
  );
}

function Brief({
  dashboard,
  loading,
  error,
  onRegenerate,
}: {
  dashboard: Dashboard | null;
  loading: boolean;
  error: string | null;
  onRegenerate: () => void;
}) {
  const message = error ?? dashboard?.error ?? null;
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-6">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Sparkles size={15} strokeWidth={1.8} className="text-[var(--color-accent-text)]" />
          <span className="nd-label">Your brief</span>
        </div>
        <div className="flex items-center gap-2 text-[11px] text-[var(--color-text-muted)]">
          {dashboard?.model && (
            <span className="max-w-[260px] truncate" title={dashboard.model}>
              {dashboard.model}
            </span>
          )}
          {dashboard && (
            <span>
              · {dashboard.stale ? "cached, model unavailable" : timeAgo(dashboard.generatedAt)}
            </span>
          )}
          <button
            type="button"
            onClick={onRegenerate}
            disabled={loading}
            className="nd-btn-icon-sm ml-1"
            title="Regenerate with the local model"
            aria-label="Regenerate brief"
          >
            <RefreshCw size={13} strokeWidth={2} className={cn(loading && "animate-spin")} />
          </button>
        </div>
      </div>

      {!dashboard && loading ? (
        <div className="mt-4 flex flex-col gap-3" aria-label="Reading the week">
          <Skeleton className="h-8 w-4/5" />
          <Skeleton className="h-4 w-full" />
          <Skeleton className="h-4 w-11/12" />
          <Skeleton className="h-4 w-2/3" />
        </div>
      ) : dashboard ? (
        <>
          <h2 className="mt-3 text-[27px] font-semibold leading-[1.2] tracking-[-0.02em]">
            {dashboard.headline || "Your week at a glance"}
          </h2>
          <p className="mt-2 max-w-[78ch] text-[14.5px] leading-relaxed text-[var(--color-text-muted)]">
            {dashboard.brief || "No brief yet. The local model will write one from your meeting recaps."}
          </p>
          {dashboard.focus && (
            <div className="mt-4 rounded-[var(--radius)] bg-[var(--color-accent-soft)] px-4 py-3">
              <span className="nd-label text-[var(--color-accent-text)]">Do next</span>
              <p className="mt-1 text-[13.5px] leading-snug">{dashboard.focus}</p>
            </div>
          )}
        </>
      ) : (
        <div className="mt-4">
          <p className="text-sm text-[var(--color-text-muted)]">
            The local model hasn't written a brief yet.
          </p>
          <Link
            to="/settings?tab=summary"
            className="mt-2 inline-flex items-center gap-1 text-xs text-[var(--color-interactive)] hover:underline"
          >
            Choose a local model <ArrowRight size={12} />
          </Link>
        </div>
      )}
      {message && (
        <p className="mt-3 text-[11.5px] leading-snug text-[var(--color-warning)]">{message}</p>
      )}
    </section>
  );
}

function Stat({ label, value, note }: { label: string; value: string; note: string }) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] px-5 py-4">
      <div className="nd-label">{label}</div>
      <div className="mt-1.5 text-[28px] font-semibold leading-none tabular-nums">{value}</div>
      <div className="mt-1 text-[10.5px] text-[var(--color-text-disabled)]">{note}</div>
    </section>
  );
}

function ChartCard({
  title,
  note,
  children,
}: {
  title: string;
  note: string;
  children: ReactNode;
}) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-baseline justify-between gap-2">
        <h2 className="text-[13px] font-semibold">{title}</h2>
        <span className="text-[10.5px] text-[var(--color-text-disabled)]">{note}</span>
      </div>
      <div className="mt-4">{children}</div>
    </section>
  );
}

function Bars({
  values,
  labels,
  tone,
  format,
  compact = false,
}: {
  values: number[];
  labels: string[];
  tone: string;
  format: (value: number) => string;
  compact?: boolean;
}) {
  const max = Math.max(1, ...values);
  return (
    <div
      className={cn("flex items-end gap-[3px]", compact ? "h-[94px]" : "h-[118px]")}
      aria-label="Bar chart"
    >
      {values.map((value, i) => (
        <div
          key={`${labels[i]}-${i}`}
          className="flex-1 h-full flex flex-col justify-end items-center gap-1 min-w-0"
          title={`${labels[i] || i}: ${format(value)}`}
        >
          <div
            className="w-full rounded-t-[3px] transition-all"
            style={{
              height: `${value ? Math.max(6, (value / max) * 100) : 2}%`,
              background: value ? tone : "var(--color-line-visible)",
              opacity: value ? 1 : 0.7,
            }}
          />
          <span className="h-3 max-w-full overflow-hidden text-[9px] uppercase tracking-[0.03em] text-[var(--color-text-disabled)]">
            {labels[i]}
          </span>
        </div>
      ))}
    </div>
  );
}

function ActionRing({ open, done }: { open: number; done: number }) {
  const total = open + done;
  const percent = total === 0 ? 0 : Math.round((done / total) * 100);
  return (
    <div className="flex items-center gap-5">
      <div className="relative w-[96px] h-[96px] shrink-0">
        <svg viewBox="0 0 36 36" className="w-full h-full -rotate-90">
          <circle cx="18" cy="18" r="15.5" fill="none" stroke="var(--color-line-visible)" strokeWidth="3" />
          <circle
            cx="18"
            cy="18"
            r="15.5"
            fill="none"
            stroke="var(--color-success)"
            strokeWidth="3"
            strokeLinecap="round"
            strokeDasharray={`${total === 0 ? 0 : (done / total) * 97.4} 97.4`}
          />
        </svg>
        <div className="absolute inset-0 grid place-items-center text-center">
          <div>
            <div className="text-[20px] font-semibold leading-none tabular-nums">{percent}%</div>
            <div className="mt-0.5 text-[9px] uppercase tracking-[0.05em] text-[var(--color-text-disabled)]">
              done
            </div>
          </div>
        </div>
      </div>
      <div className="flex flex-col gap-2 text-[12px]">
        <div className="flex items-center gap-2">
          <span className="w-2 h-2 rounded-full bg-[var(--color-success)]" />
          {done} done
        </div>
        <div className="flex items-center gap-2">
          <span className="w-2 h-2 rounded-full bg-[var(--color-line-visible)]" />
          {open} open
        </div>
        <Link to="/actions" className="mt-1 text-[11px] text-[var(--color-text-muted)] hover:underline">
          Open the inbox
        </Link>
      </div>
    </div>
  );
}

function Actions({
  items,
  doneCount,
  titleFor,
}: {
  items: ActionItem[];
  doneCount: number;
  titleFor: (id: string) => string;
}) {
  return (
    <section className="rounded-[var(--radius-card)] bg-[var(--color-surface)] shadow-[var(--shadow-card)] p-5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-baseline gap-2">
          <h2 className="text-[13px] font-semibold">Action items</h2>
          <span className="text-[10.5px] text-[var(--color-text-disabled)]">
            {items.length} open · {doneCount} done
          </span>
        </div>
        <Link
          to="/actions"
          className="inline-flex items-center gap-1 text-[11px] text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
        >
          All <ArrowRight size={11} />
        </Link>
      </div>
      {items.length === 0 ? (
        <p className="mt-3 text-[13px] text-[var(--color-text-muted)]">Nothing open.</p>
      ) : (
        <ul className="mt-3 grid gap-2 md:grid-cols-2">
          {items.slice(0, 20).map((item) => (
            <li key={item.id} className="flex items-start gap-2 rounded-[var(--radius)] bg-[var(--color-canvas)] p-3">
              <ActionCheckbox
                checked={false}
                label={`Mark "${item.text}" done`}
                onChange={() => setActionDone(item.id, true)}
              />
              <div className="min-w-0">
                <p className="text-[12.5px] leading-snug line-clamp-2" title={item.text}>
                  {item.text}
                </p>
                <Link
                  to={`/note/${item.noteId}`}
                  className="mt-0.5 block truncate text-[10.5px] text-[var(--color-text-muted)] hover:underline"
                >
                  {titleFor(item.noteId)}
                </Link>
              </div>
            </li>
          ))}
        </ul>
      )}
      {items.length > 20 && (
        <Link to="/actions" className="mt-2 inline-block text-[11px] text-[var(--color-text-muted)] hover:underline">
          {items.length - 20} more in the inbox
        </Link>
      )}
    </section>
  );
}

function Skeleton({ className }: { className?: string }) {
  return (
    <div
      className={cn(
        "animate-pulse rounded-[var(--radius)] bg-[var(--color-pill-hover)]",
        className,
      )}
    />
  );
}

function formatHours(hours: number): string {
  if (!hours) return "0 h";
  if (hours < 1) return `${Math.round(hours * 60)} min`;
  return `${hours.toFixed(1)} h`;
}

function timeAgo(ts: number): string {
  const minutes = Math.max(0, Math.round((Date.now() - ts) / 60_000));
  if (minutes < 1) return "just now";
  if (minutes < 60) return `${minutes} min ago`;
  const hours = Math.round(minutes / 60);
  if (hours < 24) return `${hours} h ago`;
  const days = Math.round(hours / 24);
  return `${days} d ago`;
}

function weekday(date: string): string {
  const d = new Date(`${date}T12:00:00`);
  return Number.isNaN(d.getTime())
    ? date.slice(5)
    : d.toLocaleDateString(undefined, { weekday: "short" });
}

function fallbackDays(notes: Note[]): DashboardDay[] {
  const today = new Date();
  return Array.from({ length: 7 }, (_, i) => {
    const day = new Date(today);
    day.setDate(today.getDate() - (6 - i));
    const date = `${day.getFullYear()}-${String(day.getMonth() + 1).padStart(2, "0")}-${String(day.getDate()).padStart(2, "0")}`;
    const meetings = notes.filter((note) => {
      const d = new Date(note.created_at);
      return (
        d.getFullYear() === day.getFullYear() &&
        d.getMonth() === day.getMonth() &&
        d.getDate() === day.getDate() &&
        (!!note.transcript.trim() || !!note.summary.trim())
      );
    }).length;
    return { date, meetings, hours: 0 };
  });
}

function fallbackHours(notes: Note[]): DashboardHour[] {
  const counts = Array.from({ length: 24 }, (_, hour) => ({ hour, meetings: 0 }));
  for (const note of notes) {
    if (!note.transcript.trim() && !note.summary.trim()) continue;
    const hour = new Date(note.created_at).getHours();
    counts[hour].meetings += 1;
  }
  return counts;
}
