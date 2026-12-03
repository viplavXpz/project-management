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
		return () => clearInterval(id);
	});
	return {
		get now() {
			return t + off;
		}
	};
}
