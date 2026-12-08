import { describe, it, expect, vi, beforeEach } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SyncSection } from "./Sync";
import { mockTauri } from "../../../test/tauri";
import { DISCONNECTED, useCloudStore, type CloudStatus } from "../../../lib/cloud";
import { DEFAULTS, type EditableKey } from "../types";

const s = DEFAULTS as Record<EditableKey, string>;

function status(over: Partial<CloudStatus>): CloudStatus {
  return { ...DISCONNECTED, ...over };
}

beforeEach(() => {
  useCloudStore.setState({ status: DISCONNECTED, ready: true, syncStatus: null });
});

describe("the Sync section", () => {
  it("connects to the server you type", async () => {
    const configure = vi.fn();
    mockTauri({ cloud_configure: (args) => configure(args), cloud_status: () => status({ configured: true, base_url: "https://hub.lan/eardrop" }) });
    render(<SyncSection s={s} update={() => {}} />);
    await userEvent.type(screen.getByRole("textbox", { name: "Sync server" }), "https://hub.lan/eardrop");
    await userEvent.click(screen.getByRole("button", { name: "Connect" }));
    expect(configure).toHaveBeenCalledWith({ baseUrl: "https://hub.lan/eardrop" });
  });

  it("asks a connected, signed-out computer to sign in, and offers the first one to make the account", async () => {
    mockTauri({});
    useCloudStore.setState({ status: status({ configured: true, base_url: "https://hub.lan/eardrop" }) });
    render(<SyncSection s={s} update={() => {}} />);
    expect(screen.getByRole("button", { name: "Sign in" })).toBeInTheDocument();
    await userEvent.click(screen.getByRole("button", { name: /Make the account/ }));
    expect(screen.getByRole("textbox", { name: "Name" })).toBeInTheDocument();
  });

  it("once signed in: makes a workspace when there is none, and switches audio off as the backend reads it", async () => {
    const signedIn = status({ configured: true, logged_in: true, base_url: "https://hub.lan/eardrop", user: { id: "u", email: "me@x.lan", name: "Me", verified: false } });
    const create = vi.fn((_args: unknown) => ({ id: "w1", name: "My notes", role: "owner", plan_status: "none" }));
    mockTauri({ cloud_create_workspace: (args) => create(args), cloud_select_workspace: () => null, cloud_status: () => signedIn, notes_list: () => [] });
    useCloudStore.setState({ status: signedIn });
    const update = vi.fn();
    render(<SyncSection s={s} update={update} />);
    await userEvent.click(screen.getByRole("button", { name: "Make it" }));
    expect(create).toHaveBeenCalledWith({ name: "My notes" });
    await userEvent.click(screen.getByRole("switch", { name: "Sync audio" }));
    expect(update).toHaveBeenCalledWith("sync_audio", "false");
  });
});
