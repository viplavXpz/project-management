/**
 * A clock for the countdown of a share that waits: the browser's, corrected by what the server's `Date`
 * header says, and read again every ten seconds. The countdown itself comes from the server's `due_at`,
 * so it is the same after a reload.
 */
import { api } from '$lib/api/client';

let offset: Promise<number> | null = null;
export function serverOffset(): Promise<number> {
	offset ??= api(fetch, '/api/me')
		.then((r) => {
			const d = r.headers.get('date');
			// Only the header is wanted: let go of the body, or the browser keeps this request open
			// (a page that asks for it, as the project page now does, never reaches "network idle").
			void r.body?.cancel().catch(() => {});
			return d ? Date.parse(d) - Date.now() : 0;
		})
		.catch(() => 0);
	return offset;
}

export function shareClock() {
	let off = $state(0);
	let t = $state(Date.now());
	$effect(() => {
		void serverOffset().then((o) => (off = o));
		const id = setInterval(() => (t = Date.now()), 10_000);
		// A tab that was asleep reads the clock again the moment it is back.
		const back = () => {
			if (document.visibilityState === 'visible') t = Date.now();
		};
		document.addEventListener('visibilitychange', back);
		return () => {
			clearInterval(id);
			document.removeEventListener('visibilitychange', back);
		};
	});
	return {
		get now() {
			// `t` only makes readers look again every ten seconds; the time itself is read fresh.
			void t;
			return Date.now() + off;
		}
	};
}
