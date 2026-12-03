// The render service (Plan 4 Slice C, D30): posters of 3D models and snapshots from a pin's camera.
//
// It runs the very viewer core the browser runs (`viewer-core.js`, built by
// web/scripts/build-viewer-core.mjs) in a pinned headless Chromium with SwiftShader (software
// WebGL, so the output does not depend on a GPU), at a fixed device pixel ratio of 1.
//
//   POST /render {glb_path, width, height, format?: "png"|"jpeg", view?: {eye,target,fov},
//                 look?: {mode,lighting,exposure}, pin?: {number?,mesh_path,local_point,target}}
//     -> the image bytes (200), or {"error": code} (400 bad request, 422 the model would not load,
//        503 busy, 504 too slow).
//   POST /pdf {html_path}   (Plan 8 H3, D6: a decision-history export)
//     -> the PDF bytes (200, A4, "Page n of m" in the footer), or {"error": code} (400 bad
//        request, 422 the page would not print, 503 busy, 504 too slow).
//   GET /healthz -> 200 once the browser is up.
//
// `/pdf` follows the same rules as `/render`: the same token, `html_path` an absolute path of a
// regular `.html` file under the render scratch (no `..`, no links out of it), the internal page
// server, one job at a time and the 180 s limit (one slow CPU). The document is the API's own self-contained
// HTML, but it carries client- and studio-written text, so it is opened with JavaScript OFF and
// every request other than the document itself is aborted (no images, fonts, styles or frames
// from anywhere; file:// is never opened directly).
//
// Safety (Plan 4 gate S-1): the service has no published ports and sits alone with
// worker-general on an `internal: true` network (no route to the internet, no Postgres, no
// storage). Every POST /render must carry the shared secret RENDER_SECRET in `X-Render-Token`
// (401 otherwise); the service does not start without one. It reads nothing but the render
// scratch volume (SCRATCH_ROOT, /render-scratch: only the models the worker copies there, never
// the workers' scratch with the video originals): `glb_path` must be an absolute path under it
// (no `..`, no links out of it); the page it opens is served from memory/disk by an internal
// server on 127.0.0.1 and may fetch nothing else (every other request is aborted). One render at
// a time (the queue is short; the worker retries when told 503).
//
// Chromium runs with `--no-sandbox`: the container has no capabilities (and no user
// namespaces), so Chromium's own sandbox cannot start. That removes a layer: a renderer exploit
// runs as the container's unprivileged user. What contains it is the container: no
// capabilities, no-new-privileges, a read-only root, a read-only mount of the render scratch,
// no network route out, and only worker-general (holding the secret) can ask for a page. The
// page is ours; it loads the worker's model, which is client- or studio-uploaded content parsed
// by three.js (the input a renderer exploit would need).
import { createServer } from 'node:http';
import { randomUUID, timingSafeEqual } from 'node:crypto';
import { readFile, realpath, stat } from 'node:fs/promises';
import { createReadStream } from 'node:fs';
import { dirname, join, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';
import puppeteer from 'puppeteer-core';

const here = dirname(fileURLToPath(import.meta.url));
const PORT = Number(process.env.PORT ?? 8090);
const SCRATCH_ROOT = resolve(process.env.SCRATCH_ROOT ?? '/render-scratch');
const DIST = resolve(process.env.VIEWER_DIST ?? join(here, 'dist'));
const CHROME = process.env.CHROME_PATH;
const REQUEST_LIMIT_MS = 180_000;
const MAX_GLB_BYTES = 512 * 1024 * 1024;
const MAX_QUEUE = 8;
const SECRET = Buffer.from(process.env.RENDER_SECRET ?? '', 'utf8');
if (SECRET.length < 16 && !process.env.RENDER_NO_LISTEN) {
  console.error('RENDER_SECRET is missing or shorter than 16 characters; refusing to start');
  process.exit(1);
}

/** Whether the request carries the shared secret (constant-time). */
function authorised(req) {
  const got = Buffer.from(String(req.headers['x-render-token'] ?? ''), 'utf8');
  return got.length === SECRET.length && SECRET.length > 0 && timingSafeEqual(got, SECRET);
}

const PAGE = `<!doctype html>
<html><head><meta charset="utf-8"><title>render</title>
<style>
  html, body { margin: 0; background: #1c1c1c; overflow: hidden; }
  #c { position: fixed; inset: 0; width: 100vw; height: 100vh; display: block; }
  #pins { position: fixed; inset: 0; pointer-events: none; overflow: hidden; }
</style></head>
<body><canvas id="c"></canvas><div id="pins"></div>
<script type="module">
  import { createViewer } from '/viewer-core.js';
  window.__render = async (a) => {
    const viewer = await createViewer(document.getElementById('c'), {
      src: a.glbUrl, preferMobile: false, transcoderPath: '/vendor/basis/', pixelRatio: 1,
      overlay: document.getElementById('pins'),
      look: a.look ?? undefined,
    });
    window.__viewer = viewer;
    viewer.resize();
    if (a.view) await viewer.flyTo(a.view, { instant: true });
    if (a.pin) {
      viewer.setPins([{ id: 'pin', number: a.pin.number ?? null, label: 'Pin',
        pin: { mesh_path: a.pin.mesh_path, local_point: a.pin.local_point, target: a.pin.target } }]);
      const badge = document.querySelector('.pin-badge');
      // The number stands in the badge's dot; the badge itself is the larger press area.
      if (badge) (badge.firstElementChild ?? badge).textContent = a.pin.number != null ? String(a.pin.number) : '\\u2022';
    }
    viewer.render();
    await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    return true;
  };
</script></body></html>`;

/** GLBs a request has registered, by one-time token. */
const registered = new Map();
/** Export documents a /pdf request has registered, by one-time token (Plan 8 H3). */
const documents = new Map();
const MAX_HTML_BYTES = 32 * 1024 * 1024;

function sendJson(res, status, body) {
  const text = JSON.stringify(body);
  res.writeHead(status, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(text) });
  res.end(text);
}

// --- the internal page server (127.0.0.1 only) -----------------------------------------------
const pageServer = createServer(async (req, res) => {
  try {
    const url = new URL(req.url, 'http://x');
    if (url.pathname === '/viewer.html') {
      res.writeHead(200, { 'content-type': 'text/html; charset=utf-8' });
      return void res.end(PAGE);
    }
    if (url.pathname === '/viewer-core.js') {
      res.writeHead(200, { 'content-type': 'text/javascript' });
      return void res.end(await readFile(join(DIST, 'viewer-core.js')));
    }
    const basis = /^\/vendor\/basis\/(basis_transcoder\.(js|wasm))$/.exec(url.pathname);
    if (basis) {
      res.writeHead(200, { 'content-type': basis[2] === 'js' ? 'text/javascript' : 'application/wasm' });
      return void res.end(await readFile(join(DIST, 'vendor', 'basis', basis[1])));
    }
    const glb = /^\/glb\/([0-9a-f-]{36})$/.exec(url.pathname);
    if (glb && registered.has(glb[1])) {
      const path = registered.get(glb[1]);
      const size = (await stat(path)).size;
      res.writeHead(200, { 'content-type': 'model/gltf-binary', 'content-length': size });
      return void createReadStream(path).pipe(res);
    }
    // Plan 8 H3: an export document, by one-time token.
    const doc = /^\/doc\/([0-9a-f-]{36})$/.exec(url.pathname);
    if (doc && documents.has(doc[1])) {
      const html = await readFile(documents.get(doc[1]));
      res.writeHead(200, {
        'content-type': 'text/html; charset=utf-8',
        'content-length': html.length,
        // Belt and braces next to JavaScript off and the request interception.
        'content-security-policy': "default-src 'none'; style-src 'unsafe-inline'",
      });
      return void res.end(html);
    }
    res.writeHead(404).end();
  } catch {
    res.writeHead(500).end();
  }
});
await new Promise((ok) => pageServer.listen(0, '127.0.0.1', ok));
const PAGE_ORIGIN = `http://127.0.0.1:${pageServer.address().port}`;

// --- the browser -----------------------------------------------------------------------------
let browser = null;
async function getBrowser() {
  if (browser?.connected) return browser;
  browser = await puppeteer.launch({
    executablePath: CHROME,
    headless: 'shell',
    args: [
      // The container has no capabilities, so Chromium's own sandbox cannot start; the page it
      // opens is ours and may load nothing else (requests are intercepted below).
      '--no-sandbox',
      '--use-gl=angle',
      '--use-angle=swiftshader',
      '--enable-unsafe-swiftshader',
      '--ignore-gpu-blocklist',
      '--disable-dev-shm-usage',
      '--force-device-scale-factor=1',
      '--hide-scrollbars',
      '--disable-extensions',
      '--disable-background-networking',
      '--no-first-run',
    ],
  });
  return browser;
}

// --- validation ------------------------------------------------------------------------------
const num = (v, lo, hi) => typeof v === 'number' && Number.isFinite(v) && v >= lo && v <= hi;
const vec3 = (v) => Array.isArray(v) && v.length === 3 && v.every((x) => num(x, -1e6, 1e6));

async function validate(body) {
  const bad = (code) => Object.assign(new Error(code), { status: 400, code });
  if (typeof body?.glb_path !== 'string' || body.glb_path.includes('\0')) throw bad('bad_glb_path');
  const wanted = resolve(body.glb_path);
  if (wanted !== body.glb_path || !wanted.startsWith(SCRATCH_ROOT + sep)) throw bad('bad_glb_path');
  let real;
  try {
    real = await realpath(wanted);
  } catch {
    throw bad('glb_missing');
  }
  // A link may not lead out of the scratch volume.
  if (!real.startsWith((await realpath(SCRATCH_ROOT)) + sep)) throw bad('bad_glb_path');
  const info = await stat(real);
  if (!info.isFile() || info.size > MAX_GLB_BYTES) throw bad('bad_glb_path');
  if (!Number.isInteger(body.width) || !Number.isInteger(body.height)) throw bad('bad_size');
  if (body.width < 16 || body.height < 16 || body.width > 2048 || body.height > 2048) throw bad('bad_size');
  const format = body.format ?? 'png';
  if (format !== 'png' && format !== 'jpeg') throw bad('bad_format');
  if (body.view != null) {
    const v = body.view;
    if (!vec3(v.eye) || !vec3(v.target) || !num(v.fov, 1, 179)) throw bad('bad_view');
  }
  if (body.look != null) {
    const l = body.look;
    if (!['shaded', 'clay', 'wireframe'].includes(l.mode)) throw bad('bad_look');
    if (!['studio', 'softbox', 'daylight'].includes(l.lighting)) throw bad('bad_look');
    if (!num(l.exposure, 0.25, 4)) throw bad('bad_look');
  }
  if (body.pin != null) {
    const p = body.pin;
    if (typeof p.mesh_path !== 'string' || p.mesh_path.length > 512) throw bad('bad_pin');
    if (!vec3(p.local_point) || !vec3(p.target)) throw bad('bad_pin');
    if (p.number != null && !Number.isInteger(p.number)) throw bad('bad_pin');
  }
  return { real, format };
}

/** Plan 8 H3: `{html_path}` of a /pdf request, under the same path rules as a GLB. */
async function validatePdf(body) {
  const bad = (code) => Object.assign(new Error(code), { status: 400, code });
  if (typeof body?.html_path !== 'string' || body.html_path.includes('\0')) throw bad('bad_html_path');
  const wanted = resolve(body.html_path);
  if (wanted !== body.html_path || !wanted.startsWith(SCRATCH_ROOT + sep) || !wanted.endsWith('.html')) {
    throw bad('bad_html_path');
  }
  let real;
  try {
    real = await realpath(wanted);
  } catch {
    throw bad('html_missing');
  }
  if (!real.startsWith((await realpath(SCRATCH_ROOT)) + sep)) throw bad('bad_html_path');
  const info = await stat(real);
  if (!info.isFile() || info.size === 0 || info.size > MAX_HTML_BYTES) throw bad('bad_html_path');
  const extra = Object.keys(body).filter((k) => k !== 'html_path');
  if (extra.length) throw bad('bad_request');
  return real;
}

// --- one PDF (Plan 8 H3) -----------------------------------------------------------------------
async function printPdf(real) {
  const token = randomUUID();
  documents.set(token, real);
  const docUrl = `${PAGE_ORIGIN}/doc/${token}`;
  const b = await getBrowser();
  const page = await b.newPage();
  try {
    // The document is data: no script runs, and nothing but the document itself is fetched.
    await page.setJavaScriptEnabled(false);
    await page.setRequestInterception(true);
    page.on('request', (r) => {
      if (r.url() === docUrl) r.continue();
      else r.abort();
    });
    const res = await page.goto(docUrl, { waitUntil: 'load', timeout: REQUEST_LIMIT_MS });
    if (!res || !res.ok()) {
      throw Object.assign(new Error('document not served'), { status: 422, code: 'not_printed' });
    }
    return await page.pdf({
      format: 'A4',
      landscape: true,
      printBackground: true,
      preferCSSPageSize: true,
      displayHeaderFooter: true,
      headerTemplate: '<span></span>',
      footerTemplate:
        '<div style="width:100%;font-size:8px;text-align:center;color:#444;">Page <span class="pageNumber"></span> of <span class="totalPages"></span></div>',
      margin: { top: '14mm', bottom: '16mm', left: '10mm', right: '10mm' },
      timeout: REQUEST_LIMIT_MS,
    });
  } finally {
    documents.delete(token);
    await page.close().catch(() => {});
  }
}

// --- one render ------------------------------------------------------------------------------
async function render(body, real, format) {
  const token = randomUUID();
  registered.set(token, real);
  const b = await getBrowser();
  const page = await b.newPage();
  try {
    await page.setViewport({ width: body.width, height: body.height, deviceScaleFactor: 1 });
    await page.setRequestInterception(true);
    page.on('request', (r) => {
      // Only our own page server: nothing else may be fetched (no network, no file://).
      if (r.url().startsWith(PAGE_ORIGIN + '/') || r.url().startsWith('blob:') || r.url().startsWith('data:')) r.continue();
      else r.abort();
    });
    await page.goto(`${PAGE_ORIGIN}/viewer.html`, { waitUntil: 'load', timeout: REQUEST_LIMIT_MS });
    const args = {
      glbUrl: `${PAGE_ORIGIN}/glb/${token}`,
      view: body.view ?? null,
      look: body.look ?? null,
      pin: body.pin ?? null,
    };
    try {
      await page.evaluate((a) => window.__render(a), args);
    } catch (e) {
      throw Object.assign(new Error(String(e?.message ?? e)), { status: 422, code: 'model_not_rendered' });
    }
    return await page.screenshot({
      type: format,
      ...(format === 'jpeg' ? { quality: 85 } : {}),
      clip: { x: 0, y: 0, width: body.width, height: body.height },
    });
  } finally {
    registered.delete(token);
    await page.close().catch(() => {});
  }
}

let queued = 0;
let chain = Promise.resolve();
function enqueue(job) {
  if (queued >= MAX_QUEUE) throw Object.assign(new Error('busy'), { status: 503, code: 'busy' });
  queued += 1;
  const run = chain.then(job, job);
  chain = run.catch(() => {}).finally(() => (queued -= 1));
  return run;
}

// --- the public side --------------------------------------------------------------------------
const server = createServer(async (req, res) => {
  try {
    if (req.method === 'GET' && req.url === '/healthz') {
      await getBrowser();
      res.writeHead(200).end('ok');
      return;
    }
    if (req.method !== 'POST' || (req.url !== '/render' && req.url !== '/pdf')) return void res.writeHead(404).end();
    if (!authorised(req)) return sendJson(res, 401, { error: 'unauthorised' });
    const chunks = [];
    let size = 0;
    for await (const c of req) {
      size += c.length;
      if (size > 64 * 1024) return sendJson(res, 400, { error: 'too_large' });
      chunks.push(c);
    }
    let body;
    try {
      body = JSON.parse(Buffer.concat(chunks).toString('utf8'));
    } catch {
      return sendJson(res, 400, { error: 'bad_json' });
    }
    if (req.url === '/pdf') {
      const html = await validatePdf(body);
      const pdf = await Promise.race([
        enqueue(() => printPdf(html)),
        new Promise((_, no) => setTimeout(() => no(Object.assign(new Error('slow'), { status: 504, code: 'timeout' })), REQUEST_LIMIT_MS)),
      ]);
      res.writeHead(200, { 'content-type': 'application/pdf', 'content-length': pdf.length });
      return void res.end(pdf);
    }
    const { real, format } = await validate(body);
    const image = await Promise.race([
      enqueue(() => render(body, real, format)),
      new Promise((_, no) => setTimeout(() => no(Object.assign(new Error('slow'), { status: 504, code: 'timeout' })), REQUEST_LIMIT_MS)),
    ]);
    res.writeHead(200, {
      'content-type': format === 'jpeg' ? 'image/jpeg' : 'image/png',
      'content-length': image.length,
    });
    res.end(image);
  } catch (e) {
    const status = e.status ?? 500;
    if (status === 500) console.error('render failed:', e);
    sendJson(res, status, { error: e.code ?? 'render_failed' });
  }
});

if (!process.env.RENDER_NO_LISTEN) {
  server.listen(PORT, '0.0.0.0', () => console.log(`render service on :${PORT}`));
  for (const sig of ['SIGTERM', 'SIGINT']) {
    process.on(sig, async () => {
      server.close();
      await browser?.close().catch(() => {});
      process.exit(0);
    });
  }
}
