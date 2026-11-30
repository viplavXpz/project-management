/**
 * Pure rules of the uploader (D2, D5): the part plan (the twin of `domain::media::part_plan`),
 * the retry schedule from the Timeouts table, the state machine of one upload row, resume
 * fingerprints, the checks made before anything is sent, and the progress wording. Nothing here
 * touches the network, IndexedDB or the DOM, so vitest runs it in Node.
 */
import { formatBytes, formatEta } from '$lib/media/format';
import type { FilePurpose } from '$lib/media/types';

/** 10 GiB, the binding per-file limit (`domain::media::MAX_FILE_BYTES`). */
export const MAX_FILE_BYTES = 10 * 1024 * 1024 * 1024;
/** Every part but the last is exactly this size (`domain::media::PART_BYTES`). */
export const PART_BYTES = 16 * 1024 * 1024;
/** At most this many part URLs per sign request (`domain::media::MAX_PARTS_PER_REQUEST`). */
export const MAX_PARTS_PER_REQUEST = 50;
/** Parts in flight at once for one file. */
export const PARALLEL_PARTS = 4;
/** The hasher state is saved to IndexedDB every this many parts' worth of bytes. */
export const HASH_SAVE_EVERY_PARTS = 4;
/** One part PUT may take this long before it is aborted and retried. */
export const PART_TIMEOUT_MS = 5 * 60 * 1000;
/** Waits before each retry of a failed part (6 retries after the first try). */
export const RETRY_DELAYS_MS = [1000, 2000, 4000, 8000, 16000, 32000] as const;
/** An expired part URL (the store answers 400 or 403) is re-signed at most this often per part. */
export const MAX_RESIGNS_PER_PART = 3;
/** A signed URL that expires sooner than this is signed again before use. */
export const URL_MARGIN_MS = 60 * 1000;
/** The fingerprint hashes this much of the start of the file. */
export const HEAD_BYTES = 1024 * 1024;

export interface PartPlan {
	partBytes: number;
	parts: number;
}

/** Fixed 16 MiB parts, never fewer than one (`domain::media::part_plan`). */
export function partPlan(size: number): PartPlan {
	return { partBytes: PART_BYTES, parts: Math.max(1, Math.ceil(size / PART_BYTES)) };
}

/** The byte range of part `n` (1-based) of a file of `size` bytes. */
export function partRange(n: number, size: number, partBytes: number): { start: number; end: number } {
	const start = (n - 1) * partBytes;
	return { start, end: Math.min(size, start + partBytes) };
}

/** The part numbers `1..parts` that are not in `done`, in order. */
export function remainingParts(parts: number, done: Iterable<number>): number[] {
	const have = new Set(done);
	const out: number[] = [];
	for (let n = 1; n <= parts; n++) if (!have.has(n)) out.push(n);
	return out;
}

/** `numbers` cut into groups of at most `size`. */
export function batches<T>(numbers: T[], size: number): T[][] {
	const out: T[][] = [];
	for (let i = 0; i < numbers.length; i += size) out.push(numbers.slice(i, i + size));
	return out;
}

/** Bytes held by the finished parts `done`. */
export function sentBytes(done: Iterable<number>, size: number, partBytes: number): number {
	let total = 0;
	for (const n of new Set(done)) {
		const r = partRange(n, size, partBytes);
		if (r.end > r.start) total += r.end - r.start;
	}
	return total;
}

// ---------------------------------------------------------------------------------------------
// The state of one upload row
// ---------------------------------------------------------------------------------------------

/**
 * - `queued`: waiting for the file before it (files upload one at a time, four parts at once).
 * - `uploading`: parts are being sent (the SHA-256 runs alongside).
 * - `hashing`: every part is sent, the SHA-256 is still being worked out.
 * - `paused`: the person paused it. `offline`: paused because the connection is lost.
 * - `completing`: the server is putting the parts together.
 * - `processing`: uploaded; the server is preparing it. `ready`: prepared. `failed`: stopped.
 */
export type UploadState =
	| 'queued'
	| 'hashing'
	| 'uploading'
	| 'paused'
	| 'offline'
	| 'completing'
	| 'processing'
	| 'ready'
	| 'failed';

export type UploadEvent =
	| 'start'
	| 'parts_sent'
	| 'ready_to_complete'
	| 'pause'
	| 'resume'
	| 'offline'
	| 'online'
	| 'completed'
	| 'processed'
	| 'error';

const TABLE: Record<UploadState, Partial<Record<UploadEvent, UploadState>>> = {
	queued: { start: 'uploading', error: 'failed' },
	uploading: {
		parts_sent: 'hashing',
		ready_to_complete: 'completing',
		pause: 'paused',
		offline: 'offline',
		error: 'failed'
	},
	// Hashing needs no network, so going offline changes nothing here.
	hashing: { ready_to_complete: 'completing', pause: 'paused', offline: 'hashing', error: 'failed' },
	paused: { resume: 'uploading', error: 'failed' },
	offline: { online: 'uploading', pause: 'paused', error: 'failed' },
	completing: { completed: 'processing', error: 'failed' },
	processing: { processed: 'ready', error: 'failed' },
	ready: {},
	failed: { resume: 'uploading' }
};

/** The next state, or null when `event` does not apply in `state`. */
export function transition(state: UploadState, event: UploadEvent): UploadState | null {
	return TABLE[state][event] ?? null;
}

/** Whether leaving the page now would interrupt work (the `beforeunload` warning). */
export function isBusy(state: UploadState): boolean {
	return state === 'queued' || state === 'uploading' || state === 'hashing' || state === 'offline' || state === 'completing';
}

// ---------------------------------------------------------------------------------------------
// Resume
// ---------------------------------------------------------------------------------------------

/** What identifies the file a session was started with (kept in IndexedDB). */
export interface Fingerprint {
	name: string;
	size: number;
	lastModified: number;
	/** SHA-256 of the first MiB, hex; '' when hashing is unavailable in this browser. */
	headSha256: string;
}

export function fingerprintsMatch(a: Fingerprint, b: Fingerprint): boolean {
	return a.name === b.name && a.size === b.size && a.lastModified === b.lastModified && a.headSha256 === b.headSha256;
}

/**
 * Whether `chosen` may continue the session. With the fingerprint this browser saved, all of it
 * must match; without one (another browser, cleared storage) the name and size the server knows
 * must. Either way the server's name and size must match, and the server re-hashes the whole
 * object afterwards, so a wrong file can never be accepted silently.
 */
export function checkResume(
	saved: Fingerprint | null,
	server: { original_name: string; size: number },
	chosen: Fingerprint
): 'ok' | 'different_file' {
	if (chosen.name !== server.original_name || chosen.size !== server.size) return 'different_file';
	if (saved && !fingerprintsMatch(saved, chosen)) return 'different_file';
	return 'ok';
}

// ---------------------------------------------------------------------------------------------
// Checks before anything is sent (the same codes as `domain::media::classify`)
// ---------------------------------------------------------------------------------------------

const MEDIA_EXTENSIONS = ['mp4', 'm4v', 'mov', 'jpg', 'jpeg', 'png', 'tif', 'tiff', 'exr', 'psd', 'glb'];
/** `domain::media::BRIEF_OTHER_EXTENSIONS` plus PDF. */
export const BRIEF_EXTENSIONS = [
	'pdf',
	'doc', 'docx', 'xls', 'xlsx', 'ppt', 'pptx', 'odt', 'ods', 'odp', 'rtf', 'csv', 'key', 'pages', 'numbers',
	'zip', '7z', 'rar',
	'dwg', 'dxf', 'dwf', 'step', 'stp', 'iges', 'igs', '3dm', 'skp', 'sldprt', 'sldasm', 'fbx', 'obj', 'usdz',
	'ai', 'eps', 'indd', 'idml', 'aep', 'prproj', 'psb', 'svg'
];

export function extensionsFor(purpose: FilePurpose): string[] {
	return purpose === 'brief' ? [...MEDIA_EXTENSIONS, ...BRIEF_EXTENSIONS] : MEDIA_EXTENSIONS;
}

/** The file input's `accept` list. */
export function acceptFor(purpose: FilePurpose): string {
	return extensionsFor(purpose)
		.map((e) => `.${e}`)
		.join(',');
}

/** The refusal the server would give for this name and size, or null. */
export function precheck(purpose: FilePurpose, name: string, size: number): string | null {
	if (size === 0) return 'empty_file';
	if (size > MAX_FILE_BYTES) return 'file_too_large';
	const dot = name.lastIndexOf('.');
	const ext = dot >= 0 ? name.slice(dot + 1).toLowerCase() : '';
	if (!ext || !extensionsFor(purpose).includes(ext)) return 'unsupported_type';
	return null;
}

/** A slot name from a file name when none was given: the name without its extension, ≤ 80 characters. */
export function slotNameFor(filename: string): string {
	const dot = filename.lastIndexOf('.');
	const stem = dot > 0 ? filename.slice(0, dot) : filename;
	return [...stem.trim()].slice(0, 80).join('');
}

// ---------------------------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------------------------

/** "1.2 GB of 4.4 GB · about 6 min left" (the time only once it is known). */
export function progressText(sent: number, size: number, etaSeconds: number | undefined): string {
	const base = `${formatBytes(sent)} of ${formatBytes(size)}`;
	const eta = formatEta(etaSeconds);
	return eta ? `${base} · ${eta}` : base;
}

/** The quarters the live region announces (completion is announced on its own). */
export const ANNOUNCE_STEPS = [25, 50, 75] as const;

/** The highest quarter passed going from `before` to `after` (fractions 0..1), or null. */
export function milestoneCrossed(before: number, after: number): number | null {
	let crossed: number | null = null;
	for (const step of ANNOUNCE_STEPS) {
		if (before * 100 < step && after * 100 >= step && after < 1) crossed = step;
	}
	return crossed;
}

/** A smoothed upload rate, for the time left. */
export function createRate(smoothing = 0.3) {
	let last: { bytes: number; at: number } | null = null;
	let rate = 0;
	return {
		/** Record that `bytes` had been sent at time `at` (ms). */
		sample(bytes: number, at: number) {
			if (last && at > last.at && bytes >= last.bytes) {
				const now = ((bytes - last.bytes) * 1000) / (at - last.at);
				rate = rate === 0 ? now : rate * (1 - smoothing) + now * smoothing;
			}
			last = { bytes, at };
		},
		/** Forget the clock (after a pause or going offline) but keep the rate. */
		reset() {
			last = null;
		},
		/** Seconds left, or undefined while the rate is unknown. */
		eta(sent: number, size: number): number | undefined {
			return rate > 0 ? Math.max(0, size - sent) / rate : undefined;
		}
	};
}
