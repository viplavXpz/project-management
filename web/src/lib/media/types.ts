/**
 * The media API's types, re-exported from the generated contract (`$lib/api/schema.d.ts`, made by
 * `npm run gen:api`), so pages and components import one stable module and never restate a
 * shape by hand. Per-audience pairs (`…Studio` / `…Client`) stay separate: client shapes have no
 * internal keys at all (D20), and the type guards below tell them apart by a studio-only key.
 */
import type { components } from '$lib/api/schema';

type Schemas = components['schemas'];

// Enums shared with the domain.
export type FilePurpose = Schemas['FilePurpose'];
export type MediaKind = Schemas['MediaKind'];
export type VersionKind = Schemas['VersionKind'];
export type WatermarkMode = Schemas['WatermarkMode'];
export type JobKind = Schemas['JobKind'];

// Playback manifests (Task 13).
export type FpsView = Schemas['FpsView'];
export type MediaSource = Schemas['MediaSource'];
export type MediaPoster = Schemas['MediaPoster'];
export type MediaSprite = Schemas['MediaSprite'];
export type WatermarkView = Schemas['WatermarkView'];
export type MediaManifestStudio = Schemas['MediaManifestStudio'];
export type MediaManifestClient = Schemas['MediaManifestClient'];
export type MediaManifest = MediaManifestStudio | MediaManifestClient;

// Versions, items, files and slots (Task 12).
export type VersionStudio = Schemas['VersionStudio'];
export type VersionClient = Schemas['VersionClient'];
export type Version = VersionStudio | VersionClient;
export type ItemStudio = Schemas['ItemStudio'];
export type ItemClient = Schemas['ItemClient'];
export type FileStudio = Schemas['FileStudio'];
export type FileClient = Schemas['FileClient'];
export type SlotView = Schemas['SlotView'];
export type CreateVersion = Schemas['CreateVersion'];
export type UpdateVersion = Schemas['UpdateVersion'];
export type SetItems = Schemas['SetItems'];
export type ItemBody = Schemas['ItemBody'];

// Uploads (Task 12).
export type BeginUpload = Schemas['BeginUpload'];
export type UploadStarted = Schemas['UploadStarted'];
export type PartsRequest = Schemas['PartsRequest'];
export type SignedPart = Schemas['SignedPart'];
export type SignedParts = Schemas['SignedParts'];
export type UploadStatus = Schemas['UploadStatus'];
export type CompleteUpload = Schemas['CompleteUpload'];
export type UploadCompleted = Schemas['UploadCompleted'];
export type UploadSummary = Schemas['UploadSummary'];

// Briefs, final delivery, downloads, admin jobs (Task 13).
export type BriefFileStudio = Schemas['BriefFileStudio'];
export type BriefFileClient = Schemas['BriefFileClient'];
export type BriefStudio = Schemas['BriefStudio'];
export type BriefClient = Schemas['BriefClient'];
export type FinalFileStudio = Schemas['FinalFileStudio'];
export type FinalFileClient = Schemas['FinalFileClient'];
export type FinalVersionStudio = Schemas['FinalVersionStudio'];
export type FinalVersionClient = Schemas['FinalVersionClient'];
export type DeliveryStudio = Schemas['DeliveryStudio'];
export type DeliveryClient = Schemas['DeliveryClient'];
export type WithdrawnFinalClient = Schemas['WithdrawnFinalClient'];
export type DownloadLink = Schemas['DownloadLink'];
export type DownloadLogEntry = Schemas['DownloadLogEntry'];
export type JobView = Schemas['JobView'];

/** A studio manifest (it carries `status`, which the client shape never has). */
export function isStudioManifest(m: MediaManifest): m is MediaManifestStudio {
	return 'status' in m;
}

/** A studio version (it carries the studio `number`, which clients never see). */
export function isStudioVersion(v: Version): v is VersionStudio {
	return 'number' in v;
}
