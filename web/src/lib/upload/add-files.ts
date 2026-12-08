/**
 * The logic of "Add files" (AddFiles.svelte), pure so it can be tested: which item each chosen
 * file becomes, neutral item names, the comments the upload may close, and the words on the
 * button. Clients see item names, never file names, so a name is never taken from a file.
 */
import { MAX_ITEM_NAME } from './plan';

/** Where one chosen file goes: a new item with a name, or an existing item it replaces. */
export type FileTarget = { kind: 'new'; name: string } | { kind: 'replace'; slotId: string; slotName: string };

export interface SlotLike {
	id: string;
	name: string;
}

/** "Item 1", "Item 2", ... continuing after the highest "Item N" the milestone already has. */
export function neutralNames(count: number, taken: readonly string[]): string[] {
	let highest = 0;
	for (const name of taken) {
		const m = /^item (\d+)$/i.exec(name.trim());
		if (m) highest = Math.max(highest, Number(m[1]));
	}
	return Array.from({ length: Math.max(0, count) }, (_, i) => `Item ${highest + 1 + i}`);
}

function stem(fileName: string): string {
	return fileName
		.replace(/\.[^.]+$/, '')
		.toLowerCase()
		.replace(/[^a-z0-9]+/g, ' ')
		.trim();
}

/**
 * The first guess for each file: the item it most likely replaces, else a new neutral item.
 * A guess is only ever shown and editable; the file's own name is used to find the match and is
 * never used as the item's name.
 * - `replace` given (a "Replace file" on one item): the first file replaces it.
 * - One file and one existing item: replaces it (the usual fix).
 * - A file whose name contains an item's name (or the reverse): replaces that item, once each.
 * - Anything else: a new item.
 */
export function defaultTargets(
	files: readonly { name: string }[],
	slots: readonly SlotLike[],
	replace: SlotLike | null = null
): FileTarget[] {
	if (replace) {
		return files.map((_, i) =>
			i === 0 ? { kind: 'replace', slotId: replace.id, slotName: replace.name } : { kind: 'new', name: '' }
		);
	}
	const used = new Set<string>();
	const guesses: (SlotLike | null)[] = files.map((f) => {
		const s = stem(f.name);
		if (!s) return null;
		const hit = slots.find((slot) => {
			const n = stem(slot.name);
			return n.length > 0 && !used.has(slot.id) && (s.includes(n) || n.includes(s));
		});
		if (hit) used.add(hit.id);
		return hit ?? null;
	});
	if (files.length === 1 && slots.length === 1 && !guesses[0]) guesses[0] = slots[0];
	const taken = slots.map((s) => s.name);
	const fresh = neutralNames(guesses.filter((g) => !g).length, taken);
	let next = 0;
	return guesses.map((g) => (g ? { kind: 'replace', slotId: g.id, slotName: g.name } : { kind: 'new', name: fresh[next++] }));
}

/** A new item's name given in the sheet, checked; null when fine. Names must differ in one sheet. */
export function targetProblems(targets: readonly FileTarget[], held: readonly string[] = []): (string | null)[] {
	const seen = new Map<string, number>();
	const heldKeys = new Set(held.map((n) => n.trim().toLowerCase()));
	const replaced = new Map<string, number>();
	targets.forEach((t, i) => {
		if (t.kind === 'new') {
			const key = t.name.trim().toLowerCase();
			if (key && !seen.has(key)) seen.set(key, i);
		} else if (!replaced.has(t.slotId)) replaced.set(t.slotId, i);
	});
	return targets.map((t, i) => {
		if (t.kind === 'replace') {
			return replaced.get(t.slotId) !== i ? 'Two files would replace this item. Choose one.' : null;
		}
		const n = t.name.trim();
		if (!n) return 'Give this item a name.';
		if ([...n].length > MAX_ITEM_NAME) return `Keep the name to ${MAX_ITEM_NAME} characters.`;
		// eslint-disable-next-line no-control-regex
		if (/[\u0000-\u001f\u007f]/.test(n)) return 'Keep the name on one line.';
		const key = n.toLowerCase();
		if (heldKeys.has(key)) return 'This milestone already has an item with this name. Choose it to replace it.';
		if (seen.get(key) !== i) return 'Two files have this name. Give each item its own name.';
		return null;
	});
}

/** One comment the upload could close ("Which comments does this fix?"). */
export interface FixOption {
	id: string;
	/** "#4" or null. */
	number?: number | null;
	body: string;
	/** The artist marked it Done: "made, waiting for the next version". Only these start ticked. */
	done: boolean;
	/** Its extra round has no answer yet: cannot be ticked. */
	waiting?: boolean;
}

/** Only comments marked Done start ticked (critique M2): nothing else is claimed as fixed. */
export function defaultTicks(fixes: readonly FixOption[]): string[] {
	return fixes.filter((f) => f.done && !f.waiting).map((f) => f.id);
}

export function allTickable(fixes: readonly FixOption[]): string[] {
	return fixes.filter((f) => !f.waiting).map((f) => f.id);
}

/** What the draft is called on the button: "Draft 2". */
export function draftName(number: number): string {
	return `Draft ${number}`;
}

/** The button names its result: "Add Draft 2, 1 of 8 fixed". Without comments to close: "Add Draft 2". */
export function addLabel(draft: string, ticked: number, total: number): string {
	return total > 0 ? `Add ${draft}, ${ticked} of ${total} fixed` : `Add ${draft}`;
}

/** The sentence on the card while files are on their way: "Draft 2 is uploading, 34%". */
export function progressSentence(draft: string, files: number, percent: number): string {
	return files > 1 ? `${draft} is uploading, ${files} files, ${percent}%` : `${draft} is uploading, ${percent}%`;
}

type DraftCandidate = { number: number; ever_shared: boolean; released_at?: string | null; share_pending?: unknown; items: readonly unknown[] };

/**
 * Where new files go, from the milestone's review versions: the draft nobody shared, unless its
 * share is waiting to go out (the server refuses files for it, `version_share_pending`); then the
 * next draft, starting with the items of the newest version that has some. `waiting` is the
 * version whose share is waiting, so the sheet can say why the files start a new draft.
 */
export function pickDraft<V extends DraftCandidate>(versions: readonly V[]): { draft: V | null; source: V | null; nextNumber: number; waiting: V | null } {
	const mine = [...versions].sort((a, b) => b.number - a.number);
	const editable = (v: V) => !v.ever_shared && !v.released_at;
	const draft = mine.find((v) => editable(v) && !v.share_pending) ?? null;
	return {
		draft,
		source: draft ? null : (mine.find((v) => v.items.length > 0) ?? null),
		nextNumber: (mine[0]?.number ?? 0) + 1,
		waiting: draft ? null : (mine.find((v) => editable(v) && !!v.share_pending) ?? null)
	};
}

/** The files still on their way: not arrived, and not failed (a failed one says so in its own row). */
export function pendingItems<I extends { state: string }>(items: readonly I[]): I[] {
	return items.filter((i) => !['processing', 'ready', 'failed'].includes(i.state));
}
