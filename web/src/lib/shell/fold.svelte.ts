/**
 * Whether the sidebar is folded to its 64 px rail (spec Part 1): by the person's choice, kept in
 * this browser (`localStorage['xp.sidebar.folded']`), and by itself under 1,200 px, beside an
 * open side panel under 1,440 px and in the calling layout under 1,500 px. A fold made by itself
 * ends with its reason; the person's own fold stays until they open it.
 */

export const FOLD_KEY = 'xp.sidebar.folded';
export const FOLD_UNDER = 1200;
export const PANEL_FOLD_UNDER = 1440;
export const CALLING_FOLD_UNDER = 1500;

type Store = Pick<Storage, 'getItem' | 'setItem'> | null;

export interface FoldReasons {
	/** A side panel (project details, versions, clients) is open: `html[data-side-panel]`. */
	panelOpen?: boolean;
	/** The calling layout is on. */
	calling?: boolean;
}

/** The calling layout's queue column is open beside the lead (Task F3): set by whoever shows the
 *  column, read by the app layout's `fold.watch`. The 1,500 px rule itself is `foldsByItself`
 *  only. */
export const callingLayout = $state({ open: false });

/** Whether the window folds the sidebar by itself. */
export function foldsByItself(width: number, { panelOpen = false, calling = false }: FoldReasons = {}): boolean {
	return width < FOLD_UNDER || (panelOpen && width < PANEL_FOLD_UNDER) || (calling && width < CALLING_FOLD_UNDER);
}

export class Fold {
	/** The person's choice (kept). */
	#chosen = $state(false);
	/** The window folds it by itself now. */
	#auto = $state(false);
	/** Opened with the button while the window folds it: until the reason changes. */
	#opened = $state(false);
	#store: Store;

	constructor(store: Store) {
		this.#store = store;
		try {
			this.#chosen = store?.getItem(FOLD_KEY) === 'true';
		} catch {
			// Storage refused (a locked-down browser): open.
		}
	}

	get folded(): boolean {
		return this.#chosen || (this.#auto && !this.#opened);
	}

	/** The fold button. Opening clears the person's fold; folding while the window would fold it
	 *  anyway changes nothing kept. */
	toggle() {
		if (this.folded) {
			if (this.#chosen) this.#choose(false);
			if (this.#auto) this.#opened = true;
		} else if (this.#auto) {
			this.#opened = false;
		} else {
			this.#choose(true);
		}
	}

	/** The window's width and the reasons to fold now; call it when any of them changes. */
	watch(width: number, reasons: FoldReasons = {}) {
		const auto = foldsByItself(width, reasons);
		if (auto === this.#auto) return;
		this.#auto = auto;
		this.#opened = false;
	}

	#choose(folded: boolean) {
		this.#chosen = folded;
		try {
			this.#store?.setItem(FOLD_KEY, String(folded));
		} catch {
			// Not kept: it still folds for this page.
		}
	}
}

function storage(): Store {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

/** The sidebar of this tab. */
export const fold = new Fold(storage());
