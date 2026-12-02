import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { DYNAMIC_CODE, patchBasis } from '../../../../scripts/patch-basis.mjs';

const original = readFileSync(fileURLToPath(new URL('../../../../node_modules/three/examples/jsm/libs/basis/basis_transcoder.js', import.meta.url)), 'utf8');

interface Ktx2File {
	isValid(): boolean;
	getLevels(): number;
	startTranscoding(): number;
	getImageTranscodedSizeInBytes(level: number, layer: number, face: number, format: number): number;
	transcodeImage(dst: Uint8Array, level: number, layer: number, face: number, format: number, unused: number, a: number, b: number): number;
	close(): void;
	delete(): void;
}
interface Basis {
	initializeBasis(): void;
	KTX2File: new (data: Uint8Array) => Ktx2File;
}
const wasm = readFileSync(fileURLToPath(new URL('../../../../node_modules/three/examples/jsm/libs/basis/basis_transcoder.wasm', import.meta.url)));

/** The transcoder as KTX2Loader's worker starts it. */
async function start(source: string): Promise<Basis> {
	const make = new Function('self', 'require', '__dirname', '__filename', `${source}
return BASIS;`)({ addEventListener() {} }, createRequire(import.meta.url), '', '') as (m: object) => Promise<Basis>;
	const basis = await make({ wasmBinary: new Uint8Array(wasm) });
	basis.initializeBasis();
	return basis;
}

function ktx2Images(glb: Buffer): Uint8Array[] {
	const length = glb.readUInt32LE(12);
	const json = JSON.parse(glb.subarray(20, 20 + length).toString('utf8')) as {
		images?: { mimeType: string; bufferView: number }[];
		bufferViews: { byteOffset?: number; byteLength: number }[];
	};
	const bin = glb.subarray(28 + length);
	return (json.images ?? [])
		.filter((i) => i.mimeType === 'image/ktx2')
		.map((i) => json.bufferViews[i.bufferView])
		.map((v) => new Uint8Array(bin.subarray(v.byteOffset ?? 0, (v.byteOffset ?? 0) + v.byteLength)));
}

function transcode(basis: Basis, data: Uint8Array, format: number): Uint8Array[] {
	const file = new basis.KTX2File(data);
	expect(file.isValid()).toBe(true);
	expect(file.startTranscoding()).toBeTruthy();
	const out = Array.from({ length: file.getLevels() }, (_, level) => {
		const dst = new Uint8Array(file.getImageTranscodedSizeInBytes(level, 0, 0, format));
		expect(file.transcodeImage(dst, level, 0, 0, format, 0, -1, -1)).toBeTruthy();
		return dst;
	});
	file.close();
	file.delete();
	return out;
}

describe('the KTX2 transcoder under the production policy', () => {
	it('three ships one that generates code, so the patch is still needed', () => {
		expect(DYNAMIC_CODE.test(original)).toBe(true);
	});
	it('the patched one generates none and is valid JavaScript', () => {
		const patched = patchBasis(original) as string;
		expect(patched).not.toMatch(DYNAMIC_CODE);
		expect(patched).not.toMatch(/newFunc|createJsInvoker/);
		expect(() => new Function(patched)).not.toThrow();
	});
	it('transcodes a real texture to the same bytes as the original, every level and format', async () => {
		const fixture = readFileSync(fileURLToPath(new URL('../../../../tests/fixtures/media/renditions/model/glb_web.glb', import.meta.url)));
		const ktx = ktx2Images(fixture);
		expect(ktx.length).toBeGreaterThan(0);
		const [before, after] = await Promise.all([start(original), start(patchBasis(original) as string)]);
		// ETC1, ETC2, BC1, BC3, BC7, ASTC 4x4 and plain RGBA
		for (const image of ktx) {
			for (const format of [0, 1, 2, 3, 6, 10, 13]) {
				const [a, b] = [transcode(before, image, format), transcode(after, image, format)];
				expect(a[0].some((x) => x !== 0), `format ${format}`).toBe(true);
				expect(b.map((l, i) => Buffer.compare(l, a[i])), `format ${format}`).toEqual(a.map(() => 0));
			}
		}
	}, 20_000);
	it('an unknown transcoder stops the build', () => {
		expect(() => patchBasis(original.replace('function newFunc', 'function newFun'))).toThrow(/newFunc was not found/);
		expect(() => patchBasis(patchBasis(original))).toThrow(/patch-basis/);
	});
});
