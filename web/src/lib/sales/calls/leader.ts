/**
 * One browser tab per rep is the phone (design §8.1; the old CRM's decision D-003): the tab that
 * holds the Web Lock registers the softphone, the others wait in line and take over when it
 * closes. No runes, so it runs under the unit tests.
 */

/** The part of `navigator.locks` used here. */
export interface LockManagerLike {
	request(name: string, cb: (lock: unknown) => Promise<void> | void): Promise<unknown>;
}

export interface Leadership {
	/** Leave the line (or give the phone up). */
	release(): void;
}

/**
 * Wait to be the phone. `onChange(true)` when this tab holds the lock, `false` before and after.
 * Without Web Locks (an old browser) the tab is the phone at once.
 */
export function electLeader(
	locks: LockManagerLike | undefined,
	name: string,
	onChange: (leader: boolean) => void
): Leadership {
	if (!locks) {
		onChange(true);
		return { release: () => onChange(false) };
	}
	let stopped = false;
	let free: () => void = () => {};
	const held = new Promise<void>((resolve) => {
		free = resolve;
	});
	onChange(false);
	locks
		.request(name, async () => {
			if (stopped) return;
			onChange(true);
			await held;
			onChange(false);
		})
		.catch(() => onChange(false));
	return {
		release() {
			stopped = true;
			free();
		}
	};
}
