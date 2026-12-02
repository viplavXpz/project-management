/** Runs the given saves one after another, in the order they came. A failure does not stop the
 *  ones behind it. Nothing is ever skipped. */
export function createQueue() {
	let tail: Promise<unknown> = Promise.resolve();
	return function enqueue<T>(job: () => Promise<T>): Promise<T> {
		const run = tail.then(job, job);
		tail = run.catch(() => undefined);
		return run;
	};
}
