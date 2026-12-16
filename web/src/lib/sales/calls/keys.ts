/**
 * The keys of a calling day (screen review 07, ruling 2): Alt+C calls, Alt+H hangs up, Alt+O opens
 * "Log an outcome". Always with Alt, never a bare letter, so typing in a note or a remark is never
 * read as a command. Read from `e.code` (the key's place), because Option+C on a Mac types a
 * different letter. Pure, so the unit tests run it.
 *
 * Clashes checked: Ctrl+K (Find) and Ctrl+Z (undo a toast) use Ctrl, not Alt; the outcome form's own
 * keys (1 to 6, T, L, Enter, Ctrl+Enter) are bare or Ctrl, so none shares a chord with these; the
 * table keys ignore Alt (`keys.ts` of the table). A browser that opens a menu on Alt+letter
 * (Firefox on Windows) is stopped by the page calling `preventDefault` on the keydown.
 */
export type CallKey = 'call' | 'hangup' | 'outcome';

interface KeyLike {
	code: string;
	altKey: boolean;
	ctrlKey: boolean;
	metaKey: boolean;
	shiftKey: boolean;
	repeat?: boolean;
}

const BY_CODE: Record<string, CallKey> = { KeyC: 'call', KeyH: 'hangup', KeyO: 'outcome' };

/** The call key a keydown is, or null. Held keys (auto-repeat) never count: one press, one call. */
export function callKey(e: KeyLike): CallKey | null {
	if (!e.altKey || e.ctrlKey || e.metaKey || e.shiftKey || e.repeat) return null;
	return BY_CODE[e.code] ?? null;
}

/** What is shown beside each button. */
export const CALL_KEY_TEXT: Record<CallKey, string> = { call: 'Alt+C', hangup: 'Alt+H', outcome: 'Alt+O' };

/** The line that lists them with the other keys. */
/** Ctrl+Enter only: plain Enter saves only in some cases, so it is not promised (review 8.9). */
export const KEYS_LINE = 'Keys: Alt+C call · Alt+H hang up · Alt+O log an outcome · 1 to 6 choose what happened · Ctrl+Enter save';
