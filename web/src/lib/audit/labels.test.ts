import { existsSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { LABELS, RAW_KEYS, actionLabel, hasLabel } from './labels';

const CRATES = resolve(process.cwd(), '..', 'crates');

function sources(dir: string, out: string[] = []): string[] {
	for (const name of readdirSync(dir)) {
		if (name === 'target' || name === 'tests' || name === 'node_modules') continue;
		const path = join(dir, name);
		if (statSync(path).isDirectory()) sources(path, out);
		else if (path.endsWith('.rs') || path.endsWith('.sql')) out.push(path);
	}
	return out;
}

/** Dotted lowercase keys that appear right after `action` or `audit` in code that audits. */
function actionKeys(): Set<string> {
	const keys = new Set<string>();
	for (const file of sources(CRATES)) {
		const text = readFileSync(file, 'utf8');
		if (!text.includes('audit')) continue;
		for (const m of text.matchAll(/["']([a-z_]+\.[a-z_]+)["']/g)) {
			const before = text.slice(Math.max(0, m.index - 120), m.index);
			if (/action|audit/.test(before)) keys.add(m[1]);
		}
	}
	return keys;
}

describe('audit labels', () => {
	it('has a sentence for every action the crates write', () => {
		if (!existsSync(CRATES)) return; // a web-only checkout has nothing to scan
		const keys = actionKeys();
		expect(keys.size).toBeGreaterThan(50);
		const missing = [...keys].filter((k) => !hasLabel(k) && !RAW_KEYS.includes(k)).sort();
		expect(missing, `add these to LABELS in labels.ts: ${missing.join(', ')}`).toEqual([]);
	}, 60_000);

	it('labels the actions Plans 6 and 7 add', () => {
		expect(actionLabel('project.contact_set')).toBe('Changed the client contact');
		expect(actionLabel('studio_note.posted', { send_to_client: false })).toBe('Posted a studio note');
		expect(actionLabel('studio_note.posted', { send_to_client: true })).toBe(
			'Posted a studio note and sent it to the client'
		);
		for (const k of [
			'notification_prefs.updated',
			'whatsapp.opted_out',
			'whatsapp.opted_in',
			'notification.failed_permanently'
		]) {
			expect(hasLabel(k), k).toBe(true);
		}
	});

	it('tells a guest let in from someone kept on as a guest (round 4, 7.3)', () => {
		expect(actionLabel('project_member.guest_added', { user: 'u' })).toBe(
			'Let a colleague in to work on passed on comments'
		);
		expect(actionLabel('project_member.guest_added', { user: 'u', reason: 'review_work_open' })).toBe(
			'Kept on as a guest until their review work is done'
		);
	});

	it('shows an unknown action as its raw key', () => {
		expect(actionLabel('brand_new.thing')).toBe('brand_new.thing');
		expect(hasLabel('brand_new.thing')).toBe(false);
	});

	it('uses plain words: an item, never a slot', () => {
		expect(Object.values(LABELS).filter((l) => /slots?/i.test(l))).toEqual([]);
		expect(actionLabel('slot.created')).toBe('Added an item');
	});

	it('writes no label for the dropped client WhatsApp action', () => {
		expect(hasLabel('user.client_whatsapp_set')).toBe(false);
	});
});
