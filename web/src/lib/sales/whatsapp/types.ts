/** What the sales WhatsApp and Inbox endpoints answer (lane D). Kept by hand, small and flat. */

export type WindowState = { state: 'open'; minutes_left: number } | { state: 'template_required' };

export type WaMedia = { id: string; content_type: string; file_name: string };

export type WaStatus = 'queued' | 'sent' | 'delivered' | 'read' | 'failed';

export type WaMessage = {
	id: string;
	direction: 'in' | 'out';
	body: string;
	template: string | null;
	status: WaStatus;
	error: string | null;
	sent_by: string | null;
	at: string;
	media: WaMedia | null;
};

export type WaTemplate = {
	name: string;
	language: string;
	label: string;
	preview: string;
	params: string[];
	param_names: string[];
	active: boolean;
	/** Which leads it is for; absent means both. */
	market?: 'india' | 'international' | 'both';
	/** The message filled in for this person (a thread's templates only). */
	filled?: string | null;
};

export type SendBlock = 'do_not_contact' | 'opted_out' | 'no_main_number';

export type WaThread = {
	/** Newest first. */
	messages: WaMessage[];
	window: WindowState;
	opted_out: boolean;
	do_not_contact: boolean;
	can_send: boolean;
	send_block: SendBlock | null;
	templates: WaTemplate[];
};

export type NumberHealth = { rating: string | null; checked_at: string | null };

export type WaTemplates = { templates: WaTemplate[]; number_health: NumberHealth };

export type InboxChannel = 'whatsapp' | 'email' | 'call';

export type InboxPhone = { id: string; e164: string; valid: boolean };

export type InboxItem = {
	person_id: string;
	name: string;
	company_name: string | null;
	owner_id: string | null;
	/** The owner's name, when the server gives it (optional: the row says "With another rep" without it). */
	owner_name?: string | null;
	unassigned: boolean;
	channels: { channel: InboxChannel; at: string; last_at: string }[];
	waiting_since: string;
	preview: string | null;
	do_not_contact: boolean;
	whatsapp_opt_out: boolean;
	main_phone: InboxPhone | null;
};

export type InboxPage = { items: InboxItem[]; next_cursor: string | null };

export type InboxFilter = 'usual' | 'mine' | 'unassigned' | 'all';
