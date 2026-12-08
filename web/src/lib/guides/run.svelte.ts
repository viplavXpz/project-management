/**
 * The walk-through runner: which walk-through is on screen, and starting one by id (from the Help
 * lists or the helper's chat). A seam for now (Task 0): lane 1 makes `start` show the overlay.
 *
 * No runes here yet: the unit tests run in plain Node without the Svelte compiler (see
 * `vitest.config.ts`), so whoever adds `$state` must make the tests compile it too.
 */
import { GUIDES } from './catalogue';
import type { GuideDef } from './types';

let active: string | null = null;

export const guides: { start(id: string): boolean; readonly active: string | null; list(): GuideDef[] } = {
	/** Start the walk-through `id`; false (and nothing starts) for an unknown id. */
	start(id: string): boolean {
		const guide = GUIDES.find((g) => g.id === id);
		if (!guide) return false;
		active = guide.id;
		return true;
	},
	/** The id of the walk-through on screen, if any. */
	get active() {
		return active;
	},
	/** Every walk-through. */
	list(): GuideDef[] {
		return GUIDES;
	}
};
