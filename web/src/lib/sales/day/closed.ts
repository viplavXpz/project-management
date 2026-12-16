/** What Parked closes leads with: the team's own closed statuses (UX review 7.9). Pure. */

/** The closed statuses to offer, in the team's order, with the team's names; hidden ones left
 *  out. Closing picks one, and that status is the reason (owner's decision D3, 15 Dec). */
export function closedOptions(
	statuses: { code: string; label: string; lane: string; hidden: boolean; position: number }[]
): { value: string; label: string }[] {
	return statuses
		.filter((s) => s.lane === 'closed' && !s.hidden)
		.sort((a, b) => a.position - b.position)
		.map((s) => ({ value: s.code, label: s.label }));
}

/** Why a lead is in Parked, in words: "Tries ran out: 10 unanswered calls, the last on 12 Dec." */
export function parkedWhy(tries: number, lastTryAt?: string | null): string {
	const calls = tries === 1 ? '1 unanswered call' : `${tries} unanswered calls`;
	if (!lastTryAt) return `Tries ran out: ${calls}.`;
	const d = new Date(lastTryAt);
	if (Number.isNaN(d.getTime())) return `Tries ran out: ${calls}.`;
	return `Tries ran out: ${calls}, the last on ${d.toLocaleDateString('en-GB', { day: 'numeric', month: 'short' })}.`;
}
