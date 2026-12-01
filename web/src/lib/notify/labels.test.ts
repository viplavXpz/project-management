import { describe, expect, it } from 'vitest';
import api from '$lib/api/openapi.json';
import { CATEGORIES, CATEGORY_KEYS, ago, bellCount, bellLabel, categoriesFor, categoryLabel, switchLabel } from './labels';

const apiKeys: string[] = (api as unknown as { components: { schemas: { Category: { enum: string[] } } } }).components
	.schemas.Category.enum;

describe('category labels', () => {
	it('has a label and a description for every category key the API knows', () => {
		for (const key of apiKeys) {
			const c = (CATEGORIES as Record<string, { label: string; description: string }>)[key];
			expect(c, key).toBeTruthy();
			expect(c.label.length, key).toBeGreaterThan(0);
			expect(c.description.length, key).toBeGreaterThan(0);
		}
	});
	it('has no label for a key the API does not know', () => {
		expect([...CATEGORY_KEYS].sort()).toEqual([...apiKeys].sort());
	});
	it('splits the keys by side', () => {
		expect(categoriesFor('client')).toContain('reviews');
		expect(categoriesFor('client')).not.toContain('feedback');
		expect(categoriesFor('studio')).toContain('digest');
	});
	it('names the test message', () => {
		expect(categoryLabel(undefined)).toBe('Test message');
		expect(categoryLabel('reviews')).toBe('Reviews');
	});
});

describe('switch and bell wording', () => {
	it('names a switch by channel and category', () => {
		expect(switchLabel('email', 'reviews')).toBe('Email for Reviews');
		expect(switchLabel('whatsapp', 'recorded_for_you')).toBe('WhatsApp for Decisions recorded for you');
	});
	it('says how many are unread and caps the badge at 99+', () => {
		expect(bellLabel(0)).toBe('Notifications');
		expect(bellLabel(3)).toBe('Notifications, 3 unread');
		expect(bellCount(7)).toBe('7');
		expect(bellCount(99)).toBe('99');
		expect(bellCount(100)).toBe('99+');
	});
});

describe('ago', () => {
	const now = new Date('2026-12-05T10:00:00Z');
	it('uses minutes, hours, then the day', () => {
		expect(ago('2026-12-05T09:59:50Z', now)).toBe('just now');
		expect(ago('2026-12-05T09:55:00Z', now)).toBe('5 min ago');
		expect(ago('2026-12-05T07:00:00Z', now)).toBe('3 h ago');
		expect(ago('2026-12-02T07:00:00Z', now, 'Asia/Kolkata')).toBe('2 Dec');
	});
});
