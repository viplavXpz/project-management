/** Words of the Today page (design §7.1). */

/** "18 of 50 called today"; at the target, "50 of 50 called today. Target reached." */
export function headerLine(called: number, target: number): string {
	const line = `${called} of ${target} called today`;
	return called >= target ? `${line}. Target reached.` : line;
}

/** The banner when the sales lead looks at a rep's day: "You are viewing Asha's day". */
export function viewingLine(name: string): string {
	const first = name.trim().split(/\s+/)[0] || name;
	return `You are viewing ${first}'s day`;
}

type Listed = { sections: { total: number; items: { person_id: string }[] }[]; target: number };

/** The first person to call ("Start calling"), or null when the day is empty. */
export function firstPerson(today: Listed): string | null {
	for (const s of today.sections) if (s.items.length) return s.items[0].person_id;
	return null;
}

/** Fewer people on the list than the target: time to ask for fresh leads. */
export function isShort(today: Listed): boolean {
	return today.sections.reduce((n, s) => n + s.total, 0) < today.target;
}
