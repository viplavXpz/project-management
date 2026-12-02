/**
 * Unsent composer text survives a sign-in (CLIENT-6): it is kept in the tab's session storage,
 * per version, while it is typed, and read back when the page opens again after signing in. A
 * saved or discarded comment clears it. Storage can be missing or full (private windows): then
 * nothing is kept and nothing breaks.
 */

interface Store {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
	removeItem(key: string): void;
}

const key = (versionId: string) => `xp:composer-draft:${versionId}`;

function defaultStore(): Store | null {
	try {
		return typeof sessionStorage === 'undefined' ? null : sessionStorage;
	} catch {
		return null;
	}
}

/** The unsent text kept for this version, or ''. */
export function readDraft(versionId: string, store: Store | null = defaultStore()): string {
	try {
		return store?.getItem(key(versionId)) ?? '';
	} catch {
		return '';
	}
}

/** Keep the text (an empty or blank text forgets it). */
export function keepDraft(versionId: string, text: string, store: Store | null = defaultStore()): void {
	try {
		if (text.trim() === '') store?.removeItem(key(versionId));
		else store?.setItem(key(versionId), text);
	} catch {
		// Storage full or blocked: the text stays only in the page.
	}
}
