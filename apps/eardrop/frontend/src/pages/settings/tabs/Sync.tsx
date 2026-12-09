import { useState } from "react";
import { cloudApi, cloudError, useCloudStore } from "../../../lib/cloud";
import { ipc, type SyncStatus } from "../../../lib/ipc";
import { useNotesStore } from "../../../lib/store";
import { useCloudSignIn } from "../../../lib/useCloudSignIn";
import { TwoFactorCodeForm } from "../../../components/TwoFactorCodeForm";
import { Btn } from "../components/Btn";
import { Row, Section } from "../components/Section";
import { Toggle } from "../components/Toggle";
import { inputClass, type EditableKey } from "../types";

// Sync between your computers through your own server (apps/eardrop/server):
// the server, the account (the first computer signs up, the others sign in),
// the workspace your notes sync in, and whether audio goes too. Everything in
// the workspace syncs — notes, summaries, transcripts, each take's audio —
// and Personal notes stay on this computer until you move them in.
export function SyncSection({
  s,
  update,
}: {
  s: Record<EditableKey, string>;
  update: (key: EditableKey, value: string) => void;
}) {
  const status = useCloudStore((st) => st.status);
  const syncStatus = useCloudStore((st) => st.syncStatus);
  const refresh = useCloudStore((st) => st.refresh);
  const refreshNotes = useNotesStore((st) => st.refresh);
  const auth = useCloudSignIn();
  const [server, setServer] = useState(status.base_url);
  const [mode, setMode] = useState<"signin" | "signup">("signin");
  const [name, setName] = useState("");
  const [email, setEmail] = useState(status.signed_out_email ?? "");
  const [password, setPassword] = useState("");
  const [wsName, setWsName] = useState("My notes");
  const [busy, setBusy] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function step(label: string, action: () => Promise<void>) {
    setBusy(label);
    setError(null);
    try {
      await action();
    } catch (e) {
      setError(cloudError(e).message);
    } finally {
      setBusy(null);
    }
  }

  const connect = () =>
    step("connect", async () => {
      await cloudApi.configure(server.trim());
      await refresh();
    });

  const disconnect = () =>
    step("disconnect", async () => {
      if (status.logged_in) await cloudApi.logout();
      await cloudApi.selectWorkspace("");
      await cloudApi.configure("");
      await refresh();
      await refreshNotes();
    });

  async function submit() {
    const ok =
      mode === "signup"
        ? await auth.signUp(email.trim(), password, name.trim())
        : await auth.signIn(email.trim(), password);
    if (ok) setPassword("");
  }

  const createWorkspace = () =>
    step("workspace", async () => {
      const ws = await cloudApi.createWorkspace(wsName.trim() || "My notes");
      await cloudApi.selectWorkspace(ws.id);
      await refresh();
      await refreshNotes();
    });

  const pick = (id: string) =>
    step("workspace", async () => {
      await cloudApi.selectWorkspace(id);
      await refresh();
      await refreshNotes();
    });

  // Every Personal note into the workspace, then each one's audio after it.
  const moveAll = () =>
    step("move", async () => {
      const target = status.current_workspace?.id;
      if (!target) return;
      await cloudApi.selectWorkspace("");
      const personal = await ipc.listNotes();
      for (const n of personal) await ipc.setNoteWorkspace(n.id, target);
      await cloudApi.selectWorkspace(target);
      await refresh();
      await refreshNotes();
      setMoved(personal.length);
      for (const n of personal) {
        await ipc.uploadNoteSessions(n.id).catch(() => {});
        await ipc.uploadNoteAudio(n.id).catch(() => {});
      }
    });
  const [moved, setMoved] = useState<number | null>(null);

  const errorLine = (error || auth.error) && (
    <p className="text-xs text-[var(--color-danger,#c33)] mt-2">{error || auth.error}</p>
  );

  return (
    <Section title="Sync">
      <Row label="Server">
        <p className="text-xs text-[var(--color-text-muted)] mb-2">
          Your own Eardrop sync server: notes, summaries, transcripts and audio go through it to
          your other computers (and to Agentum, which shows the address under Plugins → Meetings).
        </p>
        <div className="flex items-center gap-2">
          <input
            aria-label="Sync server"
            type="url"
            autoComplete="off"
            spellCheck={false}
            className={`${inputClass} min-w-0 flex-1`}
            placeholder="https://your-hub/eardrop"
            value={server}
            disabled={!!busy || status.configured}
            onChange={(e) => setServer(e.target.value)}
          />
          {status.configured ? (
            <Btn disabled={!!busy} onClick={() => void disconnect()}>
              Disconnect
            </Btn>
          ) : (
            <Btn disabled={!!busy || !server.trim()} onClick={() => void connect()}>
              Connect
            </Btn>
          )}
        </div>
        {!status.configured && errorLine}
      </Row>

      {status.configured && !status.logged_in && (
        <Row label={mode === "signup" ? "Make the account" : "Sign in"}>
          {auth.step === "code" ? (
            <TwoFactorCodeForm busy={auth.busy} error={auth.error} onSubmit={auth.verify} onBack={auth.back} />
          ) : (
            <form
              className="space-y-2"
              onSubmit={(e) => {
                e.preventDefault();
                void submit();
              }}
            >
              <p className="text-xs text-[var(--color-text-muted)]">
                {mode === "signup"
                  ? "The first computer makes the server's one account; your others sign in to it."
                  : "With your Agentum username and password, or the account you made on your first computer."}
              </p>
              {mode === "signup" && (
                <input aria-label="Name" className={inputClass} placeholder="Name" value={name} onChange={(e) => setName(e.target.value)} />
              )}
              <input aria-label={mode === "signup" ? "Email" : "Username or email"} type={mode === "signup" ? "email" : "text"} autoComplete="username" autoCapitalize="none" className={inputClass} placeholder={mode === "signup" ? "Email" : "Username or email"} value={email} onChange={(e) => setEmail(e.target.value)} />
              <input
                aria-label="Password"
                type="password"
                autoComplete={mode === "signup" ? "new-password" : "current-password"}
                className={inputClass}
                placeholder={mode === "signup" ? "Password (8 characters or more)" : "Password"}
                value={password}
                onChange={(e) => setPassword(e.target.value)}
              />
              <div className="flex items-center gap-3">
                <Btn type="submit" disabled={auth.busy || !email.trim() || !password || (mode === "signup" && !name.trim())}>
                  {mode === "signup" ? "Make the account" : "Sign in"}
                </Btn>
                <button
                  type="button"
                  className="text-xs text-[var(--color-text-muted)] hover:text-[var(--color-text)]"
                  onClick={() => {
                    setMode(mode === "signup" ? "signin" : "signup");
                    auth.setError(null);
                  }}
                >
                  {mode === "signup" ? "I already have one" : "First computer? Make the account"}
                </button>
              </div>
            </form>
          )}
          {errorLine}
        </Row>
      )}

      {status.logged_in && (
        <>
          <Row label="Account" description={status.user?.email ?? ""} control={
            <Btn disabled={!!busy} onClick={() => void step("signout", async () => { await cloudApi.logout(); await refresh(); await refreshNotes(); })}>
              Sign out
            </Btn>
          } />
          <Row label="Workspace">
            <p className="text-xs text-[var(--color-text-muted)] mb-2">
              The notes in it sync. New notes go to the workspace you're in; Personal stays on this computer.
            </p>
            {status.workspaces.length > 0 && (
              <div className="flex flex-wrap gap-2 mb-2">
                {[{ id: "", name: "Personal" }, ...status.workspaces].map((w) => {
                  const on = (status.current_workspace?.id ?? "") === w.id;
                  return (
                    <button
                      key={w.id || "personal"}
                      type="button"
                      disabled={!!busy}
                      onClick={() => void pick(w.id)}
                      aria-pressed={on}
                      className={`px-3 py-1.5 rounded-md text-sm border ${on ? "border-[var(--color-text)]" : "border-[var(--color-line)] text-[var(--color-text-muted)]"}`}
                    >
                      {w.name}
                    </button>
                  );
                })}
              </div>
            )}
            {status.workspaces.length === 0 && (
              <div className="flex items-center gap-2">
                <input aria-label="Workspace name" className={`${inputClass} min-w-0 flex-1`} value={wsName} onChange={(e) => setWsName(e.target.value)} />
                <Btn disabled={!!busy} onClick={() => void createWorkspace()}>
                  Make it
                </Btn>
              </div>
            )}
            {status.current_workspace && (
              <div className="flex items-center gap-3 mt-1">
                <Btn disabled={!!busy} onClick={() => void moveAll()}>
                  {busy === "move" ? "Moving…" : "Move my Personal notes here"}
                </Btn>
                {moved !== null && (
                  <span className="text-xs text-[var(--color-text-muted)]">
                    {moved === 0 ? "Nothing left in Personal." : `Moved ${moved}; their audio follows in the background.`}
                  </span>
                )}
                {syncStatus && <span className="text-xs text-[var(--color-text-muted)]">{syncLabel(syncStatus)}</span>}
              </div>
            )}
            {errorLine}
          </Row>
          <Row
            label="Sync audio"
            description="Each take's recording goes to the server, so your other computers and Agentum can play it. Off: only the text syncs."
            control={
              <Toggle
                checked={s.sync_audio !== "false"}
                onChange={(next) => update("sync_audio", next ? "true" : "false")}
                label="Sync audio"
              />
            }
          />
        </>
      )}
    </Section>
  );
}

function syncLabel(st: SyncStatus): string {
  switch (st) {
    case "syncing":
      return "Syncing…";
    case "idle":
      return "Synced";
    case "error":
      return "Can't reach the server; it tries again.";
    case "two_factor_required":
      return "This workspace needs two-factor sign-in.";
    default:
      return "";
  }
}
