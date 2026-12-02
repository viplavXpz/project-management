// Builds the demo's images from this checkout, one at a time (after a product change):
//   node images.mjs            then  node build.mjs  and  demo\reset.cmd
import path from 'node:path';
import { run, repo, say } from './lib.mjs';
const only = process.argv.slice(2);
for (const [tag, file, ctx = repo] of [
	['xperienz-demo-postgres', 'deploy/postgres.Dockerfile', path.join(repo, 'deploy')],
	['xperienz-demo-web-product', 'deploy/web.Dockerfile'],
	['xperienz-demo-web', 'deploy/demo/web.Dockerfile'],
	['xperienz-demo-render', 'deploy/render.Dockerfile'],
	['xperienz-demo-worker', 'deploy/worker.Dockerfile'],
	['xperienz-demo-api', 'deploy/demo/api.Dockerfile']
]) {
	if (only.length && !only.some((o) => tag.includes(o))) continue;
	const t = Date.now();
	run('docker', ['build', '-q', '-f', path.join(repo, file), '-t', tag, ctx]);
	say(`${tag}: ${Math.round((Date.now() - t) / 1000)} s`);
}
