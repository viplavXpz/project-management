/**
 * One listener for many holders: a component mounted in several places (the Ask button in the
 * sidebar's foot, the More sheet and the kit) adds its window shortcut once, however many of it
 * are mounted, and the listener goes with the last one.
 */
const held = new Map<EventTarget, Map<string, Map<EventListener, number>>>();

/** Adds `listener` to `target` for `type` unless it is there already; returns the release. */
export function holdListener(target: EventTarget, type: string, listener: EventListener): () => void {
	const byType = held.get(target) ?? new Map<string, Map<EventListener, number>>();
	held.set(target, byType);
	const counts = byType.get(type) ?? new Map<EventListener, number>();
	byType.set(type, counts);
	const n = counts.get(listener) ?? 0;
	if (n === 0) target.addEventListener(type, listener);
	counts.set(listener, n + 1);
	let released = false;
	return () => {
		if (released) return;
		released = true;
		const left = (counts.get(listener) ?? 1) - 1;
		if (left > 0) {
			counts.set(listener, left);
			return;
		}
		counts.delete(listener);
		target.removeEventListener(type, listener);
	};
}
