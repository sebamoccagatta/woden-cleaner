import { act, renderHook, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { IpcCommandError } from "../../shared/ipc";
import { deferred, makeOverview } from "../../tests/overviewFixtures";
import { fetchSystemOverview } from "./service";
import { useSystemOverviewSource } from "./useSystemOverviewSource";

vi.mock("./service", () => ({ fetchSystemOverview: vi.fn() }));
const fetchMock = vi.mocked(fetchSystemOverview);

beforeEach(() => {
  fetchMock.mockReset();
});

describe("useSystemOverviewSource", () => {
  it("starts loading and reads exactly once on mount", async () => {
    const pending = deferred<ReturnType<typeof makeOverview>>();
    fetchMock.mockReturnValue(pending.promise);

    const { result } = renderHook(() => useSystemOverviewSource());
    expect(result.current.status).toBe("loading");
    expect(result.current.isRefreshing).toBe(true);
    expect(result.current.data).toBeNull();
    expect(result.current.lastUpdated).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(1);

    await act(async () => pending.resolve(makeOverview()));
    expect(result.current.status).toBe("ready");
    expect(result.current.isRefreshing).toBe(false);
    expect(result.current.data?.deviceName).toBe("TEST-PC");
    expect(result.current.lastUpdated).toBeInstanceOf(Date);
  });

  it("reports an error when the first read fails and there is nothing to show", async () => {
    fetchMock.mockRejectedValue(
      new IpcCommandError("get_system_overview", { code: "internal", message: "x" }),
    );

    const { result } = renderHook(() => useSystemOverviewSource());
    await waitFor(() => expect(result.current.status).toBe("error"));
    expect(result.current.error?.code).toBe("internal");
    expect(result.current.data).toBeNull();
    expect(result.current.isRefreshing).toBe(false);
  });

  it("recovers from a failed first read when the user retries", async () => {
    fetchMock.mockRejectedValueOnce(new Error("boom")).mockResolvedValueOnce(makeOverview());

    const { result } = renderHook(() => useSystemOverviewSource());
    await waitFor(() => expect(result.current.status).toBe("error"));

    act(() => result.current.refresh());
    await waitFor(() => expect(result.current.status).toBe("ready"));
    expect(result.current.error).toBeNull();
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it("keeps the previous data when a refresh fails and still reports the error", async () => {
    fetchMock.mockResolvedValueOnce(makeOverview()).mockRejectedValueOnce(new Error("boom"));

    const { result } = renderHook(() => useSystemOverviewSource());
    await waitFor(() => expect(result.current.status).toBe("ready"));
    const firstUpdate = result.current.lastUpdated;

    act(() => result.current.refresh());
    await waitFor(() => expect(result.current.error).not.toBeNull());
    expect(result.current.status).toBe("ready");
    expect(result.current.data?.deviceName).toBe("TEST-PC");
    expect(result.current.lastUpdated).toBe(firstUpdate);
  });

  it("ignores refresh requests while one is already in flight", async () => {
    const pending = deferred<ReturnType<typeof makeOverview>>();
    fetchMock.mockReturnValue(pending.promise);

    const { result } = renderHook(() => useSystemOverviewSource());
    act(() => {
      result.current.refresh();
      result.current.refresh();
      result.current.refresh();
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);

    await act(async () => pending.resolve(makeOverview()));
    expect(fetchMock).toHaveBeenCalledTimes(1);
  });

  it("allows a new read once the previous one finished and updates the timestamp", async () => {
    fetchMock.mockResolvedValue(makeOverview());

    const { result } = renderHook(() => useSystemOverviewSource());
    await waitFor(() => expect(result.current.status).toBe("ready"));

    act(() => result.current.refresh());
    expect(result.current.isRefreshing).toBe(true);
    await waitFor(() => expect(result.current.isRefreshing).toBe(false));
    expect(fetchMock).toHaveBeenCalledTimes(2);
  });

  it("never polls: no further reads happen on their own", async () => {
    vi.useFakeTimers();
    try {
      fetchMock.mockResolvedValue(makeOverview());
      const { result } = renderHook(() => useSystemOverviewSource());
      await act(async () => {
        await vi.advanceTimersByTimeAsync(0);
      });
      expect(result.current.status).toBe("ready");

      await act(async () => {
        await vi.advanceTimersByTimeAsync(60 * 60 * 1000);
      });
      expect(fetchMock).toHaveBeenCalledTimes(1);
    } finally {
      vi.useRealTimers();
    }
  });

  it("does not update state after unmounting", async () => {
    const pending = deferred<ReturnType<typeof makeOverview>>();
    fetchMock.mockReturnValue(pending.promise);
    const errors = vi.spyOn(console, "error").mockImplementation(() => {});

    const { unmount } = renderHook(() => useSystemOverviewSource());
    unmount();
    await act(async () => pending.resolve(makeOverview()));

    expect(errors).not.toHaveBeenCalled();
    errors.mockRestore();
  });
});
