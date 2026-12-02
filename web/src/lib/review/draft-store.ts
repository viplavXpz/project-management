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

/** What one person did on one version that the server does not keep: which items they opened, which
 *  changes they looked at or found fine without, what they still want, which items they ticked. */
export interface RoomMemory {
	opened: string[];
	looked: string[];
	fine: string[];
	/** A new comment's id, and the change not made yet it asks for again. */
	wanted: Record<string, string>;
	approve: string[];
}

const roomKey = (userId: string, versionId: string) => `${PREFIX}room:${userId}:${versionId}`;

export function readRoom(userId: string, versionId: string, store: Store | null = defaultStore()): RoomMemory {
	const empty: RoomMemory = { opened: [], looked: [], fine: [], wanted: {}, approve: [] };
	try {
		const raw = store?.getItem(roomKey(userId, versionId));
		return raw ? { ...empty, ...(JSON.parse(raw) as Partial<RoomMemory>) } : empty;
	} catch {
		return empty;
	}
}

export function keepRoom(userId: string, versionId: string, m: RoomMemory, store: Store | null = defaultStore()): void {
	try {
		store?.setItem(roomKey(userId, versionId), JSON.stringify(m));
	} catch {
		// Storage full or blocked: it lasts as long as the page.
	}
}

// Which items were opened is kept on the device, per person: signing in again or a new tab must not
// say "You have not opened" about them. It holds item ids only, so signing out leaves it.
const openedKey = (userId: string, versionId: string) => `xp:opened:${userId}:${versionId}`;

function deviceStore(): Store | null {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

export function readOpened(userId: string, versionId: string, store: Store | null = deviceStore()): string[] {
	try {
		const ids: unknown = JSON.parse(store?.getItem(openedKey(userId, versionId)) ?? '[]');
		return Array.isArray(ids) ? ids.filter((x): x is string => typeof x === 'string') : [];
	} catch {
		return [];
	}
}

export function keepOpened(userId: string, versionId: string, ids: string[], store: Store | null = deviceStore()): void {
	try {
		if (ids.length > 0) store?.setItem(openedKey(userId, versionId), JSON.stringify(ids));
	} catch {
		// Storage full or blocked: the tab still knows.
	}
}

/** Opened: shown here before, or it has a comment of one's own (S4). */
export function openedItems(shown: string[], comments: { item_id: string; mine: boolean }[]): Set<string> {
	return new Set([...shown, ...comments.filter((c) => c.mine).map((c) => c.item_id)]);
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
