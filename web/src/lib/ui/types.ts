/** Shared types of the UI kit's wrappers. */

/** An option of `Select` and `Combobox`. */
export interface Option {
	/** What is stored and submitted. */
	value: string;
	/** What the person reads (and what the list filters on). */
	label: string;
	/** A smaller second line under the label (an email under a name). Also searched by `Combobox`. */
	hint?: string;
	disabled?: boolean;
}

/** One entry of a `Menu`: an action, or a separator line. */
export type MenuEntry =
	| {
			type?: 'item';
			label: string;
			/** Runs when the item is chosen (click, Enter, Space). */
			onselect?: () => void;
			/** Navigates instead of running code (rendered as a link). */
			href?: string;
			/** Red text: an action that deletes or cannot be undone. */
			danger?: boolean;
			disabled?: boolean;
	  }
	/** Plain text: whose menu this is. */
	| { type: 'label'; label: string }
	| { type: 'separator' };

/** One tab of `Tabs`. */
export interface TabItem {
	value: string;
	label: string;
	disabled?: boolean;
}

/** A range of studio days for `DateRangePicker`: `YYYY-MM-DD` each, '' when not chosen. */
export interface DayRange {
	start: string;
	end: string;
}

/** One thing to press, drawn by `ActionButton` in NowBlock, ActionBar, ListRow and EmptyState.
 *  Give `href` (a link) or `onclick` (a button). */
export interface Action {
	/** Verb plus object, three words at most ("Send 3 comments"). */
	label: string;
	href?: string;
	onclick?: () => void;
	/** A save runs: the button says `busyLabel`, keeps its focus and ignores presses. */
	busy?: boolean;
	/** "Sending". Default: the label stays. */
	busyLabel?: string;
	/** Why the button cannot be pressed now ("Pick a time first."). Gives the button the greyed look,
	 *  shows the words beside it and links them with `aria-describedby`; a press does nothing.
	 *  Never a `title`. */
	reason?: string;
	/** Says more than the visible label where the page repeats it ("Assign 9 comments, Alpha").
	 *  It must begin with the label. */
	name?: string;
	testid?: string;
	/** The `data-guide` mark a walk-through points at. */
	guide?: string;
}
