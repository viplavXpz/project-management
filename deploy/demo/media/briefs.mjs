// The two one-page briefs (PDF): node briefs.mjs <out>
import fs from 'node:fs'; import path from 'node:path'; import { createRequire } from 'node:module'; import { fileURLToPath } from 'node:url';
const { chromium } = createRequire(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../../web/package.json'))('playwright');
const out = process.argv[2];
const doc = (brand, title, rows) => `<!doctype html><meta charset="utf-8"><style>body{font:13pt/1.5 Georgia,serif;margin:22mm;color:#222}h1{font-weight:400;font-size:30pt;margin:0 0 4mm}small{letter-spacing:3px;text-transform:uppercase;color:#777}h2{font-size:13pt;margin:9mm 0 1mm}p{margin:0}</style><small>${brand}</small><h1>${title}</h1>${rows.map(([h, t]) => `<h2>${h}</h2><p>${t}</p>`).join('')}`;
const b = await chromium.launch(); const p = await b.newPage();
for (const [f, h] of [
	['juniper-brief.pdf', doc('Kestrel', 'Juniper launch', [['What it is', 'A 50 ml eau de parfum in deep green glass. It should feel clear, cool and quiet, like a forest after rain.'], ['What we need', 'One hero film of about eight seconds, one key still in 4K and a 3D bottle for the web shop.'], ['Please show', 'The thick glass, the name on the front and the cap. The name must be easy to read.'], ['Please avoid', 'Leaves, water drops and hands.']])],
	['halden-brief.pdf', doc('Halden', 'Soundbar film', [['What it is', 'A slim soundbar in dark woven fabric with metal ends.'], ['What we need', 'One film of about ten seconds and three stills for the launch page.'], ['Mood', 'A calm living room in the evening. Warm wood, soft light, nothing loud.'], ['Must show', 'The fabric up close, the metal ends and the small light.']])]
]) { await p.setContent(h); fs.writeFileSync(path.join(out, f), await p.pdf({ format: 'A4', printBackground: true })); }
await b.close();
