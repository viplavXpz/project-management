/** The one set of line icons (24 x 24 path data, drawn by `Icon.svelte`, always `aria-hidden`).
 *  No emoji and no typed characters as icons anywhere: they differ per phone and font. */
export const CHEVRON_DOWN = 'M6 9l6 6 6-6';
export const CHEVRON_UP = 'M6 15l6-6 6 6';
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
export type StatusKind = 'not_started' | 'in_progress' | 'with_client' | 'done' | 'at_risk' | 'late' | 'on_hold' | 'neutral';

/** Solid shapes on a 12 x 12 grid: `line` is stroked, `fill` is filled. */
export const STATUS_SHAPE: Record<StatusKind, { line?: string; fill?: string }> = {
	not_started: { line: 'M6 1.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z' },
	in_progress: { line: 'M6 1.5a4.5 4.5 0 1 0 0 9 4.5 4.5 0 0 0 0-9z', fill: 'M6 1.5a4.5 4.5 0 0 1 0 9z' },
	with_client: { fill: 'M1 6l4.5-4v2.5H11v3H5.5V10z' },
	done: { line: 'M1.5 6.5l3 3 6-7' },
	at_risk: { fill: 'M6 1l5.5 10H.5z' },
	late: { fill: 'M1.5 1.5h9v9h-9z' },
	on_hold: { fill: 'M2.5 1.5h2.4v9H2.5zM7.1 1.5h2.4v9H7.1z' },
	neutral: {}
};

export const STATUS_TEXT: Record<StatusKind, string> = {
	not_started: 'Not started',
	in_progress: 'In progress',
	with_client: 'With client',
	done: 'Done',
	at_risk: 'At risk',
	late: 'Late',
	on_hold: 'On hold',
	neutral: ''
};

/** The colour family of a state, for the pill and for anything that must match it. */
export type StatusTone = 'red' | 'amber' | 'blue' | 'green' | 'grey';

export function statusTone(kind: StatusKind): StatusTone {
	switch (kind) {
		case 'late':
			return 'red';
		case 'at_risk':
		case 'on_hold':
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

// ---- The shell's icons (UI redesign Part 1; names as `lib/shell/items.ts` gives them) --------
export const HOME = 'M5 12H3l9-9 9 9h-2M5 12v7a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-7M9 21v-6a2 2 0 0 1 2-2h2a2 2 0 0 1 2 2v6';
export const FOLDER = 'M5 4h4l3 3h7a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2';
export const CHECKLIST = 'M9.6 20H7a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2h8a2 2 0 0 1 2 2v8M14 19l2 2 4-4M9 8h4M9 12h2';
export const PHONE = 'M5 4h4l2 5-2.5 1.5a11 11 0 0 0 5 5L15 13l5 2v4a2 2 0 0 1-2 2A16 16 0 0 1 3 6a2 2 0 0 1 2-2';
export const PHONE_CALL = `${PHONE}M15 7a2 2 0 0 1 2 2M15 3a6 6 0 0 1 6 6`;
export const INBOX = 'M4 6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2zM4 13h3l3 3h4l3-3h3';
export const USERS = 'M5 7a4 4 0 1 0 8 0 4 4 0 1 0-8 0M3 21v-2a4 4 0 0 1 4-4h4a4 4 0 0 1 4 4v2M16 3.1a4 4 0 0 1 0 7.8M21 21v-2a4 4 0 0 0-3-3.9';
export const USERS_GROUP =
	'M10 13a2 2 0 1 0 4 0 2 2 0 0 0-4 0M8 21v-1a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v1M15 5a2 2 0 1 0 4 0 2 2 0 0 0-4 0M17 10h2a2 2 0 0 1 2 2v1M5 5a2 2 0 1 0 4 0 2 2 0 0 0-4 0M3 13v-1a2 2 0 0 1 2-2h2';
export const BUILDING = 'M3 21h18M9 8h1M9 12h1M9 16h1M14 8h1M14 12h1M14 16h1M5 21V5a2 2 0 0 1 2-2h10a2 2 0 0 1 2 2v16';
export const CHART_BAR = 'M3 13h6v7H3zM9 4h6v16H9zM15 9h6v11h-6zM3 20h18';
export const PLAYER_PAUSE = 'M6 5h4v14H6zM14 5h4v14h-4z';
export const MAIL = 'M3 7a2 2 0 0 1 2-2h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM3 7l9 6 9-6';
export const SHIELD = 'M12 3a12 12 0 0 0 8.5 3A12 12 0 0 1 12 21 12 12 0 0 1 3.5 6 12 12 0 0 0 12 3';
export const SUN = 'M8 12a4 4 0 1 0 8 0 4 4 0 1 0-8 0M3 12h1M12 3v1M20 12h1M12 20v1M5.6 5.6l.7.7M18.4 5.6l-.7.7M17.7 17.7l.7.7M6.3 17.7l-.7.7';
export const MESSAGE = 'M8 9h8M8 13h6M18 4a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3h-5l-5 3v-3H6a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3z';
export const TEMPLATE = 'M4 4h16v4H4zM4 12h6v8H4zM14 12h6M14 16h6M14 20h6';
export const LAYOUT_BOARD = 'M4 4h16v16H4zM4 9h8M12 15h8M12 4v16';
export const FLAG = 'M5 5a5 5 0 0 1 7 0 5 5 0 0 0 7 0v9a5 5 0 0 1-7 0 5 5 0 0 0-7 0zM5 21v-7';
export const HEART_RATE = 'M3 12h4.5L9 6l4 12 2-9 1.5 3H21';
export const SPARKLES =
	'M16 18a2 2 0 0 1 2 2 2 2 0 0 1 2-2 2 2 0 0 1-2-2 2 2 0 0 1-2 2zM16 6a2 2 0 0 1 2 2 2 2 0 0 1 2-2 2 2 0 0 1-2-2 2 2 0 0 1-2 2zM9 18a6 6 0 0 1 6-6 6 6 0 0 1-6-6 6 6 0 0 1-6 6 6 6 0 0 1 6 6';
export const HISTORY = 'M12 8v4l2 2M3.05 11a9 9 0 1 1 .5 4M3 20v-5h5';
export const LIST_CHECK = 'M3.5 5.5L5 7l2.5-2.5M3.5 11.5L5 13l2.5-2.5M3.5 17.5L5 19l2.5-2.5M11 6h9M11 12h9M11 18h9';
export const SETTINGS =
	'M10.3 4.3c.4-1.8 2.9-1.8 3.4 0a1.7 1.7 0 0 0 2.6 1.1c1.5-.9 3.3.8 2.4 2.4a1.7 1.7 0 0 0 1 2.5c1.8.4 1.8 2.9 0 3.4a1.7 1.7 0 0 0-1 2.6c.9 1.5-.8 3.3-2.4 2.4a1.7 1.7 0 0 0-2.6 1c-.4 1.8-2.9 1.8-3.4 0a1.7 1.7 0 0 0-2.6-1c-1.5.9-3.3-.8-2.4-2.4a1.7 1.7 0 0 0-1-2.6c-1.8-.4-1.8-2.9 0-3.4a1.7 1.7 0 0 0 1-2.6c-.9-1.5.8-3.3 2.4-2.4 1 .6 2.3.1 2.6-1.1zM9 12a3 3 0 1 0 6 0 3 3 0 0 0-6 0';
/** Three sliders: "how I'm told" (Settings > Notification settings), not the bell (the alerts list). */
export const SLIDERS = 'M4 21v-7M4 10V3M12 21v-9M12 8V3M20 21v-5M20 12V3M1 14h6M9 8h6M17 16h6';
export const MENU = 'M4 6h16M4 12h16M4 18h16';
/** The fold button: the sidebar's edge, an arrow pointing the way it goes. */
export const SIDEBAR_FOLD = 'M4 6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2zM9 4v16M16 10l-2 2 2 2';
export const SIDEBAR_OPEN = 'M4 6a2 2 0 0 1 2-2h12a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2zM9 4v16M14 10l2 2-2 2';

/** The menus' icons by the names `lib/shell/items.ts` gives its items; `settings` for any other. */
export const NAV_ICONS: Record<string, string> = {
	home: HOME,
	folder: FOLDER,
	calendar: CALENDAR,
	checklist: CHECKLIST,
	'phone-call': PHONE_CALL,
	inbox: INBOX,
	users: USERS,
	building: BUILDING,
	'chart-bar': CHART_BAR,
	'users-group': USERS_GROUP,
	upload: UPLOAD,
	'player-pause': PLAYER_PAUSE,
	bell: BELL,
	sliders: SLIDERS,
	mail: MAIL,
	shield: SHIELD,
	list: LIST,
	sun: SUN,
	phone: PHONE,
	message: MESSAGE,
	template: TEMPLATE,
	'layout-board': LAYOUT_BOARD,
	flag: FLAG,
	'heart-rate': HEART_RATE,
	sparkles: SPARKLES,
	history: HISTORY,
	'list-check': LIST_CHECK,
	settings: SETTINGS,
	'arrow-left': BACK,
	search: SEARCH
};

export const navIcon = (name: string): string => NAV_ICONS[name] ?? SETTINGS;
