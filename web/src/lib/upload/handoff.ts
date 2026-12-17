/**
 * Uploads that outlive the "Add files" button they were started from.
 *
 * A page may draw a milestone's AddFiles somewhere else once the milestone has its first version:
 * the versions page lists the milestones with no version together at the end, and a milestone
 * moves up into its own section as soon as its draft exists. Svelte then destroys that AddFiles
 * and makes a new one, and destroying it used to end every upload still on its way (the draft
 * was made, but its files never arrived). Instead, the AddFiles that goes hands what it holds to
 * the one that takes its place (the same key): at once when that one already exists, or when it
 * joins before the next task. Only what nobody takes is dropped (the page itself was left).
 *
 *   const seat = uploadSeats.join(key, (batches) => batches.push(...taken));
 *   onDestroy(() => seat.leave(batches));
 */
export interface Handoff<T> {
	/** Take a seat under `key`; `take` receives whatever a leaving holder of the key hands over. */
	join(key: string, take: (items: T[]) => void): { leave(items: T[]): void };
}

export function createHandoff<T>(drop: (items: T[]) => void, wait: (fn: () => void) => void = (fn) => setTimeout(fn, 0)): Handoff<T> {
	const takers = new Map<string, Set<(items: T[]) => void>>();
	// What was left under a key with nobody there yet, until the next task.
	const left = new Map<string, T[]>();

	return {
		join(key, take) {
			let seats = takers.get(key);
			if (!seats) takers.set(key, (seats = new Set()));
			seats.add(take);
			const waiting = left.get(key);
			if (waiting) {
				left.delete(key);
				take(waiting);
			}
			return {
				leave(items) {
					seats.delete(take);
					if (seats.size === 0 && takers.get(key) === seats) takers.delete(key);
					if (items.length === 0) return;
					const other = takers.get(key)?.values().next().value;
					if (other) {
						other(items);
						return;
					}
					const already = left.get(key);
					if (already) {
						already.push(...items);
						return;
					}
					const kept = [...items];
					left.set(key, kept);
					wait(() => {
						if (left.get(key) !== kept) return;
						left.delete(key);
						drop(kept);
					});
				}
			};
		}
	};
}
