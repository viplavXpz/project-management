/** The words and the lifetime of the toasts a schedule change raises (Plan 5 fix round). */
import type { Warning } from './change';

/** "Moved Lighting and its 4 tasks" when tasks went with it (`shifted_tasks`), else "Saved". */
export function savedSentence(name: string, shiftedTasks: number | undefined): string {
	const n = shiftedTasks ?? 0;
	return n > 0 ? `Moved ${name} and its ${n} ${n === 1 ? 'task' : 'tasks'}` : 'Saved';
}

/** Warnings that name people stay until dismissed, so the names can be read and acted on. */
export function staysUntilDismissed(w: Warning): boolean {
	return w.type === 'double_booked' || w.type === 'past_access_end';
}
