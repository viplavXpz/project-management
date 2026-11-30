/**
 * What this browser remembers about unfinished uploads (IndexedDB), so an upload can carry on
 * after a closed tab: the file's fingerprint (to refuse a different file), the saved SHA-256
 * state, and where the file goes once it is uploaded (the version and slot).
 *
 * Every call is best-effort: in a private window or with storage blocked it does nothing and
 * returns nothing, and the upload still works (it just cannot resume the hash, and resuming
 * checks only the name and size the server knows).
 */
import { sha256 } from 'hash-wasm';
import type { FilePurpose } from '$lib/media/types';
import { HEAD_BYTES, type Fingerprint } from './plan';

export interface UploadRecord {
	sessionId: string;
	projectId: string;
	purpose: FilePurpose;
	fileId: string;
	versionId: string | null;
	slotId: string | null;
	fingerprint: Fingerprint;
	hashState: Uint8Array | null;
	hashedBytes: number;
	/** The whole file's SHA-256 once known (hex). */
	sha256: string | null;
	createdAt: number;
}

const DB_NAME = 'xperienz-uploads';
const STORE = 'sessions';

let opening: Promise<IDBDatabase | null> | null = null;

function open(): Promise<IDBDatabase | null> {
	if (opening) return opening;
	opening = new Promise((resolve) => {
		try {
			if (typeof indexedDB === 'undefined') return resolve(null);
			const req = indexedDB.open(DB_NAME, 1);
			req.onupgradeneeded = () => {
				if (!req.result.objectStoreNames.contains(STORE)) {
					req.result.createObjectStore(STORE, { keyPath: 'sessionId' });
				}
			};
			req.onsuccess = () => resolve(req.result);
			req.onerror = () => resolve(null);
			req.onblocked = () => resolve(null);
		} catch {
			resolve(null);
		}
	});
	return opening;
}

async function run<T>(mode: IDBTransactionMode, fn: (store: IDBObjectStore) => IDBRequest<T>): Promise<T | null> {
	const db = await open();
	if (!db) return null;
	return new Promise((resolve) => {
		try {
			const tx = db.transaction(STORE, mode);
			const req = fn(tx.objectStore(STORE));
			req.onsuccess = () => resolve(req.result ?? null);
			req.onerror = () => resolve(null);
			tx.onabort = () => resolve(null);
		} catch {
			resolve(null);
		}
	});
}

export async function getRecord(sessionId: string): Promise<UploadRecord | null> {
	return (await run<UploadRecord>('readonly', (s) => s.get(sessionId) as IDBRequest<UploadRecord>)) ?? null;
}

export async function putRecord(record: UploadRecord): Promise<void> {
	await run('readwrite', (s) => s.put(record));
}

/** Merge `patch` into the saved record (nothing happens when there is none). */
export async function updateRecord(sessionId: string, patch: Partial<Omit<UploadRecord, 'sessionId'>>): Promise<void> {
	const current = await getRecord(sessionId);
	if (current) await putRecord({ ...current, ...patch });
}

export async function deleteRecord(sessionId: string): Promise<void> {
	await run('readwrite', (s) => s.delete(sessionId));
}

/** Drop this project's records of sessions the server no longer lists as unfinished. */
export async function pruneRecords(projectId: string, keep: Set<string>): Promise<void> {
	const all = (await run<UploadRecord[]>('readonly', (s) => s.getAll() as IDBRequest<UploadRecord[]>)) ?? [];
	for (const r of all) {
		if (r.projectId === projectId && !keep.has(r.sessionId)) await deleteRecord(r.sessionId);
	}
}

/** The fingerprint of a chosen file: name, size, date and the SHA-256 of its first MiB. */
export async function fingerprintOf(file: File): Promise<Fingerprint> {
	let headSha256 = '';
	try {
		headSha256 = await sha256(new Uint8Array(await file.slice(0, HEAD_BYTES).arrayBuffer()));
	} catch {
		// No WASM: the name, size and date still have to match, and the server re-hashes anyway.
		headSha256 = '';
	}
	return { name: file.name, size: file.size, lastModified: file.lastModified, headSha256 };
}
