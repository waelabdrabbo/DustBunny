import { beforeEach, describe, expect, it, vi } from "vitest";

const updateCheck = vi.fn();
const updateInstall = vi.fn();
const listen = vi.fn();

vi.mock("./api", () => ({
  api: {
    updateCheck: () => updateCheck(),
    updateInstall: () => updateInstall(),
  },
  onUpdateProgress: (handler: unknown) => listen(handler),
}));

const { useAppStore } = await import("./store");
const { listenForUpdateProgress, updateShare, useUpdateStore } =
  await import("./updates");

describe("update store", () => {
  beforeEach(() => {
    updateCheck.mockReset();
    updateInstall.mockReset();
    useAppStore.getState().setAvailableUpdate(null);
    useUpdateStore.getState().reset();
  });

  it("starts as available when an earlier check found a version", () => {
    useAppStore.getState().setAvailableUpdate("9.9.9");
    useUpdateStore.getState().reset();
    expect(useUpdateStore.getState()).toMatchObject({
      status: "available",
      version: "9.9.9",
    });
  });

  it("records a found update and its notes", async () => {
    updateCheck.mockResolvedValue({
      current_version: "0.1.0",
      version: "0.1.1",
      date: null,
      body: "Fixes",
    });
    await useUpdateStore.getState().check();
    expect(useUpdateStore.getState()).toMatchObject({
      status: "available",
      version: "0.1.1",
      notes: "Fixes",
    });
    expect(useAppStore.getState().availableUpdate).toBe("0.1.1");
  });

  it("keeps a quiet check from reporting errors or up to date", async () => {
    updateCheck.mockRejectedValue(new Error("offline"));
    await useUpdateStore.getState().check({ quiet: true });
    expect(useUpdateStore.getState().status).toBe("idle");
    updateCheck.mockResolvedValue(null);
    await useUpdateStore.getState().check({ quiet: true });
    expect(useUpdateStore.getState().status).toBe("idle");
    await useUpdateStore.getState().check();
    expect(useUpdateStore.getState().status).toBe("upToDate");
  });

  it("tracks a download from progress events and ends installed", async () => {
    let finish!: () => void;
    updateInstall.mockReturnValue(
      new Promise<void>((resolve) => {
        finish = resolve;
      }),
    );
    const install = useUpdateStore.getState().install();
    useUpdateStore.getState().applyProgress({
      state: "downloading",
      version: "0.1.1",
      downloaded: 50,
      total: 200,
    });
    expect(useUpdateStore.getState().status).toBe("downloading");
    expect(updateShare(useUpdateStore.getState().progress)).toBe(0.25);

    await useUpdateStore.getState().install();
    expect(updateInstall).toHaveBeenCalledTimes(1);

    finish();
    await install;
    expect(useUpdateStore.getState()).toMatchObject({
      status: "installed",
      version: "0.1.1",
    });
  });

  it("does not let a check interrupt a download", async () => {
    updateInstall.mockReturnValue(new Promise(() => {}));
    void useUpdateStore.getState().install();
    await useUpdateStore.getState().check();
    expect(updateCheck).not.toHaveBeenCalled();
    expect(useUpdateStore.getState().status).toBe("downloading");
  });

  it("routes progress events into the store", async () => {
    let handler!: (event: { state: "installed"; version: string }) => void;
    const unlisten = vi.fn();
    listen.mockImplementation(async (next) => {
      handler = next;
      return unlisten;
    });
    const stop = listenForUpdateProgress();
    await vi.waitFor(() => expect(handler).toBeDefined());
    handler({ state: "installed", version: "0.1.1" });
    expect(useUpdateStore.getState().status).toBe("installed");
    stop();
    expect(unlisten).toHaveBeenCalled();
  });

  it("survives an event bridge that cannot be subscribed", async () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    listen.mockRejectedValue(new Error("event bridge unavailable"));
    const stop = listenForUpdateProgress();
    await vi.waitFor(() => expect(warn).toHaveBeenCalled());
    stop();
    warn.mockRestore();
  });

  it("reports an unknown total as no share", () => {
    expect(updateShare({ downloaded: 10, total: null })).toBeNull();
  });
});
