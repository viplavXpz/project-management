/** Moving a list up or down (the buttons that go with dragging, for the keyboard). */

/** `ids` with the one at `index` moved by `delta` places (-1 up, +1 down); unchanged at an end. */
export function move<T>(ids: T[], index: number, delta: -1 | 1): T[] {
	const to = index + delta;
	if (index < 0 || index >= ids.length || to < 0 || to >= ids.length) return ids;
	const out = ids.slice();
	const [item] = out.splice(index, 1);
	out.splice(to, 0, item);
	return out;
}

/** `ids` with the one at `from` dropped at `to`. */
export function moveTo<T>(ids: T[], from: number, to: number): T[] {
	if (from < 0 || from >= ids.length || to < 0 || to >= ids.length || from === to) return ids;
	const out = ids.slice();
	const [item] = out.splice(from, 1);
	out.splice(to, 0, item);
	return out;
}
