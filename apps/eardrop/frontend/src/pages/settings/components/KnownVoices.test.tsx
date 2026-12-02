import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { mockTauri } from "../../../test/tauri";
import { KnownVoices } from "./KnownVoices";

describe("KnownVoices", () => {
  it("lists the voices Eardrop knows and forgets one", async () => {
    const forget = vi.fn(() => null);
    mockTauri({
      voices_list: () => [
        { name: "Ana", seconds: 1500, updatedAt: 0 },
        { name: "Bo", seconds: 20, updatedAt: 0 },
      ],
      voices_forget: forget,
    });
    render(<KnownVoices />);

    expect(await screen.findByText("Ana")).toBeInTheDocument();
    expect(screen.getByText("learned from 25 min of speech")).toBeInTheDocument();
    expect(screen.getByText("learned from 1 min of speech")).toBeInTheDocument();
    await userEvent.click(screen.getByTitle("Forget Ana's voice"));
    expect(forget).toHaveBeenCalledWith(expect.objectContaining({ name: "Ana" }));
    expect(screen.queryByText("Ana")).not.toBeInTheDocument();
    expect(screen.getByText("Bo")).toBeInTheDocument();
  });

  it("says how to teach it when it knows nobody", async () => {
    mockTauri({ voices_list: () => [] });
    render(<KnownVoices />);
    expect(await screen.findByText("None yet.")).toBeInTheDocument();
  });
});
