/**
 * Which known names to offer under a text field as the person types: those that contain what was
 * typed (case and outer spaces ignored), the ones that start with it first. Everything when
 * nothing is typed. A name typed out in full is still listed, so the person sees it is known.
 */
export function suggestions(options: string[], typed: string, limit = 8): string[] {
	const q = typed.trim().toLowerCase();
	if (!q) return options.slice(0, limit);
	const starts: string[] = [];
	const holds: string[] = [];
	for (const o of options) {
		const at = o.toLowerCase().indexOf(q);
		if (at === 0) starts.push(o);
		else if (at > 0) holds.push(o);
	}
	return [...starts, ...holds].slice(0, limit);
}

/** The next highlighted row for an arrow key: wraps, and starts from the end going up. */
export function step(active: number, by: 1 | -1, count: number): number {
	if (count === 0) return -1;
	if (active < 0) return by === 1 ? 0 : count - 1;
	return (active + by + count) % count;
}
