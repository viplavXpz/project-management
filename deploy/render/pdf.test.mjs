// Plan 8 H3: the render service's POST /pdf, tested inside the render image (it needs the pinned
// Chromium). Run from the repository root:
//
//   docker run --rm --entrypoint node \
//     -v "$PWD/deploy/render/render.mjs:/srv/render/render.mjs:ro" \
//     -v "$PWD/deploy/render/pdf.test.mjs:/srv/render/pdf.test.mjs:ro" \
//     xperienz-render pdf.test.mjs
//
// pdf_renders_and_runs_no_script: a document whose script would change its title prints with the
// original title (the PDF's /Title comes from the document), and a request it makes to a local
// listener never arrives. Plus the shared rules: the token, and paths under the scratch only.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { mkdir, mkdtemp, writeFile, symlink } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const scratch = await mkdtemp(join(tmpdir(), 'render-scratch-'));
const outside = await mkdtemp(join(tmpdir(), 'outside-'));
const SECRET = 'pdf-test-secret-0123456789abcdef';
process.env.RENDER_SECRET = SECRET;
process.env.SCRATCH_ROOT = scratch;
process.env.PORT = '18091';
await import('./render.mjs');
const BASE = 'http://127.0.0.1:18091';

// A listener the document tries to reach: it must never be asked.
let beacons = 0;
const beacon = createServer((req, res) => {
  beacons += 1;
  res.end('x');
});
await new Promise((ok) => beacon.listen(18092, '127.0.0.1', ok));

async function post(body, token = SECRET) {
  const res = await fetch(`${BASE}/pdf`, {
    method: 'POST',
    headers: { 'content-type': 'application/json', ...(token ? { 'x-render-token': token } : {}) },
    body: JSON.stringify(body),
  });
  return { status: res.status, bytes: Buffer.from(await res.arrayBuffer()) };
}

/** The PDF's document title, from its info dictionary (a literal or a UTF-16 hex string). */
function pdfTitle(bytes) {
  const text = bytes.toString('latin1');
  const lit = /\/Title\s*\(((?:\\.|[^\\)])*)\)/.exec(text);
  if (lit) return lit[1].replace(/\\(.)/g, '$1');
  const hex = /\/Title\s*<([0-9A-Fa-f]+)>/.exec(text);
  if (hex) {
    const b = Buffer.from(hex[1], 'hex');
    if (b[0] === 0xfe && b[1] === 0xff) return b.subarray(2).swap16().toString('utf16le');
    return b.toString('latin1');
  }
  return null;
}

const results = [];
async function test(name, fn) {
  try {
    await fn();
    results.push(`ok   ${name}`);
  } catch (e) {
    results.push(`FAIL ${name}: ${e?.stack ?? e}`);
  }
}

await mkdir(join(scratch, 'job1'));
const doc = join(scratch, 'job1', 'source.html');
await writeFile(
  doc,
  `<!doctype html><html><head><meta charset="utf-8"><title>Original title</title>
   <link rel="stylesheet" href="http://127.0.0.1:18092/style.css"></head>
   <body><h1>Decision history</h1><img src="http://127.0.0.1:18092/beacon.png">
   <script>document.title = 'Changed by script'; fetch('http://127.0.0.1:18092/fetch');</script>
   </body></html>`,
);

await test('pdf_renders_and_runs_no_script', async () => {
  const { status, bytes } = await post({ html_path: doc });
  assert.equal(status, 200, bytes.toString());
  assert.equal(bytes.subarray(0, 5).toString(), '%PDF-');
  assert.equal(pdfTitle(bytes), 'Original title');
  assert.ok(!bytes.toString('latin1').includes('Changed by script'));
  assert.equal(beacons, 0, 'the document reached the network');
});

await test('pdf_needs_the_token', async () => {
  assert.equal((await post({ html_path: doc }, null)).status, 401);
  assert.equal((await post({ html_path: doc }, 'wrong-secret-0123456789abcdef00')).status, 401);
});

await test('pdf_reads_only_the_render_scratch', async () => {
  const away = join(outside, 'x.html');
  await writeFile(away, '<title>x</title>');
  await symlink(away, join(scratch, 'job1', 'link.html'));
  await writeFile(join(scratch, 'job1', 'notes.txt'), 'x');
  for (const html_path of [
    away,
    `${scratch}/job1/../../${away}`,
    join(scratch, 'job1', 'link.html'),
    join(scratch, 'job1', 'notes.txt'),
    join(scratch, 'job1', 'missing.html'),
    'job1/source.html',
    42,
  ]) {
    const { status } = await post({ html_path });
    assert.equal(status, 400, String(html_path));
  }
  assert.equal((await post({ html_path: doc, url: 'http://x' })).status, 400, 'unknown fields');
});

for (const r of results) console.log(r);
const failed = results.some((r) => r.startsWith('FAIL'));
console.log(failed ? 'pdf tests FAILED' : 'pdf tests passed');
process.exit(failed ? 1 : 0);
