// Command-line wrapper around the Khronos glTF validator (the npm package has no CLI).
//
//   gltf-validator --version        prints the validator version
//   gltf-validator <file.glb>       prints the validation report as JSON on stdout, exit 0
//
// The report's `issues.numErrors` decides whether a model is accepted (D17); this wrapper only
// produces it. External resources are refused: a GLB must be self-contained. Exit 2 on a usage
// or read error (the message goes to stderr).
import { readFile } from 'node:fs/promises';
import validator from 'gltf-validator';

const args = process.argv.slice(2);
if (args.length === 1 && args[0] === '--version') {
	console.log(`gltf-validator ${validator.version()}`);
	process.exit(0);
}
if (args.length !== 1 || args[0].startsWith('-')) {
	console.error('usage: gltf-validator <file.glb> | --version');
	process.exit(2);
}

try {
	const bytes = new Uint8Array(await readFile(args[0]));
	const report = await validator.validateBytes(bytes, {
		maxIssues: 200,
		externalResourceFunction: (uri) => Promise.reject(new Error(`external resource refused: ${uri}`))
	});
	process.stdout.write(JSON.stringify(report));
	process.exit(0);
} catch (err) {
	console.error(`gltf-validator: ${err instanceof Error ? err.message : String(err)}`);
	process.exit(2);
}
