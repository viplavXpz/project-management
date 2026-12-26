/**
 * Reminders.svelte reads Today once for a burst of `sales_today` hints, half a second after the
 * last one (round 4, perf #6; round 5, 8.13 / tc #18). The suite runs in Node with no DOM, and the
 * component draws nothing, so it is compiled here for the browser and its script run inside an
 * effect root: the same effect, timers and hint listener the app runs. (Not `Reminders.test.ts`:
 * `reminders.test.ts` is there already, and Windows does not tell the two names apart.)
 */
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { compile } from 'svelte/compiler';

/** The parts of Svelte's browser runtime used here (it ships no types of its own). */
interface Runtime {
	effect_root: (fn: () => void) => () => void;
	flush: () => void;
}
/** Through the test's module loader, so it is the very runtime the compiled component imports. */
const RUNTIME = 'svelte/internal/client';

// The browser runtime reads these few DOM classes when it loads; nothing here is drawn.
vi.hoisted(() => {
	const g = globalThis as Record<string, unknown>;
	class Node {
		get firstChild() {
			return null;
		}
		get nextSibling() {
			return null;
		}
	}
	g.Node ??= Node;
	g.Element ??= class extends Node {};
	g.Text ??= class extends Node {};
	g.window ??= globalThis;
	g.document ??= {};
});

vi.mock('$app/env', () => ({ browser: true, dev: false, building: false, version: 't' }));

const hints: (() => void)[] = [];
vi.mock('$lib/live/connection.svelte', () => ({
	onLive: (_topics: string[], fn: () => void) => {
		hints.push(fn);
		return () => hints.splice(hints.indexOf(fn), 1);
	}
}));

const reads = vi.fn(async (_path: string) => new Response(JSON.stringify({ sections: [], done_today: [] }), { status: 200 }));
vi.mock('$lib/api/client', () => ({ api: (_fetch: unknown, path: string) => reads(path) }));

const here = fileURLToPath(new URL('.', import.meta.url));
let dir = '';

/** The component compiled for the browser, its relative imports made absolute (`$lib` stays). */
async function component(): Promise<(anchor: unknown, props: Record<string, unknown>) => void> {
	const source = readFileSync(join(here, 'Reminders.svelte'), 'utf8');
	const { js } = compile(source, { generate: 'client', filename: 'Reminders.svelte', dev: false });
	const code = js.code.replace(/from '\.\.?\/([^']+)'/g, (_m, rel: string, offset: number, all: string) => {
		const up = all.slice(offset).startsWith("from '../");
		return `from '$lib/sales/${up ? '' : 'day/'}${rel}'`;
	});
	dir = mkdtempSync(join(tmpdir(), 'reminders-'));
	const file = join(dir, 'Reminders.client.js');
	writeFileSync(file, code);
	return (await import(/* @vite-ignore */ pathToFileURL(file).href)).default;
}

describe('Reminders: a burst of hints reads Today once', () => {
	beforeEach(() => {
		vi.useFakeTimers();
		reads.mockClear();
		hints.length = 0;
	});
	afterEach(() => {
		vi.useRealTimers();
		if (dir) rmSync(dir, { recursive: true, force: true });
	});

	it('five sales_today hints within 100 ms give one Today fetch, 500 ms after the last', async () => {
		const Reminders = await component();
		const client = (await import(/* @vite-ignore */ RUNTIME)) as Runtime;
		const stop = client.effect_root(() => Reminders(null, {}));
		client.flush();
		// The area opening reads Today once and listens for hints.
		expect(reads).toHaveBeenCalledTimes(1);
		expect(hints).toHaveLength(1);

		for (let i = 0; i < 5; i++) {
			hints[0]();
			await vi.advanceTimersByTimeAsync(20);
		}
		// 100 ms after the first hint, 20 ms after the last: nothing read yet.
		expect(reads).toHaveBeenCalledTimes(1);
		await vi.advanceTimersByTimeAsync(479);
		expect(reads).toHaveBeenCalledTimes(1);
		await vi.advanceTimersByTimeAsync(1);
		expect(reads).toHaveBeenCalledTimes(2);
		expect(reads).toHaveBeenLastCalledWith('/api/sales/today');
		// And no more after that.
		await vi.advanceTimersByTimeAsync(5_000);
		expect(reads).toHaveBeenCalledTimes(2);

		stop();
		expect(hints).toHaveLength(0);
	});
});
