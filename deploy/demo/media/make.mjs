// Draws the demo's pictures and films into <out>: node make.mjs <out> [--only=<text>,<text>] [--draft]
// Needs a GPU (headless Chromium with WebGL2) and ffmpeg (FFMPEG). Nothing is downloaded. Existing
// files are kept unless --only names them.
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
const here = path.dirname(fileURLToPath(import.meta.url));
const web = path.resolve(here, '../../../web');
const { chromium } = createRequire(web + '/package.json')('playwright');
const args = process.argv.slice(2);
const out = path.resolve(args.find((a) => !a.startsWith('--')) ?? 'media');
const only = args.find((a) => a.startsWith('--only='))?.slice(7).split(',');
const draft = args.includes('--draft');
const ffmpeg = process.env.FFMPEG ?? 'ffmpeg';
fs.mkdirSync(out, { recursive: true });
const want = (n, file) => (only ? only.some((o) => n.includes(o)) : !fs.existsSync(path.join(out, file)));
let sink; // where a posted picture goes
const server = http.createServer(async (q, s) => {
	if (q.method === 'POST') {
		const b = [];
		for await (const c of q) b.push(c);
		await sink(Buffer.concat(b));
		return s.end('ok');
	}
	const u = q.url.split('?')[0];
	const f = u.startsWith('/three/') && !u.includes('..') ? path.join(web, 'node_modules', u) : path.join(here, path.basename(u));
	if (!fs.existsSync(f)) { s.statusCode = 404; return s.end(); }
	s.setHeader('content-type', f.endsWith('.js') ? 'text/javascript' : 'text/html');
	s.end(fs.readFileSync(f));
}).listen(0, '127.0.0.1');
await once(server, 'listening');
const browser = await chromium.launch({ channel: 'chromium', args: ['--use-angle=' + (process.env.ANGLE ?? 'd3d11'), '--enable-gpu', '--ignore-gpu-blocklist'] });
const page = await browser.newPage();
page.on('console', (m) => ['error', 'info'].includes(m.type()) && console.error(m.text()));
page.on('pageerror', (e) => console.error(e.message));
await page.goto(`http://127.0.0.1:${server.address().port}/page.html`);
await page.waitForFunction('window.ready');
const glb = await browser.newPage();
glb.on('pageerror', (e) => console.error(e.message));
async function models() {
	await glb.goto(`http://127.0.0.1:${server.address().port}/glb.html`);
	await glb.waitForFunction('window.ready');
	return glb.evaluate('models');
}
const names = await page.evaluate('names');
for (const n of await models()) if (want(n, n + '.glb')) {
	sink = (b) => fs.writeFileSync(path.join(out, n + '.glb'), b);
	console.log(n + '.glb', await glb.evaluate((a) => model(...a), [n, '/out']));
}
const [W, H] = draft ? [960, 540] : [3840, 2160];
for (const n of names.stills) if (want(n, n + '.png')) {
	sink = (b) => fs.writeFileSync(path.join(out, n + '.png'), b);
	const ms = await page.evaluate((a) => still(...a), [n, W, H, draft ? 96 : 420, '/out']);
	console.log(n + '.png', (ms / 1000).toFixed(1) + ' s');
}
const fps = 24;
for (const [n, secs] of Object.entries(names.films)) if (want(n, n + '.mp4')) {
	const t0 = Date.now();
	const [w, h, spp] = draft ? [640, 360, 48] : [1920, 1080, 192];
	const ff = spawn(ffmpeg, ['-y', '-loglevel', 'error', '-f', 'image2pipe', '-c:v', 'mjpeg', '-r', String(fps), '-i', '-', '-vf', 'scale=out_color_matrix=bt709:out_range=tv,format=yuv420p', '-c:v', 'libx264', '-preset', 'medium', '-crf', '15', '-threads', '4', '-colorspace', 'bt709', '-color_primaries', 'bt709', '-color_trc', 'bt709', '-movflags', '+faststart', path.join(out, n + '.mp4')], { stdio: ['pipe', 'inherit', 'inherit'] });
	sink = async (b) => { if (!ff.stdin.write(b)) await once(ff.stdin, 'drain'); };
	for (let i = 0; i < secs * fps; i++) await page.evaluate((a) => frame(...a), [n, i, fps, w, h, spp, '/out']);
	ff.stdin.end();
	const [code] = await once(ff, 'close');
	if (code) throw new Error('ffmpeg ' + code);
	console.log(n + '.mp4', ((Date.now() - t0) / 1000).toFixed(0) + ' s');
}
await browser.close();
server.close();
