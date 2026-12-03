/**
 * What the checker's box holds, kept outside the page: when the room itself stops answering (a guest's
 * access ends with the request) the error page still has the words. Plain module state, read once.
 */
import type { QcWatch } from './qc-rules';

export let qcWatch: QcWatch | null = null;
export const watchQc = (w: QcWatch | null) => (qcWatch = w);
/** Clears it later, unless a newer watch replaced it: the error page of a dead room reads it first. */
export function forgetQcSoon(w: QcWatch | null, ms = 3000): void {
	setTimeout(() => {
		if (qcWatch === w) qcWatch = null;
	}, ms);
}
