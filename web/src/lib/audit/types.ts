import type { components } from '$lib/api/schema';

/** One audit entry, as `GET /api/admin/audit` returns it (Admin only). */
export type AuditRowView = components['schemas']['AuditRowView'];
export type AuditPage = components['schemas']['AuditPage'];

/** Everything the filter bar can set. An empty value means "no filter". */
export interface AuditFilters {
	/** First IST day, `YYYY-MM-DD`; empty = the last 30 days. */
	from: string;
	/** Last IST day, `YYYY-MM-DD`; empty = today. */
	to: string;
	/** A user id. */
	actor: string;
	/** A project id. */
	project: string;
	/** Group keys, see `GROUPS`. */
	groups: string[];
	/** Only decisions recorded for the client. */
	recorded: boolean;
	/** `data.source` (`schedule`, `my_work`). */
	source: string;
}
