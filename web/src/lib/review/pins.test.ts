import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { Object3D } from 'three';
import { describe, expect, it } from 'vitest';
import {
	findNode,
	makePin,
	meshPath,
	precisePick,
	resolvePinPosition,
	validatePin,
	type PickResult
} from './pins';

const fixture = JSON.parse(
	readFileSync(
		fileURLToPath(new URL('../../../../crates/domain/tests/fixtures/anchor_cases.json', import.meta.url)),
		'utf8'
	)
) as {
	pin: Record<string, unknown> & { rendition: string };
	cases: { name: string; file: string; anchor: Record<string, unknown>; expect: string }[];
};

function named(name: string, parent?: Object3D): Object3D {
	const o = new Object3D();
	o.name = name;
	parent?.add(o);
	return o;
}

describe('mesh paths', () => {
	it('mesh_path_is_stable_for_duplicate_names', () => {
		const root = new Object3D();
		const bottle = named('Bottle', root);
		const capA = named('Cap', bottle);
		const capB = named('Cap', bottle);
		const label = named('Label', bottle);
		const unnamed = named('', bottle);
		const paths = [capA, capB, label, unnamed].map((n) => meshPath(n, root));
		// Duplicates get an index, a unique name does not, and every path is unique.
		expect(paths[0]).toBe('Bottle/Cap[0]');
		expect(paths[1]).toBe('Bottle/Cap[1]');
		expect(paths[2]).toBe('Bottle/Label');
		expect(new Set(paths).size).toBe(paths.length);
		// Stable: the same node, the same path, whatever else is added elsewhere.
		named('Cap', named('Other', root));
		expect(meshPath(capB, root)).toBe('Bottle/Cap[1]');
		// And it finds its node again.
		for (const n of [capA, capB, label, unnamed]) expect(findNode(root, meshPath(n, root))).toBe(n);
		expect(findNode(root, 'Bottle/Missing')).toBeNull();
		// A slash inside a name cannot forge a path.
		const odd = named('a/b', root);
		expect(meshPath(odd, root)).not.toContain('a/b');
		expect(findNode(root, meshPath(odd, root))).toBe(odd);
	});

	it('names with [ ] or # cannot forge an index or an unnamed step (gate C-10)', () => {
		const root = new Object3D();
		// "Cap[1]" as a name next to two real "Cap" siblings, "#0" next to an unnamed node.
		const capA = named('Cap', root);
		const capB = named('Cap', root);
		const fake = named('Cap[1]', root);
		const unnamed = named('', root);
		const hash = named('#0', root);
		const bracket = named('x]y[2', root);
		for (const n of [capA, capB, fake, unnamed, hash, bracket]) {
			expect(findNode(root, meshPath(n, root))).toBe(n);
		}
		expect(meshPath(fake, root)).not.toBe('Cap[1]');
		expect(meshPath(hash, root)).not.toBe('#0');
		expect(new Set([capA, capB, fake, unnamed, hash, bracket].map((n) => meshPath(n, root))).size).toBe(6);
	});

	it('resolves a pin through its node and falls back when the node is gone', () => {
		const root = new Object3D();
		const bottle = named('Bottle', root);
		bottle.position.set(1, 2, 3);
		bottle.updateMatrixWorld(true);
		const pin = { ...pinOf({}), mesh_path: 'Bottle', local_point: [0.5, 0, 0] as [number, number, number] };
		const here = resolvePinPosition(pin, root);
		expect(here.missing).toBe(false);
		expect(here.point.map((v) => Math.round(v * 1e6) / 1e6)).toEqual([1.5, 2, 3]);
		const gone = resolvePinPosition({ ...pin, mesh_path: 'Nope' }, root);
		expect(gone.missing).toBe(true);
		expect(gone.point).toEqual(pin.target);
	});
});

function pinOf(over: Record<string, unknown>) {
	const merged = { ...fixture.pin, ...over } as Record<string, unknown>;
	return { ...merged, rendition_id: `id-${merged.rendition as string}` } as ReturnType<typeof makePin>;
}

describe('pins', () => {
	it('pin_validation_matches_fixture', () => {
		// Every fixture case on the model file that is about the pin's own fields: the server says
		// `bad_pin` for them, and so must the browser.
		const own = fixture.cases.filter((c) => c.file === 'model' && c.expect === 'bad_pin' && c.anchor.pin);
		expect(own.length).toBeGreaterThan(3);
		for (const c of own) {
			const merged = { ...fixture.pin, ...(c.anchor.pin as Record<string, unknown>) } as Record<string, unknown>;
			const m = /^M(\d+)$/.exec(merged.mesh_path as string);
			const pin = {
				...merged,
				mesh_path: m ? 'm'.repeat(Number(m[1])) : merged.mesh_path,
				rendition_id: `id-${merged.rendition as string}`
			};
			expect(validatePin(reviveNumbers(pin)), c.name).toBe('bad_pin');
		}
		expect(validatePin(pinOf({}))).toBe('ok');
	});

	it('makePin records the camera, the look and the geometry', () => {
		const pick: PickResult = {
			meshPath: 'Bottle/Cap',
			faceIndex: 12,
			localPoint: [0.1, 0.2, 0.3],
			normal: [0, 1, 0]
		};
		const view = { eye: [0, 1, 3] as [number, number, number], target: [0, 0, 0] as [number, number, number], fov: 40 };
		const pin = makePin(pick, view, 'rend-1', { mode: 'clay', lighting: 'softbox', exposure: 2 }, false);
		expect(pin).toMatchObject({
			rendition_id: 'rend-1',
			mesh_path: 'Bottle/Cap',
			face_index: 12,
			fov: 40,
			render_mode: 'clay',
			lighting: 'softbox',
			exposure: 2,
			approximate: false
		});
		expect(validatePin(pin)).toBe('ok');
		// An approximate pin has no face (D12).
		const approx = makePin(pick, view, 'rend-1', { mode: 'shaded', lighting: 'studio', exposure: 1 }, true);
		expect(approx.face_index).toBeNull();
		expect(approx.approximate).toBe(true);
		expect(validatePin(approx)).toBe('ok');
	});

	it('approximate_when_proxy_fails', async () => {
		const displayed: PickResult = { meshPath: 'Bottle', faceIndex: 5, localPoint: [0, 0, 0], normal: null };
		const precise: PickResult = { meshPath: 'Bottle', faceIndex: 9, localPoint: [0, 0, 0], normal: null };
		// A desktop never loads the proxy.
		let loaded = 0;
		const desktop = await precisePick({
			phone: false,
			loadProxy: async () => void loaded++,
			pickProxy: () => precise,
			pickDisplayed: () => displayed
		});
		expect(desktop).toEqual({ pick: displayed, approximate: false });
		expect(loaded).toBe(0);
		// A phone picks the precise geometry.
		const ok = await precisePick({
			phone: true,
			loadProxy: async () => void loaded++,
			pickProxy: () => precise,
			pickDisplayed: () => displayed
		});
		expect(ok).toEqual({ pick: precise, approximate: false });
		// The proxy fails to load: the pin is placed on what is shown and marked approximate.
		const failed = await precisePick({
			phone: true,
			loadProxy: async () => {
				throw new Error('out of memory');
			},
			pickProxy: () => precise,
			pickDisplayed: () => displayed
		});
		expect(failed).toEqual({ pick: displayed, approximate: true });
		// Too slow (20 s in production): the same.
		const slow = await precisePick({
			phone: true,
			timeoutMs: 20,
			loadProxy: () => new Promise(() => {}),
			pickProxy: () => precise,
			pickDisplayed: () => displayed
		});
		expect(slow).toEqual({ pick: displayed, approximate: true });
		// The flag that always falls back (real-device testing may want it).
		const always = await precisePick({
			phone: true,
			alwaysApproximate: true,
			loadProxy: async () => void loaded++,
			pickProxy: () => precise,
			pickDisplayed: () => displayed
		});
		expect(always).toEqual({ pick: displayed, approximate: true });
		expect(loaded).toBe(1);
	});
});

/** JSON has no NaN or infinities: the fixture writes them as strings. */
function reviveNumbers(v: unknown): never {
	const f = (x: unknown): unknown => {
		if (x === 'NaN') return NaN;
		if (x === 'Infinity') return Infinity;
		if (x === '-Infinity') return -Infinity;
		if (Array.isArray(x)) return x.map(f);
		if (x && typeof x === 'object') return Object.fromEntries(Object.entries(x).map(([k, y]) => [k, f(y)]));
		return x;
	};
	return f(v) as never;
}
