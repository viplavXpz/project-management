// Starts the demo stack and prepares its storage and database (safe to run any time).
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { here, secretsFile, secrets, compose, run, garage, sql, dockerReady, healthy, sleep, say, ORIGIN } from './lib.mjs';

/** `true` when a demo world (the golden copy) is already there. */
export async function up() {
	await dockerReady();
	run(process.execPath, [path.join(here, 'secrets.mjs'), secretsFile]);
	say('Starting the demo. The real site is not touched.');
	compose(['up', '-d', '--no-build', 'postgres', 'garage']);
	for (let i = 0; spawnSync('docker', ['exec', 'xperienz-demo-garage', '/garage', 'status'], { stdio: 'ignore' }).status !== 0; i++) { if (i > 40) throw new Error('Storage did not start: docker logs xperienz-demo-garage'); await sleep(1000); }
	if (!/Current cluster layout version: [1-9]/.test(garage(['layout', 'show']).stdout)) {
		garage(['layout', 'assign', '-z', 'dc1', '-c', '20G', garage(['node', 'id', '-q']).stdout.trim().split('@')[0]]);
		garage(['layout', 'apply', '--version', '1']);
	}
	const s = secrets();
	if (garage(['key', 'info', s.S3_KEY_ID], { ok: true }).status !== 0) garage(['key', 'import', '--yes', '-n', 'demo', s.S3_KEY_ID, s.S3_SECRET]);
	for (const b of ['demo-media', 'demo-golden']) {
		if (garage(['bucket', 'info', b], { ok: true }).status !== 0) garage(['bucket', 'create', b]);
		garage(['bucket', 'allow', '--read', '--write', '--owner', b, '--key', s.S3_KEY_ID]);
	}
	for (let i = 0; ; i++) { try { sql('select 1'); break; } catch (e) { if (i > 60) throw e; await sleep(1000); } }
	compose(['run', '--rm', '--no-deps', '-T', 'api', 'xp-demo', 'migrate']);
	compose(['run', '--rm', '--no-deps', '-T', 'api', 'xp-demo', 'bucket', ORIGIN]);
	compose(['up', '-d', '--no-build']);
	await healthy();
	return sql("select count(*) from pg_database where datname = 'demo_golden'", 'postgres') === '1';
}
