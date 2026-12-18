/**
 * The page-data reloads that live hints start (LiveInvalidator), so a save can wait for them.
 *
 * SvelteKit drops the result of a reload that a later one overtakes: the first `invalidateAll()`
 * then resolves while the old data is still on the page. A save's own reload overtaken by a live
 * hint's (the save's own change comes back as a hint a moment later) would let the caller go on
 * with stale data: "Edit the plan" (gone since 18 Dec) pressed as "Client said…" closed opened the plan table without
 * the dates the client had just agreed. `mutator.run` waits for these after its own reload.
 *
 * Kept free of `$app/*` so it runs in the unit tests.
 */

const running = new Set<Promise<unknown>>();

/** Remember a reload until it settles; returns it unchanged. */
export function trackReload<T>(reload: Promise<T>): Promise<T> {
	running.add(reload);
	const done = () => void running.delete(reload);
	reload.then(done, done);
	return reload;
}

/** Resolves once no tracked reload runs (also those started while waiting). Never rejects. */
export async function reloadsSettled(): Promise<void> {
	while (running.size > 0) await Promise.allSettled([...running]);
}
