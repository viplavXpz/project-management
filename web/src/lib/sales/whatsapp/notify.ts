/**
 * What the Inbox tells the rep when something new comes in (design §8.6, old decision D-005:
 * a notification never carries a name or any of the message).
 */

/** The page title while something waits in the Inbox: the count in front of the page's own title
 *  ("(2) Meena Iyer · Sales"), never instead of it (review 5.2, WCAG 2.4.2). A count already in
 *  front is replaced; 0 leaves the page's own title. */
export function inboxTitle(count: number, title: string): string {
	const base = title.replace(/^\(\d+\) /, '');
	return count > 0 ? `(${count}) ${base}` : base;
}

export type ReplyNotice =
	| { via: 'toast'; text: string }
	| { via: 'browser'; title: string; body: string };

/** Something new arrived when the count went up. In front: a toast. In a background tab: a
 *  browser notification, when the rep allowed them. Nothing else. */
export function replyNotice(o: {
	previous: number;
	count: number;
	visible: boolean;
	permission: 'granted' | 'denied' | 'default' | 'unsupported';
}): ReplyNotice | null {
	if (o.count <= o.previous) return null;
	if (o.visible) return { via: 'toast', text: 'New reply in your Inbox.' };
	if (o.permission !== 'granted') return null;
	return { via: 'browser', title: 'Inbox · New reply', body: o.count === 1 ? '1 is waiting.' : `${o.count} are waiting.` };
}
