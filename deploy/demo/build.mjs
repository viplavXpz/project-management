// Builds the sample world from nothing and keeps a golden copy of it (about five minutes). Needed
// once, and again when the product's code changes. reset.mjs brings the golden copy back.
import { compose, sql, quote, putCapture, objects, s3, mirror, healthy, today, say } from './lib.mjs';
import { Clock, ownTimeZones } from './engine.mjs';
import fs from 'node:fs';
import path from 'node:path';
import { here } from './lib.mjs';

export async function build() {
	const t0 = Date.now();
	say('Building the sample world (about five minutes).');
	compose(['stop', 'api', 'notifier', 'watchdog', 'worker-general', 'worker-video']);
	sql('drop database if exists demo_golden with (force)', 'postgres');
	sql('drop database if exists xperienz with (force)', 'postgres');
	sql('create database xperienz owner xp_migrator', 'postgres');
	compose(['run', '--rm', '--no-deps', '-T', 'api', 'xp-demo', 'migrate']);
	sql(fs.readFileSync(path.join(here, 'shift.sql'), 'utf8') + 'create table demo.messages (n int primary key, line text);');
	compose(['up', '-d', '--no-build']);
	await healthy();
	for (const b of ['demo-media', 'demo-golden']) for (const k of (await objects(b)).keys()) await s3('DELETE', `/${b}/${k}`);
	putCapture('messages.jsonl', '');
	putCapture('status.json', '');
	const { steps, door } = await import('./world.mjs');
	const clock = new Clock();
	await clock.run(steps);
	ownTimeZones();
	// "Last here" is kept per visit, at most once in a while: put it at what each person did last.
	sql(`update app.users u set last_active_at = greatest((select max(created_at) from app.audit_events where actor_user_id = u.id), (select max(created_at) from app.comments where author_id = u.id)) where status = 'active' and last_active_at is not null`);
	sql('delete from app.sessions; delete from app.otp_challenges; delete from app.otp_send_log; delete from app.invite_throttle_log');
	compose(['stop', 'api', 'notifier', 'watchdog', 'worker-general', 'worker-video']);
	// Sign-in codes of the past are noise.
	sql(`delete from demo.messages where line ~* '(verification|sign-in) code|xp_sign_in_code';
		create table demo.meta (door jsonb, built_on date, built_at timestamptz, first_today timestamptz);
		insert into demo.meta values (${quote(JSON.stringify(door()))}::jsonb, '${clock.now}', now(), ${quote(clock.firstToday.toISOString())});`);
	sql('create database demo_golden template xperienz owner xp_migrator', 'postgres');
	compose(['up', '-d', '--no-build']);
	await healthy();
	await mirror('demo-media', 'demo-golden');
	say(`World built in ${Math.round((Date.now() - t0) / 1000)} s (${today()}).`);
}
if (process.argv[1]?.endsWith('build.mjs')) await build();
