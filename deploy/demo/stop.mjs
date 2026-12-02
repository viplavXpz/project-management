// demo\stop.cmd: stops the demo's containers. Nothing is deleted; start.cmd brings it back.
import { compose, say } from './lib.mjs';
try { compose(['stop']); say('The demo is stopped. Its data is kept.'); } catch (e) { console.error('\n  ' + e.message); process.exit(1); }
