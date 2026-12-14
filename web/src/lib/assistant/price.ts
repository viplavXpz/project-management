/**
 * The helper's allowance is counted in Gemini tokens but shown as approximate money, because an
 * admin can judge a dollar figure and not a token count. One place for the price.
 */

/**
 * What one million tokens cost, in US dollars: a blended estimate for the Gemini 2.5 Flash model
 * (input and output priced differently; the helper mostly sends input). It is an estimate, not
 * an invoice: show it as "about $X" and never as exact. Update it here when the model or
 * Google's price changes.
 */
export const GEMINI_PRICE_PER_MILLION_TOKENS_USD = 0.6;

/** The dollars `tokens` cost, at the estimate. */
export function tokensToUsd(tokens: number): number {
	return (tokens / 1_000_000) * GEMINI_PRICE_PER_MILLION_TOKENS_USD;
}

/** The tokens `usd` buys, at the estimate (a whole number). */
export function usdToTokens(usd: number): number {
	return Math.round((usd / GEMINI_PRICE_PER_MILLION_TOKENS_USD) * 1_000_000);
}

/** "about $12", "about $0.45", "less than $0.01", or "nothing" for none. */
export function aboutUsd(usd: number): string {
	if (usd <= 0) return 'nothing';
	if (usd < 0.005) return 'less than $0.01';
	const rounded = usd >= 100 ? Math.round(usd) : Math.round(usd * 100) / 100;
	return `about $${rounded.toLocaleString('en-US', { maximumFractionDigits: 2 })}`;
}

/** "$0", "$0.45", "$12": a figure to read next to a limit, never "nothing" or "about". */
export function moneyText(usd: number): string {
	if (usd <= 0) return '$0';
	if (usd < 0.01) return 'under $0.01';
	const rounded = usd >= 100 ? Math.round(usd) : Math.round(usd * 100) / 100;
	return `$${rounded.toLocaleString('en-US', { maximumFractionDigits: 2 })}`;
}
