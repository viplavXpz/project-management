/**
 * Calling in the browser tests: the API's scripted fake provider (`POST /api/dev/sales/calls/fake`)
 * and Exotel's browser SDK replaced before the page loads by a stand-in that registers at once and
 * lets the test ring the phone (`window.__ring`).
 */
import { expect, type APIRequestContext, type Page } from '@playwright/test';
import { API } from './stack';

/** The fake provider: script what it says next. */
export async function fake(request: APIRequestContext, body: Record<string, unknown>) {
	const res = await request.post(`${API}/api/dev/sales/calls/fake`, { data: body });
	expect(res.status(), await res.text()).toBe(200);
	return res.json();
}

/** Switch calling on for a rep (set up at the fake provider). */
export async function callingOn(request: APIRequestContext, userId: string) {
	await fake(request, { action: 'enable', user_id: userId });
}

/** Exotel's SDK, replaced: registers at once; `window.__ring(sid, number)` rings the phone.
 *  `offline`: it never registers (the phone stays offline) until the page sets
 *  `window.__offline = false` (or `sessionStorage['xp-test-phone-online'] = 'true'`, which lasts
 *  across the reload "Reconnect" makes) and registers again. `window.__inits` counts the
 *  registrations started. */
export async function fakeSoftphone(page: Page, { offline = false }: { offline?: boolean } = {}) {
	await page.addInitScript((startOffline: boolean) => {
		type Cb = (o: { callSid?: string }, event: string, phone?: string) => void;
		const w = window as unknown as Record<string, unknown>;
		let onCall: Cb = () => {};
		const call = {
			Answer: () => setTimeout(() => onCall({}, 'connected'), 50),
			Hangup: () => setTimeout(() => onCall({}, 'callEnded'), 50),
			Mute: () => {},
			UnMute: () => {},
			sendDTMF: () => {}
		};
		// Offline until the page is told otherwise, across a reload too ("Reconnect" reloads).
		const online = (() => {
			try {
				return sessionStorage.getItem('xp-test-phone-online') === 'true';
			} catch {
				return false;
			}
		})();
		w.__offline = startOffline && !online;
		class ExotelWebClient {
			initWebrtc(_a: unknown, reg: (s: string) => void, c: Cb) {
				onCall = c;
				w.__inits = ((w.__inits as number | undefined) ?? 0) + 1;
				setTimeout(() => reg(w.__offline ? 'failed' : 'registered'), 50);
				return true;
			}
			DoRegister() {
				return true;
			}
			UnRegister() {}
			getCall() {
				return call;
			}
		}
		w.exotelSDK = { ExotelWebClient };
		w.__ring = (sid: string, number: string) => onCall({ callSid: sid }, 'incoming', number);
	}, offline);
}
