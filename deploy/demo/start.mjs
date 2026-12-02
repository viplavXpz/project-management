// demo\start.cmd: starts the demo, waits until everything answers, opens the door in Chrome.
import fs from 'node:fs';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { ORIGIN, say } from './lib.mjs';
import { up } from './up.mjs';
try {
	const world = await up();
	const door = await fetch(ORIGIN + '/demo/data/status.json').then((r) => (r.ok ? r.text() : '')).catch(() => '');
	if (!world || !door.includes('reset_at')) await (await import('./reset.mjs')).reset();
	say(`The demo is ready: ${ORIGIN}/demo`);
	if (!process.argv.includes('--quiet')) {
		const chrome = [process.env.ProgramFiles, process.env['ProgramFiles(x86)'], process.env.LOCALAPPDATA].filter(Boolean).map((d) => path.join(d, 'Google', 'Chrome', 'Application', 'chrome.exe')).find((f) => fs.existsSync(f));
		const [cmd, args] = chrome ? [chrome, [ORIGIN + '/demo/']] : ['cmd', ['/c', 'start', '', ORIGIN + '/demo/']];
		spawn(cmd, args, { detached: true, stdio: 'ignore' }).unref();
	}
} catch (e) { console.error('\n  ' + e.message); process.exit(1); }
