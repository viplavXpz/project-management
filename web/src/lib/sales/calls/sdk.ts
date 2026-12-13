/**
 * Exotel's browser SDK (their UMD bundle `@exotel-npm-dev/webrtc-client-sdk` 3.0.18, served from
 * `/vendor/exotel/` with its sounds). This module is imported with a dynamic `import()` only once
 * the rep's calling config says calling is on, and it loads the bundle with a script tag (a UMD
 * bundle does not run as an ES module). The SDK cannot dial: it registers, answers, hangs up,
 * mutes and sends keypad tones (old CRM findings, 20–27 Nov 2026).
 */
import type { SoftphoneLogin } from './api';

type ExotelCall = {
	Answer: () => void;
	Hangup: () => void;
	Mute: () => void;
	UnMute: () => void;
	sendDTMF: (digit: string) => void;
};

/** What the SDK hands the call callback. `callSid` comes from the `X-Exotel-Callsid` header. */
export type ExotelCallObject = {
	callSid?: string;
	legSid?: string;
	callId?: string;
	remoteDisplayName?: string;
};

type ExotelWebClient = {
	initWebrtc: (
		account: Record<string, string>,
		register: (state: string, phone?: string) => void,
		call: (callObject: ExotelCallObject, eventType: string, phone?: string) => void,
		session: (state: string, phone?: string, error?: unknown) => void
	) => Promise<boolean> | boolean;
	DoRegister: () => boolean;
	UnRegister: () => void;
	getCall: () => ExotelCall | null;
};

type ExotelSdk = { ExotelWebClient: new () => ExotelWebClient };

declare global {
	interface Window {
		exotelSDK?: ExotelSdk;
	}
}

const SDK_URL = '/vendor/exotel/exotelsdk.js';
let loading: Promise<ExotelSdk> | null = null;

function load(): Promise<ExotelSdk> {
	if (window.exotelSDK) return Promise.resolve(window.exotelSDK);
	if (loading) return loading;
	loading = new Promise<ExotelSdk>((resolve, reject) => {
		const s = document.createElement('script');
		s.src = SDK_URL;
		s.async = true;
		s.onload = () => (window.exotelSDK ? resolve(window.exotelSDK) : reject(new Error('sdk')));
		s.onerror = () => {
			loading = null;
			reject(new Error('sdk'));
		};
		document.head.appendChild(s);
	});
	return loading;
}

export interface SoftphoneEvents {
	/** Registered with the provider (ready) or not. */
	registered(on: boolean): void;
	/** An invitation reached the phone. */
	incoming(call: ExotelCallObject, number: string): void;
	connected(): void;
	ended(): void;
	/** Plain words for a problem (microphone, connection). */
	problem(message: string | null): void;
}

export interface Softphone {
	answer(): void;
	hangup(): void;
	mute(on: boolean): void;
	dtmf(digit: string): void;
	stop(): void;
}

/** Plain words for the SDK's session states that need the rep. */
export function describeProblem(state: string): string | null {
	if (state === 'media_permission_denied') return 'Allow the microphone for this site to take calls.';
	if (state === 'websocket_disconnected') return 'Phone connection lost. Reconnecting.';
	return null;
}

/**
 * The SDK's SIP.js transport rejects a promise nobody holds when the phone server cannot be
 * reached ("WebSocket closed wss://host:443/wss (code: 0)"): it cannot be caught where it is
 * made. Only that message is taken here, and only for the page's current softphone; any other
 * rejection still reaches the page as before.
 */
export function isPhoneTransportError(reason: unknown): boolean {
	const m = reason instanceof Error ? reason.message : typeof reason === 'string' ? reason : '';
	return m.startsWith('WebSocket closed');
}

let transportHandler: (() => void) | null = null;
let guarded = false;

function guardTransport(onLost: () => void) {
	transportHandler = onLost;
	if (guarded || typeof window === 'undefined') return;
	guarded = true;
	window.addEventListener('unhandledrejection', (ev) => {
		if (!isPhoneTransportError(ev.reason)) return;
		ev.preventDefault();
		transportHandler?.();
	});
}

/** Load the SDK and register the rep's softphone. */
export async function startSoftphone(login: SoftphoneLogin, on: SoftphoneEvents): Promise<Softphone> {
	const sdk = await load();
	const client = new sdk.ExotelWebClient();
	// An unreachable phone server ends as offline with a problem, not as a page error.
	const lost = () => {
		on.problem(describeProblem('websocket_disconnected'));
		on.registered(false);
	};
	guardTransport(lost);
	// The account, as Exotel's own CRM SDK builds it (`#getSIPInfo`).
	const account = {
		userName: login.user_name,
		authUser: login.auth_user,
		sipdomain: login.sip_domain,
		domain: login.wss_host,
		displayname: login.display_name,
		secret: login.secret,
		port: login.port,
		security: login.security,
		endpoint: 'wss'
	};
	try {
		await client.initWebrtc(
		account,
		(state) => {
			if (state === 'registered') on.registered(true);
			else if (state === 'unregistered' || state === 'terminated' || state === 'failed') on.registered(false);
		},
		(call, event, phone) => {
			if (event === 'incoming') on.incoming(call, phone ?? call.remoteDisplayName ?? '');
			else if (event === 'connected') on.connected();
			else if (event === 'callEnded' || event === 'terminated') on.ended();
		},
		(state) => on.problem(describeProblem(state))
		);
		client.DoRegister();
	} catch (e) {
		if (!isPhoneTransportError(e)) throw e;
		lost();
	}
	return {
		answer: () => client.getCall()?.Answer(),
		hangup: () => client.getCall()?.Hangup(),
		mute: (m) => (m ? client.getCall()?.Mute() : client.getCall()?.UnMute()),
		dtmf: (d) => client.getCall()?.sendDTMF(d),
		stop: () => {
			try {
				client.UnRegister();
			} catch {
				// already gone
			}
		}
	};
}
