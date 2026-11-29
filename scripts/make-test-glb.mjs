// GLB test fixtures for the model pipeline (Plan 3 Task 11). Run inside the worker image, which
// has Node and the pinned glTF-Transform and sharp packages:
//
//   docker compose -f deploy/docker-compose.dev.yml run --rm --no-deps worker-test \
//     node scripts/make-test-glb.mjs web/tests/fixtures/media
//
// Writes (deterministic, a few hundred KiB in all):
//   model.glb          a bumpy 80x80 grid (12 800 triangles) with a 2560 px baseColor, a 1536 px
//                      normal and a 1280 px metallicRoughness texture (all PNG, patterned so no
//                      optimisation prunes them as solid colours)
//   model_invalid.glb  a small GLB whose accessor reads past its buffer (validator errors)
//   model_obj.glb      a Wavefront OBJ renamed to .glb (sniffs as nothing known)
import { createRequire } from 'node:module';
import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';

const require = createRequire('/opt/worker-tools/package.json');
const { Document, NodeIO } = require('@gltf-transform/core');
const sharp = require('sharp');

const out = process.argv[2];
if (!out) {
	console.error('usage: node scripts/make-test-glb.mjs <output-dir>');
	process.exit(2);
}
await mkdir(out, { recursive: true });

/** A PNG of `size`² pixels whose RGB comes from `px(x, y)`. */
async function png(size, px) {
	const raw = Buffer.alloc(size * size * 3);
	for (let y = 0; y < size; y++) {
		for (let x = 0; x < size; x++) {
			const [r, g, b] = px(x, y);
			const i = (y * size + x) * 3;
			raw[i] = r;
			raw[i + 1] = g;
			raw[i + 2] = b;
		}
	}
	return sharp(raw, { raw: { width: size, height: size, channels: 3 } })
		.png({ compressionLevel: 9, palette: false })
		.toBuffer();
}

/** A grid of `n`×`n` quads on [-1, 1]², gently bumped, with normals and UVs. */
function grid(doc, buffer, n) {
	const verts = (n + 1) * (n + 1);
	const pos = new Float32Array(verts * 3);
	const nor = new Float32Array(verts * 3);
	const uv = new Float32Array(verts * 2);
	for (let j = 0; j <= n; j++) {
		for (let i = 0; i <= n; i++) {
			const v = j * (n + 1) + i;
			const x = (i / n) * 2 - 1;
			const y = (j / n) * 2 - 1;
			const z = 0.08 * Math.sin(x * Math.PI) * Math.sin(y * Math.PI);
			pos.set([x, y, z], v * 3);
			const dx = 0.08 * Math.PI * Math.cos(x * Math.PI) * Math.sin(y * Math.PI);
			const dy = 0.08 * Math.PI * Math.sin(x * Math.PI) * Math.cos(y * Math.PI);
			const len = Math.hypot(dx, dy, 1);
			nor.set([-dx / len, -dy / len, 1 / len], v * 3);
			uv.set([i / n, 1 - j / n], v * 2);
		}
	}
	const idx = new Uint16Array(n * n * 6);
	let k = 0;
	for (let j = 0; j < n; j++) {
		for (let i = 0; i < n; i++) {
			const a = j * (n + 1) + i;
			const b = a + 1;
			const c = a + n + 1;
			const d = c + 1;
			idx.set([a, b, d, a, d, c], k);
			k += 6;
		}
	}
	const acc = (type, array) => doc.createAccessor().setType(type).setArray(array).setBuffer(buffer);
	return doc
		.createPrimitive()
		.setAttribute('POSITION', acc('VEC3', pos))
		.setAttribute('NORMAL', acc('VEC3', nor))
		.setAttribute('TEXCOORD_0', acc('VEC2', uv))
		.setIndices(acc('SCALAR', idx));
}

const io = new NodeIO();

// model.glb
{
	const doc = new Document();
	const scene = doc.createScene('scene');
	doc.getRoot().setDefaultScene(scene);
	const buffer = doc.createBuffer();
	const checker = (cell, a, b) => (x, y) => ((Math.floor(x / cell) + Math.floor(y / cell)) % 2 ? a : b);
	const base = doc
		.createTexture('base')
		.setMimeType('image/png')
		.setImage(await png(2560, checker(160, [200, 60, 40], [240, 220, 200])));
	const normal = doc
		.createTexture('normal')
		.setMimeType('image/png')
		.setImage(await png(1536, (x, y) => [128 + ((x >> 6) % 2) * 20, 128 + ((y >> 6) % 2) * 20, 255]));
	const mr = doc
		.createTexture('metal_rough')
		.setMimeType('image/png')
		.setImage(await png(1280, checker(80, [0, 200, 0], [0, 80, 255])));
	const material = doc
		.createMaterial('surface')
		.setBaseColorTexture(base)
		.setNormalTexture(normal)
		.setMetallicRoughnessTexture(mr);
	const mesh = doc.createMesh('grid').addPrimitive(grid(doc, buffer, 80).setMaterial(material));
	scene.addChild(doc.createNode('grid').setMesh(mesh));
	doc.getRoot().getAsset().generator = 'xperienz make-test-glb';
	await writeFile(join(out, 'model.glb'), await io.writeBinary(doc));
}

// model_invalid.glb: a valid small GLB, then the first accessor's count is inflated so it reads
// far past its buffer view.
{
	const doc = new Document();
	const buffer = doc.createBuffer();
	const mesh = doc.createMesh('bad').addPrimitive(grid(doc, buffer, 2));
	doc.createScene('scene').addChild(doc.createNode('bad').setMesh(mesh));
	const glb = Buffer.from(await io.writeBinary(doc));
	const jsonLen = glb.readUInt32LE(12);
	const json = JSON.parse(glb.subarray(20, 20 + jsonLen).toString('utf8'));
	json.accessors[0].count *= 1000;
	let text = JSON.stringify(json);
	while (Buffer.byteLength(text) % 4) text += ' ';
	const jsonChunk = Buffer.from(text, 'utf8');
	const rest = glb.subarray(20 + jsonLen);
	const header = Buffer.alloc(20);
	header.write('glTF', 0, 'latin1');
	header.writeUInt32LE(2, 4);
	header.writeUInt32LE(20 + jsonChunk.length + rest.length, 8);
	header.writeUInt32LE(jsonChunk.length, 12);
	header.writeUInt32LE(0x4e4f534a, 16);
	await writeFile(join(out, 'model_invalid.glb'), Buffer.concat([header, jsonChunk, rest]));
}

// model_obj.glb: an OBJ cube under a .glb name.
{
	const obj = [
		'# a cube, not a GLB',
		'v -1 -1 -1', 'v 1 -1 -1', 'v 1 1 -1', 'v -1 1 -1',
		'v -1 -1 1', 'v 1 -1 1', 'v 1 1 1', 'v -1 1 1',
		'f 1 2 3 4', 'f 5 6 7 8', 'f 1 2 6 5', 'f 2 3 7 6', 'f 3 4 8 7', 'f 4 1 5 8',
		''
	].join('\n');
	await writeFile(join(out, 'model_obj.glb'), obj);
}

console.log(`GLB fixtures written to ${out}`);
