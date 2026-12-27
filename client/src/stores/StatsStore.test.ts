import { describe, it, expect, vi, beforeEach } from "vitest";
import { StatsStore } from "./StatsStore";
import type { RootStore } from "./RootStore";

const mocks = vi.hoisted(() => {
    const routes: Record<string, () => unknown> = {};
    const get = vi.fn(async (url: string) => {
        const fn = routes[url];
        if (!fn) return { data: {}, status: 200 };
        return fn();
    });
    const put = vi.fn(async (url: string) => {
        const fn = routes["PUT " + url];
        if (!fn) return { data: {}, status: 200 };
        return fn();
    });
    const clear = () => { for (const k of Object.keys(routes)) delete routes[k]; };
    return { api: { get, put }, routes, clear };
});

vi.mock("../api/axiosConfig", () => ({ __esModule: true, default: mocks.api }));

function makeStore(): { store: StatsStore; errors: string[]; successes: string[] } {
    const errors: string[] = [];
    const successes: string[] = [];
    const mockRoot = {
        uiStore: {
            setError: (m: string) => errors.push(m),
            setSuccess: (m: string) => successes.push(m),
            setLoading: () => {},
        },
    } as unknown as RootStore;
    return { store: new StatsStore(mockRoot), errors, successes };
}

describe("StatsStore", () => {
    beforeEach(() => mocks.clear());

    it("fetchStats populates stats and clears loading", async () => {
        mocks.routes["/stats"] = () => ({ data: { total_images: 5, total_videos: 2 } });
        const { store } = makeStore();
        await store.fetchStats();
        expect(store.stats?.total_images).toBe(5);
        expect(store.isLoading).toBe(false);
    });

    it("fetchStats failure surfaces an error", async () => {
        mocks.routes["/stats"] = () => { throw new Error("x"); };
        const { store, errors } = makeStore();
        await store.fetchStats();
        expect(errors).toContain("Failed to load dashboard statistics.");
        expect(store.isLoading).toBe(false);
    });

    it("fetchPoolStats populates pool stats (and tolerates failure)", async () => {
        mocks.routes["/pool-stats"] = () => ({ data: { main_pool: { size: 1, available: 2, max_size: 10, utilization_percent: 30 } } });
        const { store } = makeStore();
        await store.fetchPoolStats();
        expect(store.poolStats?.main_pool.size).toBe(1);
        expect(store.isPoolStatsLoading).toBe(false);

        mocks.routes["/pool-stats"] = () => { throw new Error("x"); };
        await store.fetchPoolStats();
        expect(store.isPoolStatsLoading).toBe(false);
    });

    it("fetchGeoDbStats populates geodb stats (and tolerates failure)", async () => {
        mocks.routes["/geodb-stats"] = () => ({ data: { countries: 42 } });
        const { store } = makeStore();
        await store.fetchGeoDbStats();
        expect(store.geoDbStats?.countries).toBe(42);
        expect(store.isGeoDbStatsLoading).toBe(false);

        mocks.routes["/geodb-stats"] = () => { throw new Error("x"); };
        await store.fetchGeoDbStats();
        expect(store.isGeoDbStatsLoading).toBe(false);
    });

    it("fetchAiSettings populates AI settings (and tolerates failure)", async () => {
        mocks.routes["/ai-settings"] = () => ({ data: { enable_ai_descriptions: true } });
        const { store } = makeStore();
        await store.fetchAiSettings();
        expect(store.aiSettings?.enable_ai_descriptions).toBe(true);
        expect(store.isAiSettingsLoading).toBe(false);

        mocks.routes["/ai-settings"] = () => { throw new Error("x"); };
        await store.fetchAiSettings();
        expect(store.isAiSettingsLoading).toBe(false);
    });

    it("updateAiSettings updates stored settings on success", async () => {
        mocks.routes["PUT /ai-settings"] = () => ({ data: { enable_ai_descriptions: false } });
        const { store } = makeStore();
        await store.updateAiSettings({ enable_ai_descriptions: false });
        expect(store.aiSettings?.enable_ai_descriptions).toBe(false);
    });

    it("updateAiSettings failure surfaces an error and rethrows", async () => {
        mocks.routes["PUT /ai-settings"] = () => { throw new Error("x"); };
        const { store, errors } = makeStore();
        await expect(store.updateAiSettings({})).rejects.toThrow();
        expect(errors).toContain("Failed to update AI settings");
    });

    it("fetchSystemStats populates system stats (and tolerates failure)", async () => {
        mocks.routes["/system-stats"] = () => ({ data: { cpu_usage_percent: 12, memory_total_gb: 16 } });
        const { store } = makeStore();
        await store.fetchSystemStats();
        expect(store.systemStats?.cpu_usage_percent).toBe(12);
        expect(store.isSystemStatsLoading).toBe(false);

        mocks.routes["/system-stats"] = () => { throw new Error("x"); };
        await store.fetchSystemStats();
        expect(store.isSystemStatsLoading).toBe(false);
    });

    it("fetchServiceHealth uses the un-proxied /health endpoint", async () => {
        mocks.routes["/health"] = () => ({ data: { status: "ok" } });
        const { store } = makeStore();
        await store.fetchServiceHealth();
        expect(store.serviceHealth?.status).toBe("ok");
        expect(mocks.api.get).toHaveBeenCalledWith("/health", expect.objectContaining({ baseURL: "" }));
    });

    it("fetchServiceHealth treats a 200 non-JSON payload as offline", async () => {
        mocks.routes["/health"] = () => ({
            data: "<html>502 Bad Gateway</html>",
            status: 200,
            headers: { "content-type": "text/html" },
        });
        const { store } = makeStore();
        await store.fetchServiceHealth();
        expect(store.serviceHealth?.status).toBe("offline");
        expect(store.serviceHealth?.database).toBe("disconnected");
    });

    it("fetchServiceHealth falls back to an offline snapshot on failure", async () => {
        mocks.routes["/health"] = () => { throw new Error("x"); };
        const { store } = makeStore();
        await store.fetchServiceHealth();
        expect(store.serviceHealth?.status).toBe("offline");
        expect(store.serviceHealth?.database).toBe("disconnected");
    });

    it("fetchAllStats runs every collector without throwing", async () => {
        mocks.routes["/stats"] = () => ({ data: { total_images: 1 } });
        mocks.routes["/pool-stats"] = () => ({ data: {} });
        mocks.routes["/geodb-stats"] = () => ({ data: {} });
        mocks.routes["/ai-settings"] = () => ({ data: {} });
        mocks.routes["/system-stats"] = () => ({ data: {} });
        mocks.routes["/health"] = () => ({ data: { status: "ok" } });
        const { store } = makeStore();

        await store.fetchAllStats();
        expect(store.stats?.total_images).toBe(1);
    });
});
