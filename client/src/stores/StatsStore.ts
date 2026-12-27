import { makeAutoObservable, runInAction } from "mobx";
import axios from "../api/axiosConfig";
import { logger } from "../utils/logger";
import type { RootStore } from "./RootStore";

export interface DashboardStats {
    total_images: number;
    total_videos: number;
    total_users: number;
    images_with_description: number;
    starred_images: number;
    starred_videos: number;
    images_with_embedding: number;
    verified_images: number;
    verified_videos: number;
    total_faces: number;
    total_persons: number;
    images_with_faces: number;
    images_face_pending: number;
    images_description_pending: number;
    thumbnail_count: number;
}

export interface PoolMetrics {
    size: number;
    available: number;
    max_size: number;
    utilization_percent: number;
}

export interface PoolStats {
    main_pool: PoolMetrics;
}

export interface GeoDbStats {
    total_boundaries: number;
    countries: number;
    states_provinces: number;
    counties: number;
    cities: number;
    other_boundaries: number;
    unique_countries: number;
}

export interface AiSettings {
    enable_ai_descriptions: boolean;
    enable_embeddings: boolean;
    embedding_parallel_count: number;
    enable_face_detection: boolean;
    face_detection_parallel_count: number;
}

export interface UpdateAiSettingsRequest {
    enable_ai_descriptions?: boolean;
    enable_embeddings?: boolean;
    embedding_parallel_count?: number;
    enable_face_detection?: boolean;
    face_detection_parallel_count?: number;
}

export interface SystemStats {
    cpu_usage_percent: number;
    memory_used_gb: number;
    memory_total_gb: number;
    memory_usage_percent: number;
    disk_used_gb: number;
    disk_total_gb: number;
    disk_available_gb: number;
    disk_usage_percent: number;
    gpu_info: string | null;
    gpu_usage_percent: number | null;
    gpu_memory_used_mb: number | null;
    gpu_memory_total_mb: number | null;
    cpu_temp_celsius: number | null;
    gpu_temp_celsius: number | null;
    uptime_seconds: number;
}

export interface ServiceHealth {
    status: string;
    database: string;
    geotagging_database: string;
    ai_service: string;
    timestamp: string;
}

export class StatsStore {
    rootStore: RootStore;
    stats: DashboardStats | null = null;
    poolStats: PoolStats | null = null;
    geoDbStats: GeoDbStats | null = null;
    aiSettings: AiSettings | null = null;
    systemStats: SystemStats | null = null;
    serviceHealth: ServiceHealth | null = null;
    isLoading: boolean = false;
    isPoolStatsLoading: boolean = false;
    isGeoDbStatsLoading: boolean = false;
    isAiSettingsLoading: boolean = false;
    isSystemStatsLoading: boolean = false;

    constructor(rootStore: RootStore) {
        makeAutoObservable(this);
        this.rootStore = rootStore;
    }

    fetchStats = async () => {
        this.isLoading = true;
        try {
            const response = await axios.get<DashboardStats>("/stats");
            runInAction(() => {
                this.stats = response.data;
            });
        } catch (error) {
            logger.error("Failed to fetch dashboard stats", error);
            this.rootStore.uiStore.setError("Failed to load dashboard statistics.");
        } finally {
            runInAction(() => {
                this.isLoading = false;
            });
        }
    };

    fetchPoolStats = async () => {
        this.isPoolStatsLoading = true;
        try {
            const response = await axios.get<PoolStats>("/pool-stats");
            runInAction(() => {
                this.poolStats = response.data;
            });
        } catch (error) {
            logger.error("Failed to fetch pool stats", error);
        } finally {
            runInAction(() => {
                this.isPoolStatsLoading = false;
            });
        }
    };

    fetchGeoDbStats = async () => {
        this.isGeoDbStatsLoading = true;
        try {
            const response = await axios.get<GeoDbStats>("/geodb-stats");
            runInAction(() => {
                this.geoDbStats = response.data;
            });
        } catch (error) {
            logger.error("Failed to fetch geodb stats", error);
        } finally {
            runInAction(() => {
                this.isGeoDbStatsLoading = false;
            });
        }
    };

    fetchAiSettings = async () => {
        this.isAiSettingsLoading = true;
        try {
            const response = await axios.get<AiSettings>("/ai-settings");
            runInAction(() => {
                this.aiSettings = response.data;
            });
        } catch (error) {
            logger.error("Failed to fetch AI settings", error);
        } finally {
            runInAction(() => {
                this.isAiSettingsLoading = false;
            });
        }
    };

    updateAiSettings = async (request: UpdateAiSettingsRequest) => {
        try {
            const response = await axios.put<AiSettings>("/ai-settings", request);
            runInAction(() => {
                this.aiSettings = response.data;
            });
        } catch (error) {
            logger.error("Failed to update AI settings", error);
            this.rootStore.uiStore.setError("Failed to update AI settings");
            throw error;
        }
    };

    fetchSystemStats = async () => {
        this.isSystemStatsLoading = true;
        try {
            const response = await axios.get<SystemStats>("/system-stats");
            runInAction(() => {
                this.systemStats = response.data;
            });
        } catch (error) {
            logger.error("Failed to fetch system stats", error);
        } finally {
            runInAction(() => {
                this.isSystemStatsLoading = false;
            });
        }
    };

    fetchServiceHealth = async () => {
        try {
            // /health is proxied directly by nginx (not under /api)
            const response = await axios.get<ServiceHealth>("/health", {
                baseURL: "",
                validateStatus: (status) => status === 200,
            });
            const contentType = String(response.headers?.["content-type"] ?? "").toLowerCase();
            const isJsonObject =
                contentType.includes("json") ||
                (response.data !== null && typeof response.data === "object");
            if (!isJsonObject) {
                throw new Error("Non-JSON /health response");
            }
            runInAction(() => { this.serviceHealth = response.data; });
        } catch (error) {
            logger.error("Service health check failed", error);
            runInAction(() => {
                this.serviceHealth = {
                    status: "offline",
                    database: "disconnected",
                    geotagging_database: "disconnected",
                    ai_service: "disconnected",
                    timestamp: new Date().toISOString(),
                };
            });
        }
    };

    fetchAllStats = async () => {
        await Promise.all([
            this.fetchStats(),
            this.fetchPoolStats(),
            this.fetchGeoDbStats(),
            this.fetchAiSettings(),
            this.fetchSystemStats(),
            this.fetchServiceHealth(),
        ]);
    };
}
