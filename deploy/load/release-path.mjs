// Release path on this stack: press one share, then run deploy/lib/shares.sh end_waiting_shares
// against the stack's database while the share waits. Expects: the row ends, the version is printed
// in the list, it stays unshared and the client sees nothing.   node deploy/load/release-path.mjs
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { Person, upload, ready, sql, quote, say, out, repo, here, secretsFile, PROJECT } from './lib.mjs';

const world = JSON.parse(fs.readFileSync(path.join(out, 'world.json'), 'utf8'));
const pr = world.projects[0];
const lena = await new Person('lena@xperienz.example', 'Lena').signIn();
const client = await new Person(pr.people[0], 'client').signIn();
const mid = sql(`select id from app.milestones where project_id = ${quote(pr.id)} and kind = 'review' order by planned_start limit 1`);
const v = await lena.post(`/api/projects/${pr.id}/versions`, { milestone_id: mid, kind: 'review' });
const up = await upload(lena, pr.id, 'tove-jar-v3.png', { version: v.id, slot_name: 'Release path' });
await ready([up]);
const r = await lena.raw('POST', `/api/projects/${pr.id}/versions/${v.id}/share`, {});
say(`share pressed: ${r.status} ${r.body.toString().slice(0, 150)}`);
const before = sql(`select count(*) from app.pending_shares where version_id = ${quote(v.id)}`);
const files = [`${repo}/deploy/docker-compose.yml`, `${here}/docker-compose.load.yml`].map((f) => `-f '${f}'`).join(' ');
const script = `compose=(docker compose -p ${PROJECT} --env-file '${secretsFile}' ${files}); source '${repo}/deploy/lib/shares.sh'; end_waiting_shares; echo "exit=$?"`;
const b = spawnSync('bash', ['-c', script], { encoding: 'utf8' });
console.log(b.stdout, b.stderr);
const after = sql(`select count(*) from app.pending_shares where version_id = ${quote(v.id)}`);
const vis = sql(`select visibility || ' ' || coalesce(shared_at::text, '-') from app.versions where id = ${quote(v.id)}`);
const list = await client.get(`/api/projects/${pr.id}/versions`);
const ids = JSON.stringify(list);
const clientSees = ids.includes(v.id);
const own = await client.get(`/api/projects/${pr.id}/versions/${v.id}`, { ok: false });
console.log(JSON.stringify({ rowBefore: before, rowAfter: after, visibility: vis, listedInOutput: b.stdout.includes(v.id), clientListSees: clientSees, clientDirectStatus: own._status }));
