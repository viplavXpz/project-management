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
