/**
 * Unsent composer text survives a sign-in (CLIENT-6): it is kept in the tab's session storage,
 * per person and version (XSEC-11: never another person's on a shared tab), while it is typed, and read back when the page opens again after signing in. A
 * saved or discarded comment clears it, and signing out clears them all. Storage can be missing or full (private windows): then
 * nothing is kept and nothing breaks.
 */

interface Store {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
	removeItem(key: string): void;
	key(index: number): string | null;
	readonly length: number;
}

const PREFIX = 'xp:composer-draft:';
const key = (userId: string, versionId: string) => `${PREFIX}${userId}:${versionId}`;

function defaultStore(): Store | null {
	try {
		return typeof sessionStorage === 'undefined' ? null : sessionStorage;
	} catch {
		return null;
	}
}

/** The unsent text this person left on this version, or ''. */
export function readDraft(userId: string, versionId: string, store: Store | null = defaultStore()): string {
	try {
		return store?.getItem(key(userId, versionId)) ?? '';
	} catch {
		return '';
	}
}

/** Keep the text (an empty or blank text forgets it). */
export function keepDraft(
	userId: string,
	versionId: string,
	text: string,
	store: Store | null = defaultStore()
): void {
	try {
		if (text.trim() === '') store?.removeItem(key(userId, versionId));
		else store?.setItem(key(userId, versionId), text);
	} catch {
		// Storage full or blocked: the text stays only in the page.
	}
}

/** Forget every kept text of this tab (signing out). */
export function clearDrafts(store: Store | null = defaultStore()): void {
	try {
		if (!store) return;
		const keys = Array.from({ length: store.length }, (_, i) => store.key(i));
		for (const k of keys) if (k?.startsWith(PREFIX)) store.removeItem(k);
	} catch {
		// Storage blocked: there is nothing kept in it either.
	}
}
