/**
 * One Save behaviour on every settings page (ruling 11): grey with "Nothing has changed" until
 * something has, then orange with the way it stands, then "Saved". Pure, so it is unit-tested; the
 * pages put its words beside their Save button in the shared foot (`SettingsFoot`).
 */

export type SaveStage = 'clean' | 'dirty' | 'saving' | 'saved';

/** Where the page stands. `justSaved` holds from a successful save until the next change. */
export function saveStage(opts: { dirty: boolean; busy: boolean; justSaved: boolean }): SaveStage {
	if (opts.busy) return 'saving';
	if (opts.dirty) return 'dirty';
	return opts.justSaved ? 'saved' : 'clean';
}

/** The words beside the button. `changes` says how many things changed, when the page knows. */
export function saveNote(stage: SaveStage, changes?: number): string {
	switch (stage) {
		case 'saving':
			return 'Saving';
		case 'saved':
			return 'Saved';
		case 'dirty':
			return changes && changes > 0 ? `${changes} ${changes === 1 ? 'change' : 'changes'} not saved yet` : 'You have changes not saved yet';
		default:
			return 'Nothing has changed';
	}
}

/** Whether the Save button is greyed (and does nothing): nothing to save, or saving. */
export const saveGrey = (stage: SaveStage): boolean => stage === 'clean' || stage === 'saving' || stage === 'saved';
