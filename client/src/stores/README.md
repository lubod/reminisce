# Frontend MobX Stores (`client/src/stores/`)

## Purpose
State management layer implementing reactive state stores powered by MobX and MobX React Lite.

## Store Architecture & Conventions
- **RootStore Singleton**: `RootStore` instantiates all sub-stores and holds references to them (`this.authStore`, `this.mediaStore`, etc.), enabling cross-store interaction via constructor injected `rootStore`.
- **MobX Action Invariants**:
  - Class constructors invoke `makeAutoObservable(this)`.
  - Async state mutations following `await` MUST be wrapped in `runInAction(() => { ... })` to satisfy MobX strict mode rules.
- **Error Routing**: Domain stores capture API errors and push global notification banners via `rootStore.uiStore.setError(...)` (or set component-visible error states).

## Store Inventory (10 Stores)

| Store | Role |
|-------|------|
| [RootStore.ts](RootStore.ts) | Central container instantiating and wiring all sub-stores |
| [AuthStore.ts](AuthStore.ts) | Session state (HttpOnly cookie), current user identity, authentication status |
| [MediaStore.ts](MediaStore.ts) | Media gallery grid state, pagination, filtering, search criteria, selection, `dispose()` reaction cleanup |
| [PersonStore.ts](PersonStore.ts) | Face recognition clusters, person naming, and face assignment |
| [LabelStore.ts](LabelStore.ts) | Tagging system, custom labels, and label assignment |
| [DuplicatesStore.ts](DuplicatesStore.ts) | Near-duplicate image pairs, similarity scores, and review resolution |
| [StatsStore.ts](StatsStore.ts) | Dashboard metrics, hardware storage stats, and database telemetry |
| [SystemStore.ts](SystemStore.ts) | Logs, alerts, errors, GPU status, DB pool stats, and AI service diagnostics |
| [TrashStore.ts](TrashStore.ts) | Soft-deleted media items and restoration |
| [UIStore.ts](UIStore.ts) | Global UI state (loading/error/success flags, full-screen mode) |

## Invariants & Gotchas
- **Reaction Debouncing**: `MediaStore` uses MobX reactions to automatically refetch gallery pages when filter options change. Do not invoke manual refetch loops inside UI components.
- **Blob Memory Cleanup**: When generating `URL.createObjectURL(...)` for local media previews, always revoke object URLs upon component unmount or preview update (`URL.revokeObjectURL(url)`).
