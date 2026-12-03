// Makes the heavy test media once, with the native ffmpeg (low priority, few threads), into LOAD_MEDIA
// (default ../load-media beside the repository, not in git):
//   prores4k.mov   30 s, 3840x2160, 24 fps, ProRes 422 Proxy, PCM audio
//   exr8k.exr      one 7680x4320 frame, float, zip   (falls back to 4K if 8K cannot be written)
//   photo-NN.jpg   twelve 6000x4000 photographs of noise
//   heavy.glb      about 720k triangles and three 4096 x 4096 textures
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';
import { spawnSync } from 'node:child_process';
import { mediaDir, say } from './lib.mjs';

fs.mkdirSync(mediaDir, { recursive: true });
const f = (n) => path.join(mediaDir, n);
const ff = (args) => {
	const r = spawnSync('ffmpeg', ['-hide_banner', '-loglevel', 'error', '-y', '-threads', '3', ...args], { stdio: ['ignore', 'inherit', 'inherit'] });
	if (r.status !== 0) throw new Error('ffmpeg failed: ' + args.join(' '));
};
const have = (n) => fs.existsSync(f(n)) && fs.statSync(f(n)).size > 0;
const mb = (n) => (fs.statSync(f(n)).size / 1048576).toFixed(1) + ' MiB';

if (!have('prores4k.mov')) {
	say('4K ProRes film, 30 s (a few minutes)...');
	ff(['-f', 'lavfi', '-i', 'testsrc2=size=3840x2160:rate=24:duration=30', '-f', 'lavfi', '-i', 'sine=frequency=440:duration=30',
		'-vf', 'noise=alls=8:allf=t,format=yuv422p10le', '-c:v', 'prores_ks', '-profile:v', '0', '-vendor', 'apl0', '-c:a', 'pcm_s16le', '-shortest', f('prores4k.mov')]);
}
say(`prores4k.mov ${mb('prores4k.mov')}`);
if (!have('exr8k.exr')) {
	say('8K EXR...');
	try {
		ff(['-f', 'lavfi', '-i', 'testsrc2=size=7680x4320:rate=1', '-frames:v', '1', '-vf', 'noise=alls=6,format=gbrpf32le', '-c:v', 'exr', '-compression', 'zip16', f('exr8k.exr')]);
	} catch (e) {
		say('8K EXR failed, making 4K: ' + e.message);
		ff(['-f', 'lavfi', '-i', 'testsrc2=size=3840x2160:rate=1', '-frames:v', '1', '-vf', 'noise=alls=6,format=gbrpf32le', '-c:v', 'exr', '-compression', 'zip16', f('exr8k.exr')]);
	}
}
say(`exr8k.exr ${mb('exr8k.exr')}`);
for (let i = 1; i <= 12; i++) {
	const n = `photo-${String(i).padStart(2, '0')}.jpg`;
	if (have(n)) continue;
	ff(['-f', 'lavfi', '-i', `testsrc2=size=6000x4000:rate=1`, '-frames:v', '1', '-vf', `noise=alls=${10 + i}:allf=t+u,hue=h=${i * 25}`, '-q:v', '2', f(n)]);
}
say(`12 photographs, ${mb('photo-01.jpg')} each`);

// ---- The GLB: a sphere of ~720k triangles with three 4096 x 4096 JPEG textures, written by hand (glTF 2.0).
if (!have('heavy.glb')) {
	say('Heavy GLB...');
	const tex = ['base', 'normal', 'orm'].map((t, i) => {
		ff(['-f', 'lavfi', '-i', 'testsrc2=size=4096x4096:rate=1', '-frames:v', '1', '-vf', `noise=alls=${16 + i * 4}:allf=t+u,hue=h=${i * 90}`, '-q:v', '3', f(`tex-${t}.jpg`)]);
		return fs.readFileSync(f(`tex-${t}.jpg`));
	});
	const N = 600, verts = (N + 1) * (N + 1);
	const pos = new Float32Array(verts * 3), nor = new Float32Array(verts * 3), uv = new Float32Array(verts * 2), idx = new Uint32Array(N * N * 6);
	let v = 0;
	for (let y = 0; y <= N; y++) for (let x = 0; x <= N; x++, v++) {
		const th = (y / N) * Math.PI, ph = (x / N) * 2 * Math.PI, r = 1 + 0.02 * Math.sin(24 * ph) * Math.sin(24 * th);
		const nx = Math.sin(th) * Math.cos(ph), ny = Math.cos(th), nz = Math.sin(th) * Math.sin(ph);
		pos.set([nx * r, ny * r, nz * r], v * 3); nor.set([nx, ny, nz], v * 3); uv.set([x / N, y / N], v * 2);
	}
	let k = 0;
	for (let y = 0; y < N; y++) for (let x = 0; x < N; x++) { const a = y * (N + 1) + x, b = a + N + 1; idx.set([a, b, a + 1, a + 1, b, b + 1], k); k += 6; }
	const pad = (b) => Buffer.concat([b, Buffer.alloc((4 - (b.length % 4)) % 4)]);
	const parts = [Buffer.from(idx.buffer), Buffer.from(pos.buffer), Buffer.from(nor.buffer), Buffer.from(uv.buffer), ...tex].map(pad);
	let off = 0; const views = parts.map((p, i) => { const o = { buffer: 0, byteOffset: off, byteLength: p.length }; if (i < 4) o.target = i === 0 ? 34963 : 34962; off += p.length; return o; });
	// Keep the true lengths of the JPEGs in their views (padding is not part of the image).
	[4, 5, 6].forEach((i, j) => { views[i].byteLength = tex[j].length; });
	const min = [Infinity, Infinity, Infinity], max = [-Infinity, -Infinity, -Infinity];
	for (let i = 0; i < pos.length; i++) { min[i % 3] = Math.min(min[i % 3], pos[i]); max[i % 3] = Math.max(max[i % 3], pos[i]); }
	const gltf = {
		asset: { version: '2.0', generator: 'xperienz load proof' }, scene: 0, scenes: [{ nodes: [0] }], nodes: [{ mesh: 0 }],
		meshes: [{ primitives: [{ attributes: { POSITION: 1, NORMAL: 2, TEXCOORD_0: 3 }, indices: 0, material: 0 }] }],
		materials: [{ pbrMetallicRoughness: { baseColorTexture: { index: 0 }, metallicRoughnessTexture: { index: 2 }, metallicFactor: 1, roughnessFactor: 1 }, normalTexture: { index: 1 } }],
		textures: [0, 1, 2].map((i) => ({ source: i })), images: [0, 1, 2].map((i) => ({ bufferView: 4 + i, mimeType: 'image/jpeg' })),
		accessors: [
			{ bufferView: 0, componentType: 5125, count: idx.length, type: 'SCALAR' },
			{ bufferView: 1, componentType: 5126, count: verts, type: 'VEC3', min, max },
			{ bufferView: 2, componentType: 5126, count: verts, type: 'VEC3' },
			{ bufferView: 3, componentType: 5126, count: verts, type: 'VEC2' }],
		bufferViews: views, buffers: [{ byteLength: off }]
	};
	const json = pad(Buffer.from(JSON.stringify(gltf).padEnd(Math.ceil(JSON.stringify(gltf).length / 4) * 4, ' ')));
	const bin = Buffer.concat(parts);
	const head = Buffer.alloc(12), jh = Buffer.alloc(8), bh = Buffer.alloc(8);
	head.write('glTF', 0); head.writeUInt32LE(2, 4); head.writeUInt32LE(12 + 8 + json.length + 8 + bin.length, 8);
	jh.writeUInt32LE(json.length, 0); jh.write('JSON', 4); bh.writeUInt32LE(bin.length, 0); bh.write('BIN\0', 4);
	fs.writeFileSync(f('heavy.glb'), Buffer.concat([head, jh, json, bh, bin]));
	for (const t of ['base', 'normal', 'orm']) fs.rmSync(f(`tex-${t}.jpg`));
}
say(`heavy.glb ${mb('heavy.glb')}`);
say(`done (${os.cpus().length} cores on this machine)`);
