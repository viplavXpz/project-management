/** What the message box does (design §8.4): which control shows, what a key does, when Send is on. */
import type { SendBlock, WindowState } from './types';

export type ComposerMode =
	/** Free text inside the 24 hours. */
	| 'text'
	/** Outside it: only the template picker. */
	| 'template'
	/** Nothing can be sent (opted out, do not contact, no number). */
	| 'blocked';

export function composerMode(t: { window: WindowState; can_send: boolean }): ComposerMode {
	if (!t.can_send) return 'blocked';
	return t.window.state === 'open' ? 'text' : 'template';
}

/** Enter sends, Shift+Enter is a new line; Enter while composing (an input method) does neither. */
export function keyAction(e: { key: string; shiftKey: boolean; isComposing?: boolean }): 'send' | 'newline' | 'none' {
	if (e.key !== 'Enter' || e.isComposing) return 'none';
	return e.shiftKey ? 'newline' : 'send';
}

/** Send is on when there is something to send and nothing is in flight. */
export function canSubmit(text: string, sending: boolean, mode: ComposerMode): boolean {
	return mode === 'text' && !sending && text.trim().length > 0;
}

const BLOCK_TEXT: Record<SendBlock, string> = {
	do_not_contact: 'This person asked not to be contacted.',
	opted_out: 'This person replied STOP. No more WhatsApp messages.',
	no_main_number: 'There is no main number to write to.'
};

/** Why the box is off, in plain words. */
export function blockText(block: SendBlock | null): string {
	return block ? BLOCK_TEXT[block] : 'WhatsApp is not available for this person.';
}

/** The sentence for a refused send (`409` code). */
export function refusalText(code: string | undefined, message?: string): string {
	switch (code) {
		case 'template_required':
			return 'The 24 hours are over. Send a template instead.';
		case 'opted_out':
		case 'do_not_contact':
		case 'no_main_number':
			return blockText(code);
		case 'claim_first':
			return 'Claim this person first.';
		case 'provider_refused':
			return message ?? 'WhatsApp did not accept the message.';
		default:
			return message ?? 'We could not send that. Try again.';
	}
}

/**
 * One template's Send button (owner, 17 Dec): "Sending…" and not pressable only on a template
 * being sent (`sending`: the names held or on their way); the others stay ready.
 */
export function templateButton(name: string, sending: readonly string[]): { label: 'Send' | 'Sending…'; disabled: boolean } {
	const busy = sending.includes(name);
	return { label: busy ? 'Sending…' : 'Send', disabled: busy };
}

/**
 * Sends one after another, in the order asked: with every other template still pressable while
 * one goes (owner, 17 Dec), a second send waits for the first instead of being dropped.
 */
export function sendQueue(): <T>(send: () => Promise<T>) => Promise<T> {
	let last: Promise<unknown> = Promise.resolve();
	return <T>(send: () => Promise<T>) => {
		const p = last.then(send, send);
		last = p.catch(() => undefined);
		return p;
	};
}
