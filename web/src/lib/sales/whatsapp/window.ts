/** Reading the 24-hour window and the delivery ticks of a message (design §8.4). */
import type { WaMessage, WindowState } from './types';

/** "3 h 12 min", "45 min", "2 h". */
export function minutesText(minutes: number): string {
	const m = Math.max(0, Math.floor(minutes));
	const h = Math.floor(m / 60);
	const rest = m % 60;
	if (h === 0) return `${rest} min`;
	return rest === 0 ? `${h} h` : `${h} h ${rest} min`;
}

/** The line above the box. */
export function windowLine(w: WindowState, started = false): string {
	if (w.state === 'open') return `You can write freely for ${minutesText(w.minutes_left)}`;
	// Once there is a conversation, "to start" is wrong (review 6.3).
	return started ? 'Only a template can be sent until they write back' : 'Send a template to start';
}

/** What a message's ticks show: one tick sent, two delivered, two blue read; a cross for failed. */
export function ticks(m: Pick<WaMessage, 'direction' | 'status'>): { glyph: string; label: string; read: boolean } | null {
	if (m.direction !== 'out') return null;
	switch (m.status) {
		case 'queued':
			return { glyph: '…', label: 'Sending', read: false };
		case 'sent':
			return { glyph: '✓', label: 'Sent', read: false };
		case 'delivered':
			return { glyph: '✓✓', label: 'Delivered', read: false };
		case 'read':
			return { glyph: '✓✓', label: 'Read', read: true };
		case 'failed':
			return { glyph: '!', label: 'Not sent', read: false };
	}
}

/** The thread newest at the bottom (the API gives newest first). */
export function oldestFirst<T>(newestFirst: T[]): T[] {
	return [...newestFirst].reverse();
}

/** The newest incoming message time in a thread (what the rep has seen), for Send and Done. */
export function newestSeen(messages: Pick<WaMessage, 'direction' | 'at'>[]): string | null {
	let best: string | null = null;
	for (const m of messages) {
		if (m.direction === 'in' && (best === null || Date.parse(m.at) > Date.parse(best))) best = m.at;
	}
	return best;
}
