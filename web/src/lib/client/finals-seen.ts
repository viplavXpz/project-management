/**
 * Which final files this person already started to download on this device, and on which day.
 * Only a convenience: the final files card folds to one line and the home row goes. It says
 * "started", because the page cannot know that the file arrived. Storage may be missing.
 */
export interface SmallStore {
	getItem(key: string): string | null;
	setItem(key: string, value: string): void;
}

const PREFIX = 'xp:finals:';

function store(): SmallStore | null {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

/** File id to the day (`YYYY-MM-DD`) its download was started. */
export function startedFinals(user: string, project: string, s: SmallStore | null = store()): Record<string, string> {
	try {
		const raw: unknown = JSON.parse(s?.getItem(`${PREFIX}${user}:${project}`) ?? '{}');
		if (typeof raw !== 'object' || raw === null) return {};
		return Object.fromEntries(Object.entries(raw).filter(([, v]) => typeof v === 'string')) as Record<string, string>;
	} catch {
		return {};
	}
}

export function finalStarted(user: string, project: string, file: string, day: string, s: SmallStore | null = store()): void {
	try {
		s?.setItem(`${PREFIX}${user}:${project}`, JSON.stringify({ ...startedFinals(user, project, s), [file]: day }));
	} catch {
		// Full or blocked: the card stays open, which is the safe side.
	}
}

/** The release (its day) whose files were all started, so the home need not ask again. */
export function releaseSeen(user: string, project: string, releasedOn: string, s: SmallStore | null = store()): boolean {
	return startedFinals(user, project, s)[`all:${releasedOn}`] !== undefined;
}
