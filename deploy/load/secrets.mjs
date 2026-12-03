// Writes the proof stack's generated secrets once (node secrets.mjs <file>). The file is git-ignored
// and an existing one is never replaced (the database keeps its passwords). Test values only.
import fs from 'node:fs';
import { randomBytes } from 'node:crypto';
const file = process.argv[2];
if (fs.existsSync(file)) process.exit(0);
const hex = (n) => randomBytes(n).toString('hex');
const keyId = 'GK' + hex(12), secret = hex(32);
const v = {
	POSTGRES_PASSWORD: hex(24), MIGRATOR_DB_PASSWORD: hex(24), APP_DB_PASSWORD: hex(24), WORKER_DB_PASSWORD: hex(24),
	NOTIFIER_DB_PASSWORD: hex(24), WATCHDOG_DB_PASSWORD: hex(24), OTP_HMAC_SECRET: hex(32), NOTIFY_UNSUBSCRIBE_SECRET: hex(32),
	RENDER_SECRET: hex(32), WALG_LIBSODIUM_KEY: hex(32), GARAGE_RPC_SECRET: hex(32), GARAGE_ADMIN_TOKEN: hex(32),
	S3_KEY_ID: keyId, S3_SECRET: secret,
	// The compose file's own names, pointed at this stack.
	APP_HOST: 'localhost:8099', ACME_EMAIL: 'load-test@localhost.invalid',
	GOOGLE_CLIENT_ID: 'load', GOOGLE_CLIENT_SECRET: 'load', GOOGLE_WORKSPACE_DOMAIN: 'xperienz.example',
	STORAGE_ENDPOINT: 'http://garage:3900', STORAGE_PUBLIC_ENDPOINT: 'http://127.0.0.1:8098', STORAGE_REGION: 'garage',
	STORAGE_BUCKET: 'load-media', STORAGE_ACCESS_KEY_ID: keyId, STORAGE_SECRET_ACCESS_KEY: secret, CSP_ALLOW_HTTP_STORAGE: '1',
	BACKUP_S3_BUCKET: 'load-backup', BACKUP_S3_ENDPOINT: 'http://garage:3900', BACKUP_S3_ACCESS_KEY_ID: keyId, BACKUP_S3_SECRET_ACCESS_KEY: secret,
	WATCHDOG_EXPECT_BACKUPS: 'off',
	EMAIL_PROVIDER: 'capture', WHATSAPP_PROVIDER: 'fake', ALLOW_FAKE_PROVIDERS: '1', NOTIFY_EMAIL: 'on', NOTIFY_WHATSAPP: 'off',
	XP_REGISTRY: 'xperienz-load/', XP_IMAGE_TAG: 'load', XP_POSTGRES_TAG: 'load'
};
fs.writeFileSync(file, '# Proof stack xperienz-load only. Generated; never commit; keep it with the stack volumes.\n' + Object.entries(v).map(([k, x]) => `${k}=${x}\n`).join(''), { mode: 0o600 });
console.log('Secrets created.');
