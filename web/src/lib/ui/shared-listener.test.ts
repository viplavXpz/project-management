import { describe, expect, it } from 'vitest';
import { holdListener } from './shared-listener';

describe('a listener held by several components', () => {
	it('runs once per event however many hold it, and goes with the last', () => {
		const target = new EventTarget();
		let calls = 0;
		const listener = () => void calls++;
		const a = holdListener(target, 'keydown', listener);
		const b = holdListener(target, 'keydown', listener);
		target.dispatchEvent(new Event('keydown'));
		expect(calls).toBe(1);
		a();
		a();
		target.dispatchEvent(new Event('keydown'));
		expect(calls).toBe(2);
		b();
		target.dispatchEvent(new Event('keydown'));
		expect(calls).toBe(2);
		// Held again after all let go: back on.
		const c = holdListener(target, 'keydown', listener);
		target.dispatchEvent(new Event('keydown'));
		expect(calls).toBe(3);
		c();
	});
});
