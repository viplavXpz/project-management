/** The one line for the top of the page while the brief's files are on their way ('' when none is). */
export function sendingLine(states: string[]): string {
	const total = states.length;
	if (total === 0) return '';
	// Still on its way: anything that is not ready, failed or paused by the person.
	const onWay = states.filter((s) => s !== 'ready' && s !== 'failed' && s !== 'paused').length;
	if (onWay === 0) return '';
	const sent = states.filter((s) => s === 'ready' || s === 'processing').length;
	return `Sending the brief: ${sent} of ${total} ${total === 1 ? 'file' : 'files'}. Keep this page open.`;
}
