/**
 * What you may do with a history entry (CRM feedback, 14 Dec): your own note can be edited and
 * deleted; your outcome's note can be edited; your latest outcome can be changed, and deleted
 * unless the browser phone made the call (it really rang). Pure, so it runs in the unit tests.
 */
import type { TimelineItem } from './types';

export interface EntryActions {
	/** Edit the words (a note, or an outcome's note). */
	editText: boolean;
	/** Change the outcome (status, Answered or No answer). */
	change: boolean;
	delete: boolean;
}

const NONE: EntryActions = { editText: false, change: false, delete: false };

export function entryActions(i: TimelineItem): EntryActions {
	if (!i.mine) return NONE;
	if (i.kind === 'note') return { editText: true, change: false, delete: true };
	if (i.kind === 'call') {
		const browser = i.data?.source === 'browser';
		return { editText: true, change: !!i.can_undo, delete: !!i.can_undo && !browser };
	}
	if (i.kind === 'status') return { editText: false, change: !!i.can_undo, delete: !!i.can_undo };
	return NONE;
}

/** The words an edit starts from: a note's text, an outcome's note. */
export function editableText(i: TimelineItem): string {
	if (i.kind === 'note') return i.summary;
	return typeof i.data?.remark === 'string' ? i.data.remark : '';
}

/** The question before a delete. */
export function deleteQuestion(i: TimelineItem): string {
	return i.kind === 'note' ? 'Delete this note?' : 'Delete this outcome? The lead goes back to how it was before it.';
}
