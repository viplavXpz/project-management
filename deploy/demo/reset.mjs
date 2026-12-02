// Back to the opening state: the golden copy of the world, moved to today. It deletes only the
// demo's own database content and bucket.
import { run, compose, sql, putCapture, mirror, healthy, today, say, quote, SERVICES } from './lib.mjs';
import { up } from './up.mjs';
import { pathToFileURL } from 'node:url';

export async function reset() {
	const t0 = Date.now();
	if (!(await up())) { const { build } = await import('./build.mjs'); await build(); }
	say('Putting the sample world back.');
	// Every second counts here: these two hold no state of their own.
	compose(['kill', 'api', 'notifier', 'watchdog', 'worker-general', 'worker-video']);
	sql('drop database if exists xperienz with (force)', 'postgres');
	sql('create database xperienz template demo_golden owner xp_migrator', 'postgres');
	sql(`select demo.shift(built_on, '${today()}', first_today, null, now() - built_at) from demo.meta; delete from app.sessions;`);
	// Sample reports for the Health page, written with the function the real backup scripts use.
	sql(`select app.ops_record_backup('base', true, 412 * 1048576::bigint, 'demo sample data'), app.ops_record_backup('dump', true, 38 * 1048576::bigint, 'demo sample data'), app.ops_record_backup('drill', true, null, 'demo sample data');
		update app.ops_backup_runs set at = now() - case kind when 'dump' then interval '5 hours' when 'base' then interval '6 hours' else interval '4 days' end; delete from app.ops_checks where not ok; select pg_switch_wal();`);
	const lines = sql("select line from demo.messages order by (line::jsonb ->> 'at')::timestamptz, n");
	const door = JSON.parse(sql('select door from demo.meta'));
	const files = mirror('demo-golden', 'demo-media');
	// The watchdog last: its first look must find everything up, or Health starts with a problem.
	compose(['up', '-d', '--no-build', ...SERVICES.filter((s) => s !== 'watchdog')]);
	await healthy(150, SERVICES.filter((s) => s !== 'watchdog'));
	compose(['up', '-d', '--no-build']);
	await files;
	await healthy();
	putCapture('messages.jsonl', lines + '\n');
	putCapture('status.json', JSON.stringify({ reset_at: new Date().toISOString(), ...door }));
	// (A Windows checkout may have given the scripts Windows line ends.)
	const bad = run('docker', ['exec', '-e', 'PGUSER=postgres', 'xperienz-demo-postgres', 'bash', '-c', "mkdir -p /tmp/checks && cd /checks && for f in check-invariants.sh invariants.sql invariants.allow; do tr -d '\r' < $f > /tmp/checks/$f; done; bash /tmp/checks/check-invariants.sh xperienz"], { ok: true });
	say(bad.status === 0 ? 'Data check: all rules hold.' : 'Data check FAILED:\n' + bad.stderr);
	say(`Ready in ${Math.round((Date.now() - t0) / 1000)} s.`);
}
if (import.meta.url === pathToFileURL(process.argv[1]).href) await reset().catch((e) => { console.error('\n  ' + e.message); process.exit(1); });
