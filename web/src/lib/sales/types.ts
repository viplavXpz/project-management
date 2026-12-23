/**
 * Shared sales types (contract C6). Frozen after Wave 0; a lane keeps its own types in its folder.
 */

/** One entry of a phone-number menu ("Call", "WhatsApp", "Copy number"). A disabled entry says
 *  why in `reason` (do not contact, opted out, phone not ready, a call already in progress). */
export type MenuItem = {
	label: string;
	/** A keyboard hint shown at the right ("Enter"). */
	hint?: string;
	disabled?: boolean;
	reason?: string;
	/** Where the reason can be dealt with, when it names a place (the lead whose call waits). */
	go?: { href: string; label: string };
	run: () => void;
};

/** What a phone menu needs to know about the person. */
export type PersonRef = {
	id: string;
	name: string;
	company_name: string | null;
	do_not_contact: boolean;
	whatsapp_opt_out: boolean;
	/** The lead's zone and, outside calling hours, when a call may go (the server's, on the
	 *  lead's detail), for the calling-hours question (`askCallingHours`). `calls_from` missing:
	 *  not known here, so the lead is read first. */
	zone?: string | null;
	calls_from?: string | null;
};

/** One of the person's numbers. */
export type PhoneRef = {
	id: string;
	e164: string;
	is_main: boolean;
	valid: boolean;
};

/** Where a call was made from. */
export type CallSource = 'browser' | 'phone';
