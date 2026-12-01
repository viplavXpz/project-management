/** Notices and notification settings: the API contract's shapes (`npm run gen:api`). */
import type { components } from '$lib/api/schema';

export type NoticeItem = components['schemas']['NoticeItem'];
export type NoticePage = components['schemas']['NoticePage'];
type SettingsBase = components['schemas']['NotifySettings'];
/**
 * The settings the API returns, plus fields the notifier's fix round adds. They are optional
 * here so the page also works against an API that has not got them yet: a missing
 * `email_live`/`whatsapp_live` reads as "on" (the older behaviour).
 */
export type NotifySettings = SettingsBase & {
	/** Notification email is switched on in the server settings (`NOTIFY_EMAIL`). */
	email_live?: boolean;
	/** WhatsApp notifications are switched on in the server settings (`NOTIFY_WHATSAPP`). */
	whatsapp_live?: boolean;
	whatsapp: SettingsBase['whatsapp'] & {
		/** The person answered STOP on WhatsApp (not the switch on this page). */
		opted_out_by_reply?: boolean;
	};
};
export type CategoryRow = components['schemas']['CategoryRow'];
export type CategoryKey = components['schemas']['Category'];
export type ChannelKey = 'email' | 'whatsapp';
