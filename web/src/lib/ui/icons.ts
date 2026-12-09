/** The one set of line icons (24 x 24 path data, drawn by `Icon.svelte`, always `aria-hidden`).
 *  No emoji and no typed characters as icons anywhere: they differ per phone and font. */
export const CHEVRON_DOWN = 'M6 9l6 6 6-6';
export const CHEVRON_LEFT = 'M15 6l-6 6 6 6';
export const CHEVRON_RIGHT = 'M9 6l6 6-6 6';
export const BACK = 'M20 12H5M11 6l-6 6 6 6';
export const CHECK = 'M5 12l5 5 9-10';
export const CLOSE = 'M6 6l12 12M18 6L6 18';
export const PLUS = 'M12 5v14M5 12h14';
export const MORE = 'M5 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2zM12 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2zM19 11a1 1 0 1 0 0 2 1 1 0 0 0 0-2z';
export const BELL = 'M6 16v-5a6 6 0 0 1 12 0v5l2 2H4zM10 21h4';
export const SEARCH = 'M11 4a7 7 0 1 0 0 14 7 7 0 0 0 0-14zM16 16l4.5 4.5';
export const CALENDAR = 'M7 3v3M17 3v3M4 9h16M5 5h14a1 1 0 0 1 1 1v13a1 1 0 0 1-1 1H5a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1z';
export const DOWNLOAD = 'M12 4v11M7 11l5 5 5-5M5 20h14';
export const UPLOAD = 'M12 16V5M7 9l5-5 5 5M5 20h14';
export const PLAY = 'M8 5l11 7-11 7z';
export const PAUSE = 'M8 5v14M16 5v14';
export const FULLSCREEN = 'M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5';
export const COMPARE = 'M12 3v18M4 6h5v12H4zM15 6h5v12h-5z';
export const LIST = 'M9 6h11M9 12h11M9 18h11M4.5 6h.01M4.5 12h.01M4.5 18h.01';
export const DIAMOND = 'M12 3l8 9-8 9-8-9z';
export const HOURGLASS = 'M6 3h12M6 21h12M7 3c0 5 5 6 5 9s-5 4-5 9M17 3c0 5-5 6-5 9s5 4 5 9';
export const ARROW_RIGHT = 'M4 12h15M13 6l6 6-6 6';
export const INFO = 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM12 11v6M12 7.5v.01';

/** The states a thing can be in. Each (but `neutral`, a plain grey label) has its own shape, so colour is never the only signal. */
export type StatusKind = 'not_started' | 'in_progress' | 'with_client' | 'done' | 'at_risk' | 'late' | 'neutral';

/** Solid shapes on a 12 x 12 grid: `line` is stroked, `fill` is filled. */
export const STATUS_SHAPE: Record<StatusKind, { line?: string; fill?: string }> = {
	not_started: { line: 'M6 1.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z' },
	in_progress: { line: 'M6 1.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z', fill: 'M6 1.5a4.5 4.5 0 0 1 0 9z' },
	with_client: { fill: 'M1 6l4.5-4v2.5H11v3H5.5V10z' },
	done: { line: 'M1.5 6.5l3 3 6-7' },
	at_risk: { fill: 'M6 1l5.5 10H.5z' },
	late: { fill: 'M1.5 1.5h9v9h-9z' },
	neutral: {}
};

export const STATUS_TEXT: Record<StatusKind, string> = {
	not_started: 'Not started',
	in_progress: 'In progress',
	with_client: 'With client',
	done: 'Done',
	at_risk: 'At risk',
	late: 'Late',
	neutral: ''
};

/** The colour family of a state, for the pill and for anything that must match it. */
export type StatusTone = 'red' | 'amber' | 'blue' | 'green' | 'grey';

export function statusTone(kind: StatusKind): StatusTone {
	switch (kind) {
		case 'late':
			return 'red';
		case 'at_risk':
			return 'amber';
		case 'with_client':
		case 'in_progress':
			return 'blue';
		case 'done':
			return 'green';
		default:
			return 'grey';
	}
}
export const WARNING = 'M12 4l9 16H3zM12 10v5M12 17.5v.01';
/** A speech bubble: the AI helper's Ask button where there is no room for its word. */
export const ASK = 'M4 5h16v11H9l-5 4z';
