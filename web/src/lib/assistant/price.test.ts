import { describe, expect, it } from 'vitest';
import { GEMINI_PRICE_PER_MILLION_TOKENS_USD, aboutUsd, tokensToUsd, usdToTokens } from './price';

describe('the helper allowance as money', () => {
	it('converts both ways at the one price', () => {
		expect(GEMINI_PRICE_PER_MILLION_TOKENS_USD).toBe(0.6);
		expect(tokensToUsd(20_000_000)).toBeCloseTo(12);
		expect(usdToTokens(12)).toBe(20_000_000);
	});
	it('always says about, never exact', () => {
		expect(aboutUsd(12)).toBe('about $12');
		expect(aboutUsd(0.456)).toBe('about $0.46');
		expect(aboutUsd(0.001)).toBe('less than $0.01');
		expect(aboutUsd(0)).toBe('nothing');
		expect(aboutUsd(1234.5)).toBe('about $1,235');
	});
});
