// Starts the proof stack `xperienz-load` (idempotent): secrets, storage, the production containers,
// the studio. Nothing outside this Compose project is touched.   node deploy/load/start.mjs
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { here, secretsFile, secrets, compose, run, garage, sql, dockerReady, healthy, sleep, say, name, PRODUCT, Person } from './lib.mjs';

await dockerReady();
run(process.execPath, [path.join(here, 'secrets.mjs'), secretsFile]);
for (const i of ['postgres', 'web', 'render', 'worker', 'api']) {
	if (run('docker', ['image', 'inspect', `xperienz-load/xperienz-${i}:load`], { ok: true }).status !== 0) throw new Error(`Image xperienz-load/xperienz-${i}:load is missing: run deploy/load/build-images.sh`);
}
say('Starting storage and the database (their own volumes).');
compose(['up', '-d', '--no-build', 'garage', 'postgres']);
for (let i = 0; spawnSync('docker', ['exec', name('garage'), '/garage', 'status'], { stdio: 'ignore' }).status !== 0; i++) { if (i > 40) throw new Error('Storage did not start'); await sleep(1000); }
if (!/Current cluster layout version: [1-9]/.test(garage(['layout', 'show']).stdout)) {
	garage(['layout', 'assign', '-z', 'dc1', '-c', '40G', garage(['node', 'id', '-q']).stdout.trim().split('@')[0]]);
	garage(['layout', 'apply', '--version', '1']);
}
const s = secrets();
if (garage(['key', 'info', s.S3_KEY_ID], { ok: true }).status !== 0) garage(['key', 'import', '--yes', '-n', 'load', s.S3_KEY_ID, s.S3_SECRET]);
for (const b of ['load-media', 'load-backup']) {
	if (garage(['bucket', 'info', b], { ok: true }).status !== 0) garage(['bucket', 'create', b]);
	garage(['bucket', 'allow', '--read', '--write', '--owner', b, '--key', s.S3_KEY_ID]);
}
for (let i = 0; ; i++) { try { sql('select 1', 'postgres'); break; } catch (e) { if (i > 90) throw e; await sleep(1000); } }
say('Starting the production containers (limits from deploy/docker-compose.yml).');
compose(['up', '-d', '--no-build']);
await healthy(300, [...PRODUCT]);
const studios = sql('select count(*) from app.studios');
if (studios === '0') {
	say('First start: creating the studio.');
	compose(['run', '--rm', '--no-deps', '-T', 'bootstrap', '--studio-name', 'Xperienz', '--admin-email', 'asha@xperienz.example']);
}
const p = new Person('x', 'probe');
for (let i = 0; ; i++) { const r = await p.raw('GET', '/sign-in').catch(() => null); if (r?.status === 200) break; if (i > 60) throw new Error('The site does not answer on https://localhost:8099'); await sleep(1000); }
say('The proof stack is up: https://localhost:8099 (self-signed; this machine only).');
