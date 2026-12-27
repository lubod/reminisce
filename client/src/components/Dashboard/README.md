# Dashboard Tab Modules (`client/src/components/Dashboard/`)

Decomposed tab and modal components rendered by `Dashboard.tsx`:

- [OverviewTab.tsx](OverviewTab.tsx): Summary counts, storage usage, and category breakdowns (`StatsStore`).
- [BackupTab.tsx](BackupTab.tsx): P2P node status, backup replication progress, and verification trigger (`StatsStore`).
- [ImportTab.tsx](ImportTab.tsx): Directory import status and triggers (`MediaStore`).
- [SettingsTab.tsx](SettingsTab.tsx): AI model configuration and orientation/re-indexing actions (`StatsStore`).
- [SystemTab.tsx](SystemTab.tsx): System logs, alerts, errors, DB pool metrics, and GPU status (`SystemStore`).
- [VerifyBackupModal.tsx](VerifyBackupModal.tsx): On-demand P2P shard consistency audit modal.
