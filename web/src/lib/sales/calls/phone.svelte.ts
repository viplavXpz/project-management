/**
 * The rep's phone in the browser (design §8.1): whether calling is on for them, the dock's state
 * and the call in hand. Plain state made reactive with `createSubscriber` (no runes), so the unit
 * tests run it in Node, as `wrapup.svelte.ts` does.
 *
 * The server starts every call; the browser only registers the softphone, answers its own leg
 * and hangs up. Exotel rings the rep's browser first, so an invitation that arrives within 45 s
 * of pressing Call (with the same call id when both are known) is answered by itself; any other
 * invitation rings with Answer and Decline.
 */
import { createSubscriber } from 'svelte/reactivity';
import type { PersonRef, PhoneRef } from '../types';
import type { PendingWrapUp } from '../wrapup.svelte';

/** How long after pressing Call our own leg may arrive. */
export const AUTO_ANSWER_MS = 45_000;
/** An own leg that arrives this soon after the rep hung up a call that never connected is
 *  turned away (the provider was still dialling; old CRM guide §15). */
export const ABANDONED_MS = 20_000;
/** How long the card waits for the provider's result before opening the wrap-up anyway. */
export const RESULT_WAIT_MS = 10_000;

export type Phase = 'idle' | 'starting' | 'ringing' | 'incoming' | 'on_call' | 'ended' | 'wrap_up';

export interface CallInHand {
	personId: string | null;
	name: string;
	callId: string | null;
	providerCallId: string | null;
	direction: 'out' | 'in';
	pressedAt: number;
	connectedAt: number | null;
	endedAt: number | null;
}

/** `mm:ss` for the call timer. */
export function formatTimer(seconds: number): string {
	const s = Math.max(0, Math.floor(seconds));
	return `${String(Math.floor(s / 60)).padStart(2, '0')}:${String(s % 60).padStart(2, '0')}`;
}

/** The call's own state machine (one call at a time). */
export function createCallMachine(now: () => number) {
	let phase: Phase = 'idle';
	let call: CallInHand | null = null;
	/** The last outgoing call that ended before it connected: its provider id, and when. */
	let abandoned: { providerCallId: string | null; at: number } | null = null;
	const out = (personId: string | null, name: string): CallInHand => ({
		personId,
		name,
		callId: null,
		providerCallId: null,
		direction: 'out',
		pressedAt: now(),
		connectedAt: null,
		endedAt: null
	});
	return {
		get phase() {
			return phase;
		},
		get call() {
			return call;
		},
		/** The rep pressed Call. False while a call is in hand. */
		press(p: { personId: string; name: string }): boolean {
			if (phase !== 'idle') return false;
			call = out(p.personId, p.name);
			phase = 'starting';
			return true;
		},
		/** The server started it. Exotel can ring (and the phone answer) the rep's own leg before
		 *  this reply arrives, and the rep can even hang up first: the call keeps its id whatever
		 *  the phase, so the hang-up still ends in its wrap-up. */
		started(s: { callId: string; providerCallId: string | null }) {
			if (!call || call.direction !== 'out' || call.callId) return;
			call = { ...call, callId: s.callId, providerCallId: s.providerCallId };
			if (phase === 'starting') phase = 'ringing';
		},
		/** Another tab of this rep pressed Call: this tab is the phone, so it answers the leg. */
		dialledElsewhere(s: { personId: string; name: string; callId: string; providerCallId: string | null }) {
			if (phase !== 'idle') return;
			call = { ...out(s.personId, s.name), callId: s.callId, providerCallId: s.providerCallId };
			phase = 'ringing';
		},
		/** The server refused to start it. */
		failed() {
			phase = 'idle';
			call = null;
		},
		/** An invitation reached the softphone: our own leg (answer it), the leg of a call the rep
		 *  already hung up (refuse it), or a call to ring. */
		invite(callSid: string | null): 'answer' | 'ring' | 'refuse' {
			if (phase === 'idle' && abandoned && now() - abandoned.at <= ABANDONED_MS) {
				const same = !abandoned.providerCallId || !callSid || callSid === abandoned.providerCallId;
				if (same) return 'refuse';
			}
			if (!call || call.direction !== 'out' || (phase !== 'starting' && phase !== 'ringing')) return 'ring';
			if (now() - call.pressedAt > AUTO_ANSWER_MS) return 'ring';
			if (call.providerCallId && callSid && callSid !== call.providerCallId) return 'ring';
			return 'answer';
		},
		/** A customer is calling in (the ring card shows). */
		incoming(c: { callId: string | null; personId: string | null; name: string }) {
			if (phase !== 'idle') return;
			call = { ...out(c.personId, c.name), callId: c.callId, direction: 'in' };
			phase = 'incoming';
		},
		/** The rep turned an incoming call away. */
		declined() {
			phase = 'idle';
			call = null;
		},
		connected() {
			if (!call || (phase !== 'ringing' && phase !== 'incoming' && phase !== 'starting')) return;
			call = { ...call, connectedAt: now() };
			phase = 'on_call';
		},
		/** Seconds on the call so far (or in all, once ended). */
		seconds(): number {
			if (!call?.connectedAt) return 0;
			return ((call.endedAt ?? now()) - call.connectedAt) / 1000;
		},
		ended() {
			if (!call) return;
			if (call.direction === 'out' && !call.connectedAt) {
				abandoned = { providerCallId: call.providerCallId, at: now() };
			}
			call = { ...call, endedAt: now() };
			phase = 'ended';
		},
		/** The result is in (or still unknown: `null`): what the wrap-up opens with. */
		settled(connected: boolean | null): PendingWrapUp | null {
			if (!call || !call.personId) {
				phase = 'idle';
				call = null;
				return null;
			}
			phase = 'wrap_up';
			return {
				personId: call.personId,
				callId: call.callId ?? undefined,
				connected: connected ?? undefined,
				source: 'browser'
			};
		},
		reset() {
			phase = 'idle';
			call = null;
		}
	};
}

export type CallMachine = ReturnType<typeof createCallMachine>;

/** What the dock shows. `off`: calling is not set up for this rep (no dock at all). */
export type Dock = 'off' | 'offline' | 'ready' | 'other_tab';

export interface PhoneState {
	/** Calling is set up and switched on for this rep. */
	calling: boolean;
	/** The dock has found out whether calling is on (so a Call pressed on page load knows how to
	 *  dial: in the browser or from the rep's own phone). */
	configKnown: boolean;
	/** Country codes browser calling is on for (`+91`). */
	countries: string[];
	dock: Dock;
	/** A phone-sized screen: calls go through the rep's own phone. */
	narrow: boolean;
	/** A call is in hand (in this tab or the phone tab). */
	busy: boolean;
	/** The call in hand is connected (the pill says On call). */
	onCall: boolean;
	/** When the call in hand connected (ms since the epoch), for the sidebar's "On a call 02:14". */
	onCallSince: number | null;
	/** Plain words for the last problem (microphone, connection, a refused call). */
	problem: string | null;
	/** Start a call (set by the dock once the phone is loaded). */
	dial: (person: PersonRef, phone: PhoneRef) => void;
	/** Hang up the call in hand: set by the phone tab's dock while there is one to hang up (it
	 *  is dialling, ringing or on), else null. A sheet that holds the focus offers it too, so the
	 *  call can be ended from the keyboard while the sheet is open. */
	hangup: (() => void) | null;
	/** Reconnect the browser phone (the lead page's "Reconnect" while it is offline: it reloads the
	 *  page, R46): set by the phone tab's dock, else null. */
	reconnect: (() => void) | null;
	/** A registration of the browser phone is under way ("Reconnecting…"). */
	reconnecting: boolean;
	/** The last registration got no answer in time. */
	timedOut: boolean;
}

const initial = (): PhoneState => ({
	calling: false,
	configKnown: false,
	countries: ['+91'],
	dock: 'off',
	narrow: false,
	busy: false,
	onCall: false,
	onCallSince: null,
	problem: null,
	dial: () => {},
	hangup: null,
	reconnect: null,
	reconnecting: false,
	timedOut: false
});

let state: PhoneState = initial();
let changed: (() => void) | null = null;
const subscribe = createSubscriber((update) => {
	changed = update;
	return () => {
		changed = null;
	};
});

export const phone = {
	get state(): PhoneState {
		subscribe();
		return state;
	},
	set(patch: Partial<PhoneState>) {
		state = { ...state, ...patch };
		changed?.();
	}
};

/** Back to "no calling" (sign-out, tests). */
export function resetPhone() {
	state = initial();
	changed?.();
}

/** Browser calling is on for this number's country. Country codes are prefix-free (E.164). */
export function countryEnabled(e164: string, countries: string[]): boolean {
	const digits = e164.replace(/[^\d]/g, '');
	return (
		e164.trim().startsWith('+') &&
		countries.some((c) => {
			const code = c.replace(/[^\d]/g, '');
			return code !== '' && digits.startsWith(code);
		})
	);
}
