// Writes the demo stack's generated secrets to <file> once (node secrets.mjs <file>). The file is
// never committed and an existing one is never replaced (the database keeps its passwords).
import fs from 'node:fs';
import { randomBytes } from 'node:crypto';
const file = process.argv[2];
if (fs.existsSync(file)) process.exit(0);
const hex = (n) => randomBytes(n).toString('hex');
const v = {
	POSTGRES_PASSWORD: hex(24), MIGRATOR_DB_PASSWORD: hex(24), APP_DB_PASSWORD: hex(24), WORKER_DB_PASSWORD: hex(24),
	NOTIFIER_DB_PASSWORD: hex(24), WATCHDOG_DB_PASSWORD: hex(24), OTP_HMAC_SECRET: hex(32), NOTIFY_UNSUBSCRIBE_SECRET: hex(32),
	RENDER_SECRET: hex(32), GARAGE_RPC_SECRET: hex(32), GARAGE_ADMIN_TOKEN: hex(32), S3_KEY_ID: 'GK' + hex(12), S3_SECRET: hex(32)
};
fs.writeFileSync(file, '# Demo stack only. Generated; keep it with the demo volumes.\n' + Object.entries(v).map(([k, x]) => `${k}=${x}\n`).join(''), { mode: 0o600 });
console.log('Demo secrets created.');
