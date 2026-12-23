/**
 * The calling endpoints (lane C), typed here so the lane does not wait on the regenerated
 * contract. Shapes match `crates/api/src/routes/sales/calls.rs`.
 */
import { api, sendJson } from '$lib/api/client';

export interface CallView {
	id: string;
	person_id: string | null;
	direction: 'out' | 'in';
	number_e164: string;
	state: 'starting' | 'ringing' | 'ended';
	result: CallResult | null;
	duration_s: number | null;
	talk_s: number | null;
	started_at: string;
	wrapped_up: boolean;
}

export type CallResult = 'answered' | 'no_answer' | 'busy' | 'declined' | 'failed' | 'missed';

export interface SoftphoneLogin {
	user_name: string;
	auth_user: string;
	sip_domain: string;
	wss_host: string;
	display_name: string;
	secret: string;
	port: string;
	security: string;
	sip_id: string;
}

export interface CallingConfig {
	enabled: boolean;
	login: SoftphoneLogin;
	countries: string[];
}

export interface CallerView {
	person_id: string | null;
	name: string;
	company_name: string | null;
	status: string | null;
	last_note: string | null;
	number_e164: string;
	known: boolean;
}

export interface PersonCall {
	id: string;
	rep_id: string | null;
	rep_name: string | null;
	direction: 'out' | 'in';
	source: 'browser' | 'phone';
	number_e164: string;
	result: CallResult | null;
	started_at: string;
	duration_s: number | null;
	talk_s: number | null;
	recording: 'ready' | 'waiting' | 'none';
}

export interface CallingUser {
	user_id: string;
	name: string;
	email: string | null;
	provisioned: boolean;
	enabled: boolean;
	ready: boolean;
	mobile: string | null;
	warning: string | null;
}

export interface RingSettings {
	owner_seconds: number;
	other_seconds: number;
	others: number;
}

export interface CallingSettings {
	countries: string[];
	/** Call numbers abroad from the browser; off, numbers outside India use the rep's phone. */
	abroad?: boolean | null;
	retention_months: number;
	ring: RingSettings;
	/** Names (never values) of the server settings calling needs and does not have. */
	missing_on_server?: string[];
}

/** A refusal: `{ code, message }` (409 or 502). */
export interface Refusal {
	code: string;
	message: string;
}

export const RESULT_LABEL: Record<CallResult, string> = {
	answered: 'Answered',
	no_answer: 'No answer',
	busy: 'Busy',
	declined: 'Declined',
	failed: 'Failed',
	missed: 'Missed'
};

/** `2 min 14 s`, `45 s`. */
export function formatDuration(seconds: number | null): string {
	if (seconds === null) return '';
	const s = Math.max(0, Math.round(seconds));
	return s >= 60 ? `${Math.floor(s / 60)} min ${s % 60} s` : `${s} s`;
}

async function json<T>(res: Response): Promise<T> {
	return (await res.json()) as T;
}

/** The config when calling is on (`enabled`), else null. The server answers 200 with
 *  `enabled: false` when it is off, never 404: ask only when `me.calling_on` is true. */
export async function getConfig(): Promise<CallingConfig | null> {
	const res = await api(fetch, '/api/sales/calling/config');
	if (!res.ok) return null;
	const cfg = await json<CallingConfig>(res);
	return cfg.enabled ? cfg : null;
}

export async function setReady(ready: boolean): Promise<boolean> {
	const res = await sendJson(fetch, 'POST', '/api/sales/calling/ready', { ready });
	return res.ok;
}

/** Start a call: the call's ids, or why not. */
export async function startCall(
	personId: string,
	phoneId: string
): Promise<{ ok: true; callId: string; providerCallId: string | null } | { ok: false; message: string; code?: string }> {
	try {
		const res = await sendJson(fetch, 'POST', '/api/sales/calls', { person_id: personId, phone_id: phoneId });
		if (res.status === 201) {
			const b = await json<{ call_id: string; provider_call_id: string | null }>(res);
			return { ok: true, callId: b.call_id, providerCallId: b.provider_call_id };
		}
		if (res.status === 409 || res.status === 502) {
			const b = await json<Refusal>(res);
			return { ok: false, message: b.message, code: b.code };
		}
		return { ok: false, message: 'The call could not start. Try again.' };
	} catch {
		return { ok: false, message: 'The call could not start. Check your connection.' };
	}
}

export async function getCall(id: string): Promise<CallView | null> {
	const res = await api(fetch, `/api/sales/calls/${id}`);
	return res.ok ? json<CallView>(res) : null;
}

export async function callEnded(id: string): Promise<void> {
	await sendJson(fetch, 'POST', `/api/sales/calls/${id}/ended`).catch(() => undefined);
}

export async function pendingWrapUps(): Promise<CallView[]> {
	const res = await api(fetch, '/api/sales/calls/pending-wrap-up');
	return res.ok ? json<CallView[]>(res) : [];
}

export async function getCaller(id: string): Promise<CallerView | null> {
	const res = await api(fetch, `/api/sales/calls/${id}/caller`);
	return res.ok ? json<CallerView>(res) : null;
}

export async function personCalls(
	personId: string,
	cursor?: string | null
): Promise<{ calls: PersonCall[]; next_cursor: string | null } | null> {
	const q = cursor ? `?cursor=${encodeURIComponent(cursor)}` : '';
	const res = await api(fetch, `/api/sales/people/${personId}/calls${q}`);
	return res.ok ? json(res) : null;
}

export async function recordingUrl(callId: string): Promise<string | null> {
	const res = await api(fetch, `/api/sales/calls/${callId}/recording`);
	return res.ok ? (await json<{ url: string }>(res)).url : null;
}

export async function callingUsers(): Promise<CallingUser[] | null> {
	const res = await api(fetch, '/api/sales/calling/users');
	return res.ok ? json<CallingUser[]>(res) : null;
}

export async function provisionUser(userId: string): Promise<{ user?: CallingUser; message?: string }> {
	const res = await sendJson(fetch, 'POST', `/api/sales/calling/users/${userId}/provision`);
	if (res.ok) return { user: await json<CallingUser>(res) };
	if (res.status === 409 || res.status === 502) return { message: (await json<Refusal>(res)).message };
	return { message: 'The rep could not be set up. Try again.' };
}

export async function setCallingUser(
	userId: string,
	body: { enabled: boolean; mobile?: string }
): Promise<{ user?: CallingUser; message?: string }> {
	const res = await sendJson(fetch, 'PUT', `/api/sales/calling/users/${userId}`, body);
	if (res.ok) return { user: await json<CallingUser>(res) };
	if (res.status === 422) return { message: 'That mobile number is not valid.' };
	return { message: 'The change was not saved. Try again.' };
}

export async function getCallingSettings(): Promise<CallingSettings | null> {
	const res = await api(fetch, '/api/sales/settings/calling');
	return res.ok ? json<CallingSettings>(res) : null;
}

export async function putCallingSettings(s: CallingSettings): Promise<{ saved?: CallingSettings; message?: string }> {
	const res = await sendJson(fetch, 'PUT', '/api/sales/settings/calling', s);
	if (res.ok) return { saved: await json<CallingSettings>(res) };
	if (res.status === 422) {
		const code = ((await res.json().catch(() => ({}))) as { error?: string }).error;
		return {
			message:
				code === 'invalid_country'
					? 'Write country codes like +91, separated by commas.'
					: code === 'invalid_retention'
						? 'Keep recordings for 1 to 120 months.'
						: 'Ring times are 5 to 120 seconds, and at most 10 other reps.'
		};
	}
	return { message: 'The settings were not saved. Try again.' };
}
