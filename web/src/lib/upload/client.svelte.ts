/**
 * The page side of the uploader: one `createUploader(...)` per drop target (a version's slot, a
 * project's brief, the delivery masters). It begins each upload with the API, runs the part
 * engine in a module Web Worker (`worker.ts`), completes the upload (retrying while the store is
 * unavailable: complete is idempotent), attaches the file to its slot of the version
 * (`PUT …/items/{slot}`, which the server requires after complete and which leaves the other
 * items alone), and keeps resume data in IndexedDB (`store.ts`).
 *
 * Files upload one at a time (each with four parts in flight), so a selection of twenty files
 * never holds eighty parts of memory at once.
 *
 * Background steps (begin, sign, complete, attach) are not person-initiated saves, so they do
 * not take the page's mutate busy guard (a queued file would otherwise be skipped while another
 * save runs); they use the same error sentences (`errorText`) and reload the page data
 * (`invalidateAll`) when a file lands in a version. Cancel is a person's action and goes through
 * the mutator.
 */
import { invalidateAll } from '$app/navigation';
import { api, postJson, sendJson } from '$lib/api/client';
import { FILE_FAILED_FALLBACK, FILE_FAILURE_TEXT, FINAL_TOO_LARGE_TEXT, errorText, failureSentence } from '$lib/admin/errors';
import { formatBytes } from '$lib/media/format';
import type {
	FilePurpose,
	UploadStarted,
	UploadStatus,
	UploadSummary,
	VersionStudio
} from '$lib/media/types';
import { NETWORK_ERROR, createMutator, type MutateResult, type Mutator } from '$lib/ui/mutate.svelte';
import {
	RETRY_DELAYS_MS,
	checkResume,
	createRate,
	hearsConnection,
	isBusy,
	milestoneCrossed,
	precheck,
	isDuplicateSelection,
	sentBytes,
	transition,
	type UploadEvent,
	type UploadState
} from './plan';
import {
	deleteRecord,
	fingerprintOf,
	getRecord,
	pruneRecords,
	putRecord,
	updateRecord,
	type UploadRecord
} from './store';
import type { FromWorker, StartJob, ToWorker } from './worker';

export type { UploadState } from './plan';

export interface UploadItem {
	id: string;
	name: string;
	size: number;
	/** The chosen file's date, to tell two files of one name and size apart. */
	lastModified?: number;
	sent: number;
	state: UploadState;
	error?: string;
	etaSeconds?: number;
	/** A sentence for a state that needs one (offline, uploaded but not attached, …). */
	note?: string;
	/** Bytes the SHA-256 has covered (shown while `hashing`). */
	hashedBytes?: number;
	/** Whether Resume can try a failed upload again. */
	canRetry?: boolean;
	sessionId?: string;
	fileId?: string;
	/** The item it goes into, when named on this page (what the client will see). */
	itemName?: string;
}

/** A session the server still holds that this page is not running (closed tab, other device). */
export interface UnfinishedUpload {
	sessionId: string;
	name: string;
	size: number;
	percent: number;
	status: string;
	purpose: FilePurpose;
	/** Where it goes, when this browser remembers (its IndexedDB record): the version and item. */
	versionId: string | null;
	slotId: string | null;
	/** Whether this browser remembers the session at all (else it was started elsewhere). */
	known: boolean;
}

export type SlotTarget = { id: string } | { name: string };

export interface UploaderOptions {
	project: string;
	purpose: FilePurpose;
	/** The version the files are for (review or final). Each file is attached to it after upload. */
	versionId?: string | null;
	/**
	 * The slot: an existing one, or a name (found or created). Without one, each file gets the
	 * name given with it (`add(files, { names })`) or, without a name, the server's neutral one
	 * ("Item 3", "Master 3"): never the file's name, which clients would see (P-1, S-1).
	 */
	slot?: SlotTarget | null;
	/** Which purposes `loadUnfinished` lists (default: `purpose` only). */
	unfinishedPurposes?: FilePurpose[];
	/** The page's mutator (for Cancel). */
	mutator?: Mutator;
	/** Called once a file is uploaded (and attached, when there is a version). */
	onUploaded?: (fileId: string, item: UploadItem) => void;
	/** For tests: how the worker is made. */
	createWorker?: () => Worker;
}

export type ResumeResult = { ok: true } | { ok: false; message: string };

export const PART_FAILED =
	'Part of the file could not be sent after several tries. Check your connection, then choose Resume.';
export const DIFFERENT_FILE = 'This is a different file';
const WORKER_FAILED = 'The uploader could not start in this browser. Reload the page and try again.';
// P-3: the version page really has a way to do this now ("Add an uploaded file").
const NOT_ATTACHED =
	'Uploaded, but it could not be added to the version. Use “Add an uploaded file” on the version to add it.';
const NO_TARGET_RESUMED =
	'Uploaded. This browser doesn’t know which version it was for: use “Add an uploaded file” on the version to add it.';
/** How long each sentence stays in the live region before the next one (F-7). */
const ANNOUNCE_GAP_MS = 1500;

/** Plain sentences for files the server could not prepare (shared with the versions page). */
const FAILURE_TEXT = FILE_FAILURE_TEXT;
const FAILED_FALLBACK = FILE_FAILED_FALLBACK;

/** The sentence for a code from the worker or API, as `errorText` would give it. */
async function sentence(status: number | null, code: string | null, purpose?: FilePurpose): Promise<string> {
	if (code === 'part_failed') return PART_FAILED;
	if (code === 'file_too_large' && purpose === 'final') return FINAL_TOO_LARGE_TEXT;
	if (status === null || status === 0) return NETWORK_ERROR;
	return errorText(new Response(JSON.stringify(code ? { error: code } : {}), { status }));
}

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));

interface Runtime {
	file: File | null;
	worker: Worker | null;
	partsSent: boolean;
	hashDone: boolean;
	sha256: string | null;
	versionId: string | null;
	slotId: string | null;
	/** True when resuming without this browser's record: the target is unknown. */
	targetUnknown: boolean;
	rate: ReturnType<typeof createRate>;
	fraction: number;
	pollTimer: ReturnType<typeof setTimeout> | null;
	note: string | null;
	/** The item name typed for this file, or null for the server's neutral name. */
	slotName: string | null;
}

export function createUploader(options: UploaderOptions) {
	const mutator = options.mutator ?? createMutator();
	const prefix = `up-${Math.random().toString(36).slice(2, 8)}`;
	let seq = 0;
	const items = $state<UploadItem[]>([]);
	let unfinished = $state<UnfinishedUpload[]>([]);
	let announcement = $state('');
	const runtimes = new Map<string, Runtime>();
	let destroyed = false;
	let attachChain: Promise<void> = Promise.resolve();

	// F-7: sentences are queued, each shown long enough to be read out, so "X uploaded." is not
	// replaced at once by "Uploading Y started." before a screen reader speaks it. Quarter
	// progress of the same file replaces its own older entry instead of piling up.
	const pending: string[] = [];
	let announceTimer: ReturnType<typeof setTimeout> | null = null;
	function nextAnnouncement() {
		announceTimer = null;
		const text = pending.shift();
		if (text === undefined || destroyed) return;
		show(text);
		announceTimer = setTimeout(nextAnnouncement, ANNOUNCE_GAP_MS);
	}
	function say(text: string, replacePrefix?: string) {
		if (replacePrefix) {
			const at = pending.findIndex((p) => p.startsWith(replacePrefix));
			if (at >= 0) pending.splice(at, 1);
		}
		pending.push(text);
		if (!announceTimer) nextAnnouncement();
	}

	function show(text: string) {
		// The same sentence twice in a row is announced again thanks to the changing space.
		announcement = announcement === text ? `${text} ` : text;
	}

	function find(id: string): UploadItem | undefined {
		return items.find((i) => i.id === id);
	}

	function move(item: UploadItem, event: UploadEvent): boolean {
		const next = transition(item.state, event);
		if (!next) return false;
		item.state = next;
		return true;
	}

	function post(id: string, message: ToWorker) {
		runtimes.get(id)?.worker?.postMessage(message);
	}

	function stopWorker(id: string) {
		const rt = runtimes.get(id);
		if (!rt?.worker) return;
		rt.worker.postMessage({ type: 'stop' } satisfies ToWorker);
		rt.worker.terminate();
		rt.worker = null;
	}

	function newRuntime(file: File | null, versionId: string | null, slotId: string | null): Runtime {
		return {
			file,
			worker: null,
			partsSent: false,
			hashDone: false,
			sha256: null,
			versionId,
			slotId,
			targetUnknown: false,
			rate: createRate(),
			fraction: 0,
			pollTimer: null,
			note: null,
			slotName: null
		};
	}

	async function fail(item: UploadItem, message: string, canRetry: boolean) {
		const id = item.id;
		stopWorker(id);
		const live = find(id);
		if (!live) return;
		if (live.state !== 'failed' && !move(live, 'error')) live.state = 'failed';
		live.error = message;
		live.canRetry = canRetry;
		live.etaSeconds = undefined;
		say(`Upload of ${live.name} failed. ${message}`);
		startNext();
	}

	// ---------------------------------------------------------------------------------------
	// The queue
	// ---------------------------------------------------------------------------------------

	function running(): boolean {
		return items.some((i) => i.state === 'uploading' || i.state === 'hashing' || i.state === 'offline' || i.state === 'completing');
	}

	function startNext() {
		if (destroyed || running()) return;
		const next = items.find((i) => i.state === 'queued');
		if (next) void begin(next);
	}

	/**
	 * Queue files for upload. Files the server would refuse fail at once, with the reason.
	 * `names[i]` is the item name for `files[i]` (empty or missing: the server names it).
	 */
	function add(
		files: Iterable<File>,
		extra: { note?: string | null; names?: readonly (string | null | undefined)[] } = {}
	): UploadItem[] {
		const added: UploadItem[] = [];
		let index = 0;
		for (const file of files) {
			const duplicate = isDuplicateSelection(file, items);
			const item: UploadItem = { id: `${prefix}-${++seq}`, name: file.name, size: file.size, lastModified: file.lastModified, sent: 0, state: 'queued' };
			items.push(item);
			const live = items[items.length - 1];
			const rt = newRuntime(file, options.versionId ?? null, null);
			rt.note = extra.note ?? null;
			rt.slotName = extra.names?.[index]?.trim() || null;
			index += 1;
			if (rt.slotName) live.itemName = rt.slotName;
			runtimes.set(live.id, rt);
			added.push(live);
			if (duplicate) {
				// MEDIA-15: said, not silently uploaded twice.
				live.state = 'failed';
				live.canRetry = false;
				live.error = `${file.name} is already in this list, so this copy was not uploaded.`;
				say(`${file.name} was already chosen, so it was skipped.`);
				continue;
			}
			const refused = precheck(options.purpose, file.name, file.size);
			if (refused) {
				live.state = 'failed';
				live.canRetry = false;
				void sentence(422, refused, options.purpose).then((m) => {
					live.error = m;
					say(`${file.name} can’t be uploaded. ${m}`);
				});
			}
		}
		startNext();
		return added;
	}

	async function begin(item: UploadItem) {
		const rt = runtimes.get(item.id);
		if (!rt?.file || !move(item, 'start')) return;
		const file = rt.file;
		say(`Uploading ${item.name} started.`);
		const fingerprint = await fingerprintOf(file);
		const body: Record<string, unknown> = { purpose: options.purpose, filename: file.name, size: file.size };
		if (rt.note) body.note = rt.note;
		if (options.versionId) {
			body.version_id = options.versionId;
			if (options.slot && 'id' in options.slot) body.slot_id = options.slot.id;
			else if (options.slot) body.slot_name = options.slot.name;
			else if (rt.slotName) body.slot_name = rt.slotName;
			// Neither: the server makes a new item with a neutral name ("Item 3" / "Master 3",
			// fix contract 2), never one from the file name.
		}
		let res: Response;
		try {
			res = await postJson(fetch, `/api/projects/${options.project}/uploads`, body);
		} catch {
			return fail(item, NETWORK_ERROR, true);
		}
		if (!res.ok) return fail(item, await errorText(res), res.status >= 500 || res.status === 429);
		const started = (await res.json()) as UploadStarted;
		const live = find(item.id);
		if (!live || live.state === 'failed') {
			// Cancelled while beginning: give the session back.
			void sendJson(fetch, 'DELETE', `/api/uploads/${started.upload_id}`).catch(() => {});
			return;
		}
		live.sessionId = started.upload_id;
		live.fileId = started.file_id;
		rt.slotId = started.slot_id ?? null;
		const record: UploadRecord = {
			sessionId: started.upload_id,
			projectId: options.project,
			purpose: options.purpose,
			fileId: started.file_id,
			versionId: rt.versionId,
			slotId: rt.slotId,
			fingerprint,
			hashState: null,
			hashedBytes: 0,
			sha256: null,
			createdAt: Date.now()
		};
		await putRecord(record);
		runWorker(live, {
			uploadId: started.upload_id,
			file,
			size: file.size,
			partBytes: started.part_bytes,
			parts: started.parts,
			partsDone: [],
			hashState: null,
			hashedBytes: 0
		});
	}

	function runWorker(item: UploadItem, job: StartJob) {
		const rt = runtimes.get(item.id);
		if (!rt) return;
		let worker: Worker;
		try {
			worker = options.createWorker
				? options.createWorker()
				: new Worker(new URL('./worker.ts', import.meta.url), { type: 'module' });
		} catch {
			void fail(item, WORKER_FAILED, false);
			return;
		}
		rt.worker = worker;
		rt.partsSent = false;
		rt.hashDone = false;
		rt.rate.reset();
		worker.onerror = () => void fail(item, WORKER_FAILED, true);
		worker.onmessage = (e: MessageEvent<FromWorker>) => void onWorker(item.id, e.data);
		worker.postMessage({ type: 'start', job } satisfies ToWorker);
		if (typeof navigator !== 'undefined' && navigator.onLine === false) {
			worker.postMessage({ type: 'offline' } satisfies ToWorker);
		}
	}

	async function onWorker(id: string, msg: FromWorker) {
		const item = find(id);
		const rt = runtimes.get(id);
		if (!item || !rt || destroyed) return;
		switch (msg.type) {
			case 'progress': {
				item.sent = msg.sent;
				rt.rate.sample(msg.sent, Date.now());
				item.etaSeconds = item.state === 'uploading' ? rt.rate.eta(msg.sent, item.size) : undefined;
				const fraction = item.size > 0 ? msg.sent / item.size : 1;
				const step = milestoneCrossed(rt.fraction, fraction);
				rt.fraction = fraction;
				if (step !== null) say(`${item.name}: ${step} % uploaded.`, `${item.name}: `);
				break;
			}
			case 'parts-sent':
				rt.partsSent = true;
				item.etaSeconds = undefined;
				if (rt.hashDone) await complete(item);
				else move(item, 'parts_sent');
				break;
			case 'hash-progress':
				item.hashedBytes = msg.hashedBytes;
				break;
			case 'hash-state':
				if (item.sessionId) {
					await updateRecord(item.sessionId, { hashState: msg.state, hashedBytes: msg.hashedBytes });
				}
				break;
			case 'hash-done':
				rt.hashDone = true;
				rt.sha256 = msg.sha256;
				if (item.sessionId) await updateRecord(item.sessionId, { sha256: msg.sha256, hashState: null });
				if (rt.partsSent) await complete(item);
				break;
			case 'offline':
				if (move(item, 'offline')) {
					item.etaSeconds = undefined;
					rt.rate.reset();
					say(`Upload of ${item.name} paused: connection lost.`);
				}
				break;
			case 'online':
				if (move(item, 'online')) {
					rt.rate.reset();
					say(`Upload of ${item.name} continues.`);
				}
				break;
			case 'failed':
				await fail(item, await sentence(msg.status, msg.code, options.purpose), msg.retryable);
				break;
			case 'part-done':
				break;
		}
	}

	// ---------------------------------------------------------------------------------------
	// Complete, attach, watch processing
	// ---------------------------------------------------------------------------------------

	async function complete(item: UploadItem) {
		if (item.state === 'completing' || !item.sessionId) return;
		if (!move(item, 'ready_to_complete')) return;
		const rt = runtimes.get(item.id);
		const sessionId = item.sessionId;
		stopWorker(item.id);
		const body = rt?.sha256 ? { sha256: rt.sha256 } : {};
		let answer: Response | null = null;
		for (let attempt = 0; ; attempt++) {
			if (destroyed) return;
			let res: Response | null = null;
			try {
				res = await postJson(fetch, `/api/uploads/${sessionId}/complete`, body);
			} catch {
				res = null;
			}
			if (res?.ok) {
				answer = res;
				break;
			}
			const retryable = !res || res.status >= 500 || res.status === 429;
			if (!retryable || attempt >= RETRY_DELAYS_MS.length) {
				const message = res ? await errorText(res) : NETWORK_ERROR;
				// A refused complete aborts the session on the server: start again from scratch.
				if (res && res.status === 422) await deleteRecord(sessionId);
				return fail(item, message, retryable);
			}
			await wait(RETRY_DELAYS_MS[attempt]);
		}
		// The server says when the file could not go into its version (never silently).
		let notAttached: string | null = null;
		try {
			const done = (await answer?.json()) as { not_attached?: string } | undefined;
			notAttached = done?.not_attached ?? null;
		} catch {
			notAttached = null;
		}
		await deleteRecord(sessionId);
		const live = find(item.id);
		if (!live) return;
		live.sent = live.size;
		live.etaSeconds = undefined;
		move(live, 'completed');
		say(`${live.name} uploaded.`);
		startNext();
		let attached = false;
		if (rt?.targetUnknown) {
			live.note = NO_TARGET_RESUMED;
		} else if (notAttached) {
			live.note = `${NOT_ATTACHED} ${await sentence(422, notAttached, options.purpose)}`;
		} else if (rt?.versionId && rt.slotId) {
			const run = attachChain.then(() => attach(live, rt));
			attachChain = run.then(() => undefined);
			attached = await run;
		} else if (rt?.versionId) {
			// The server gave no item for it (an older API, or the version changed meanwhile).
			live.note = NOT_ATTACHED;
		}
		if (live.fileId) options.onUploaded?.(live.fileId, live);
		// Only a file that is in the version can be watched there (F-12: a failed attach would
		// otherwise be polled for two hours).
		if (attached && rt) watch(live, rt, 0);
	}

	/**
	 * Put the file into its slot of the version. The one-item endpoint keeps every other item
	 * as it is on the server, under the version lock, so two uploads into different slots at
	 * once never overwrite each other (a GET + full-list PUT here would).
	 */
	async function attach(item: UploadItem, rt: Runtime): Promise<boolean> {
		const project = options.project;
		const versionId = rt.versionId;
		if (!versionId || !rt.slotId || !item.fileId) return false;
		const path = `/api/projects/${project}/versions/${versionId}/items/${rt.slotId}`;
		for (let attempt = 0; attempt < 3; attempt++) {
			let res: Response | null = null;
			try {
				res = await sendJson(fetch, 'PUT', path, { file_id: item.fileId });
			} catch {
				res = null;
			}
			if (res?.ok) {
				try {
					await invalidateAll();
				} catch {
					// The page shows the new item on its next load.
				}
				return true;
			}
			if (res && res.status < 500 && res.status !== 429) {
				item.note = `${NOT_ATTACHED} ${await errorText(res)}`;
				return false;
			}
			await wait(RETRY_DELAYS_MS[attempt]);
		}
		item.note = `${NOT_ATTACHED} ${NETWORK_ERROR}`;
		return false;
	}

	/** Watch the file's processing on the version until it is ready or failed (up to two hours). */
	function watch(item: UploadItem, rt: Runtime, round: number) {
		if (destroyed || round > 400) return;
		const delay = Math.min(30_000, 3000 + round * 1000);
		rt.pollTimer = setTimeout(async () => {
			rt.pollTimer = null;
			const live = find(item.id);
			if (!live || live.state !== 'processing' || !rt.versionId) return;
			try {
				const res = await api(fetch, `/api/projects/${options.project}/versions/${rt.versionId}`);
				if (res.ok) {
					const version = (await res.json()) as VersionStudio;
					const file = version.items.find((i) => i.file.id === live.fileId)?.file;
					if (file?.status === 'ready') {
						move(live, 'processed');
						say(`${live.name} is ready.`);
						return;
					}
					if (!file) {
						// No longer in the version (replaced or removed meanwhile): stop watching.
						return;
					}
					if (['failed', 'corrupt', 'rejected'].includes(file.status)) {
						move(live, 'error');
						live.error =
							file.status === 'corrupt'
								? FAILURE_TEXT.corrupt
								: failureSentence(file.failure_code, (file as { media_kind?: string }).media_kind);
						live.canRetry = false;
						say(`${live.name} could not be prepared. ${live.error}`);
						return;
					}
				}
			} catch {
				// Try again on the next round.
			}
			watch(live, rt, round + 1);
		}, delay);
	}

	// ---------------------------------------------------------------------------------------
	// Pause, resume, cancel
	// ---------------------------------------------------------------------------------------

	function pause(id: string) {
		const item = find(id);
		if (!item || !move(item, 'pause')) return;
		item.etaSeconds = undefined;
		runtimes.get(id)?.rate.reset();
		post(id, { type: 'pause' });
		say(`Upload of ${item.name} paused.`);
		startNext();
	}

	async function resume(id: string) {
		const item = find(id);
		const rt = runtimes.get(id);
		if (!item || !rt) return;
		if (item.state === 'paused') {
			if (!move(item, 'resume')) return;
			rt.rate.reset();
			say(`Upload of ${item.name} resumed.`);
			if (rt.partsSent && rt.hashDone) {
				// Both finished just as it was paused: nothing is left to send.
				await complete(item);
			} else if (rt.worker) {
				// F-4: tell the engine how the connection is now, before it carries on (it may
				// have gone offline before the pause and come back while paused).
				post(id, { type: navigator.onLine === false ? 'offline' : 'online' });
				post(id, { type: 'resume' });
				if (rt.partsSent) move(item, 'parts_sent');
			}
			return;
		}
		if (item.state !== 'failed' || !item.canRetry) return;
		item.error = undefined;
		if (!item.sessionId) {
			// It never began: queue it again.
			item.state = 'queued';
			startNext();
			return;
		}
		if (!rt.file) return;
		await restart(item, rt, rt.file);
	}

	/** Carry on with an existing session: ask the server which parts it holds, then send the rest. */
	async function restart(item: UploadItem, rt: Runtime, file: File, known?: UploadStatus) {
		const sessionId = item.sessionId!;
		let status = known;
		if (!status) {
			let res: Response;
			try {
				res = await api(fetch, `/api/uploads/${sessionId}`);
			} catch {
				return fail(item, NETWORK_ERROR, true);
			}
			if (!res.ok) return fail(item, await errorText(res), res.status >= 500);
			status = (await res.json()) as UploadStatus;
		}
		const record = await getRecord(sessionId);
		if (status.status === 'completing') {
			rt.sha256 = record?.sha256 ?? null;
			rt.hashDone = true;
			rt.partsSent = true;
			item.state = 'uploading';
			await complete(item);
			return;
		}
		if (status.status !== 'active') {
			await deleteRecord(sessionId);
			return fail(item, await sentence(422, 'upload_not_active'), false);
		}
		item.state = 'uploading';
		item.sent = sentBytes(status.parts_done, status.size, status.part_bytes);
		rt.fraction = item.size > 0 ? item.sent / item.size : 0;
		say(`Upload of ${item.name} resumed.`);
		runWorker(item, {
			uploadId: sessionId,
			file,
			size: status.size,
			partBytes: status.part_bytes,
			parts: status.parts,
			partsDone: status.parts_done,
			hashState: record?.hashState ?? null,
			hashedBytes: record?.hashedBytes ?? 0,
			knownSha256: record?.sha256 ?? null
		});
	}

	/** Cancel an upload; asks nothing (the component confirms first). */
	async function cancel(id: string): Promise<MutateResult | { status: 'ok' }> {
		const item = find(id);
		if (!item) return { status: 'ok' };
		const rt = runtimes.get(id);
		const wasRunning = item.state === 'uploading' || item.state === 'hashing' || item.state === 'offline';
		if (!item.sessionId || item.state === 'ready' || item.state === 'processing' || (item.state === 'failed' && !item.canRetry)) {
			remove(id);
			return { status: 'ok' };
		}
		if (wasRunning) post(id, { type: 'pause' });
		const sessionId = item.sessionId;
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/uploads/${sessionId}`), {
			done: `Upload of ${item.name} cancelled.`,
			invalidate: false
		});
		const gone = result.status === 'error' && (result.res?.status === 404 || result.code === 'upload_not_active');
		if (result.status === 'ok' || gone) {
			await deleteRecord(sessionId);
			remove(id);
			say(`Upload of ${item.name} cancelled.`);
			startNext();
			return result.status === 'ok' ? result : { status: 'ok' };
		}
		// Not cancelled (skipped, refused or no connection): carry on as before.
		if (wasRunning && rt?.worker) post(id, { type: 'resume' });
		return result;
	}

	/** Take a finished or failed row off the list. */
	function remove(id: string) {
		stopWorker(id);
		const rt = runtimes.get(id);
		if (rt?.pollTimer) clearTimeout(rt.pollTimer);
		runtimes.delete(id);
		const i = items.findIndex((x) => x.id === id);
		if (i >= 0) items.splice(i, 1);
	}

	// ---------------------------------------------------------------------------------------
	// Unfinished sessions (resume after a closed tab)
	// ---------------------------------------------------------------------------------------

	async function loadUnfinished(): Promise<void> {
		let res: Response;
		try {
			res = await api(fetch, `/api/me/uploads?project=${encodeURIComponent(options.project)}`);
		} catch {
			return;
		}
		if (!res.ok) return;
		const all = (await res.json()) as UploadSummary[];
		await pruneRecords(options.project, new Set(all.map((s) => s.upload_id)));
		const mine = new Set(items.map((i) => i.sessionId).filter(Boolean));
		const purposes = new Set<FilePurpose>(options.unfinishedPurposes ?? [options.purpose]);
		const list: UnfinishedUpload[] = [];
		for (const s of all) {
			if (!purposes.has(s.purpose) || mine.has(s.upload_id)) continue;
			const record = await getRecord(s.upload_id);
			let done = 0;
			try {
				const st = await api(fetch, `/api/uploads/${s.upload_id}`);
				if (st.ok) {
					const status = (await st.json()) as UploadStatus;
					done = sentBytes(status.parts_done, status.size, status.part_bytes);
				}
			} catch {
				done = 0;
			}
			list.push({
				sessionId: s.upload_id,
				name: s.original_name,
				size: s.size,
				percent: s.size > 0 ? Math.floor((done / s.size) * 100) : 0,
				status: s.status,
				purpose: s.purpose,
				versionId: record?.versionId ?? null,
				slotId: record?.slotId ?? null,
				known: !!record
			});
		}
		if (!destroyed) unfinished = list;
	}

	/** Continue an unfinished session with the file the person chose again. */
	async function resumeWith(sessionId: string, file: File): Promise<ResumeResult> {
		let res: Response;
		try {
			res = await api(fetch, `/api/uploads/${sessionId}`);
		} catch {
			return { ok: false, message: NETWORK_ERROR };
		}
		if (!res.ok) {
			const message = await errorText(res);
			await loadUnfinished();
			return { ok: false, message };
		}
		const status = (await res.json()) as UploadStatus;
		const record = await getRecord(sessionId);
		const fingerprint = await fingerprintOf(file);
		if (checkResume(record?.fingerprint ?? null, status, fingerprint) === 'different_file') {
			return {
				ok: false,
				message: `${DIFFERENT_FILE}. Choose ${status.original_name} (${formatBytes(status.size)}) to continue.`
			};
		}
		// P-4: this browser's record says where the file goes, so it is added to its original
		// version and item, whichever uploader resumes it. Without a record (another browser,
		// cleared storage) a review file or master is uploaded and then added by hand.
		const rt = newRuntime(file, record?.versionId ?? null, record?.slotId ?? null);
		rt.targetUnknown = !record && status.purpose !== 'brief';
		if (!record) {
			await putRecord({
				sessionId,
				projectId: status.project_id,
				purpose: status.purpose,
				fileId: status.file_id,
				versionId: null,
				slotId: null,
				fingerprint,
				hashState: null,
				hashedBytes: 0,
				sha256: null,
				createdAt: Date.now()
			});
		}
		const item: UploadItem = {
			id: `${prefix}-${++seq}`,
			name: status.original_name,
			size: status.size,
			lastModified: file.lastModified,
			sent: 0,
			state: 'queued',
			sessionId,
			fileId: status.file_id
		};
		items.push(item);
		const live = items[items.length - 1];
		runtimes.set(live.id, rt);
		unfinished = unfinished.filter((u) => u.sessionId !== sessionId);
		await restart(live, rt, file, status);
		return { ok: true };
	}

	/** Discard an unfinished session (the component confirms first). */
	async function discard(sessionId: string): Promise<MutateResult> {
		const u = unfinished.find((x) => x.sessionId === sessionId);
		const result = await mutator.run(() => sendJson(fetch, 'DELETE', `/api/uploads/${sessionId}`), {
			done: u ? `Upload of ${u.name} cancelled.` : 'Upload cancelled.',
			invalidate: false
		});
		const gone = result.status === 'error' && (result.res?.status === 404 || result.code === 'upload_not_active');
		if (result.status === 'ok' || gone) {
			await deleteRecord(sessionId);
			unfinished = unfinished.filter((x) => x.sessionId !== sessionId);
		}
		return result;
	}

	// ---------------------------------------------------------------------------------------
	// Connection and teardown
	// ---------------------------------------------------------------------------------------

	// F-4: every row with an engine hears about the connection, paused ones included.
	function onOffline() {
		for (const i of items) {
			if (hearsConnection(i.state)) post(i.id, { type: 'offline' });
		}
	}
	function onOnline() {
		for (const i of items) {
			if (hearsConnection(i.state)) post(i.id, { type: 'online' });
		}
	}
	if (typeof window !== 'undefined') {
		window.addEventListener('offline', onOffline);
		window.addEventListener('online', onOnline);
	}

	function destroy() {
		destroyed = true;
		if (announceTimer) clearTimeout(announceTimer);
		if (typeof window !== 'undefined') {
			window.removeEventListener('offline', onOffline);
			window.removeEventListener('online', onOnline);
		}
		for (const id of [...runtimes.keys()]) {
			stopWorker(id);
			const rt = runtimes.get(id);
			if (rt?.pollTimer) clearTimeout(rt.pollTimer);
		}
		runtimes.clear();
	}

	return {
		get items(): UploadItem[] {
			return items;
		},
		get unfinished(): UnfinishedUpload[] {
			return unfinished;
		},
		/** The latest sentence for the polite live region. */
		get announcement(): string {
			return announcement;
		},
		/** Whether leaving the page would interrupt an upload. */
		get busy(): boolean {
			return items.some((i) => isBusy(i.state));
		},
		add,
		pause,
		resume,
		cancel,
		remove,
		resumeWith,
		discard,
		loadUnfinished,
		destroy
	};
}

export type Uploader = ReturnType<typeof createUploader>;
