// Stops the proof stack (keeps its volumes and images):  node deploy/load/stop.mjs
// With --remove: also deletes ITS OWN containers, volumes and images (project xperienz-load,
// images xperienz-load/*), nothing else.
import { compose, run, say } from './lib.mjs';
if (process.argv.includes('--remove')) {
	compose(['down', '--volumes', '--remove-orphans']);
	for (const i of ['postgres', 'web', 'render', 'worker', 'api']) run('docker', ['image', 'rm', `xperienz-load/xperienz-${i}:load`], { ok: true });
	say('The proof stack, its volumes and its images are removed.');
} else {
	compose(['stop']);
	say('Stopped. node deploy/load/start.mjs starts it again with the same data.');
}
