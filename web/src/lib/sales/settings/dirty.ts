/** "What changed" for a settings page that holds several forms under one Save. Pure. */
export const snapshot = (values: unknown): string => JSON.stringify(values);

/** Whether `values` differ from the snapshot taken at load or last save (false before load). */
export const isDirty = (values: unknown, baseline: string | null): boolean => baseline !== null && snapshot(values) !== baseline;

export interface SavePart {
	name: string;
	dirty: () => boolean;
	/** Saves the form and shows its own errors; true when saved. */
	save: () => Promise<boolean>;
}

/** Saves each changed form (one request each, in order, none skipped after a failure). */
export async function saveChanged(parts: SavePart[]): Promise<{ saved: string[]; failed: string[] }> {
	const saved: string[] = [];
	const failed: string[] = [];
	for (const p of parts) {
		if (!p.dirty()) continue;
		(await p.save() ? saved : failed).push(p.name);
	}
	return { saved, failed };
}

/** The words under a Save that has nothing to do; empty when something changed. */
export function nothingToSave(parts: Pick<SavePart, 'dirty'>[]): string {
	return parts.some((p) => p.dirty()) ? '' : 'Nothing has changed.';
}
