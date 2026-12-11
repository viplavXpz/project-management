<script lang="ts">
	/**
	 * The phone (design §8.1), mounted once in the signed-in layout for people in sales. For a rep with calling set
	 * up it keeps the softphone and the call cards; its state (Offline · Ready · On call) is shown by
	 * `PhonePill` in the top bar, never over the page. For anyone else it renders nothing and loads no calling code.
	 *
	 * - One tab is the phone (Web Locks): it loads Exotel's SDK and registers. Other tabs can still
	 *   press Call; the server starts the call and the phone tab answers its own leg.
	 * - Nothing polls while idle. The call's result comes from the server (a live hint), and while
	 *   the phone stays registered the tab says so every 5 minutes (incoming calls ring only phones
	 *   that said so in the last 10).
	 * - On load, a finished call that was never wrapped up opens its wrap-up again.
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { onLive } from '$lib/live/connection.svelte';
	import { toast } from '$lib/ui/toast.svelte';
	import type { PersonRef, PhoneRef } from '../types';
	import { wrapUp } from '../wrapup.svelte';
	import * as calls from './api';
	import CallCard from './CallCard.svelte';
	import IncomingCard from './IncomingCard.svelte';
	import { electLeader, type LockManagerLike } from './leader';
	import {
		RESULT_WAIT_MS,
		createCallMachine,
		phone,
		resetPhone,
		type CallInHand,
		type Phase
	} from './phone.svelte';
	import type { Softphone } from './sdk';

	const KEEP_READY_MS = 5 * 60_000;
	const CHANNEL = 'xp-sales-phone';

	let leader = $state(false);
	let registered = $state(false);
	let phase = $state<Phase>('idle');
	let call = $state<CallInHand | null>(null);
	let checking = $state(false);
	let muted = $state(false);
	let caller = $state<calls.CallerView | null>(null);
	let incomingNumber = $state('');
	let enabled = $state(false);

	const machine = createCallMachine(() => Date.now());
	let soft: Softphone | null = null;
	let channel: BroadcastChannel | null = null;
	let keepReady: ReturnType<typeof setInterval> | null = null;
	let resultWait: ReturnType<typeof setTimeout> | null = null;
	/** The server's answer to the last Call pressed here, while it is on its way. */
	let starting: Promise<unknown> | null = null;

	function sync() {
		phase = machine.phase;
		call = machine.call ? { ...machine.call } : null;
		const busy = machine.phase !== 'idle' && machine.phase !== 'wrap_up';
		const onCall = machine.phase === 'on_call';
		const live = machine.phase === 'starting' || machine.phase === 'ringing' || onCall;
		phone.set({ busy, onCall, onCallSince: onCall ? (machine.call?.connectedAt ?? null) : null, hangup: live ? hangUp : null });
		if (leader) channel?.postMessage({ type: 'busy', busy });
	}

	/** Hang up (the card's button, and a sheet's while it holds the focus). */
	function hangUp() {
		soft?.hangup();
		if (machine.phase === 'starting' || machine.phase === 'ringing') void finish();
	}

	/** Another tab holds the phone (known from the Web Lock): until then a tab waiting for the
	 *  lock is offline, not "in another tab", so a Call pressed while it is still being elected
	 *  (Today's row dials on load) waits for the phone instead of being refused. */
	let otherHolds = false;
	function dockState() {
		phone.set({ dock: leader ? (registered ? 'ready' : 'offline') : otherHolds ? 'other_tab' : 'offline' });
	}

	/** Press Call (this tab, or another tab of the rep's when this one is not the phone). */
	async function dial(person: PersonRef, ph: PhoneRef) {
		if (!machine.press({ personId: person.id, name: person.name })) return;
		sync();
		const req = calls.startCall(person.id, ph.id);
		starting = req;
		const r = await req;
		if (starting === req) starting = null;
		if (!r.ok) {
			machine.failed();
			sync();
			toast(r.message, 'error');
			return;
		}
		if (leader) {
			machine.started({ callId: r.callId, providerCallId: r.providerCallId });
			sync();
			return;
		}
		// The phone tab answers the leg and shows the call.
		channel?.postMessage({
			type: 'dialled',
			personId: person.id,
			name: person.name,
			callId: r.callId,
			providerCallId: r.providerCallId
		});
		machine.reset();
		sync();
		toast('Ringing in your phone tab');
	}

	function onIncoming(sid: string | null, number: string) {
		const what = machine.invite(sid);
		if (what === 'answer') {
			soft?.answer();
			return;
		}
		if (what === 'refuse') {
			// The leg of a call the rep already hung up: no phantom incoming call.
			soft?.hangup();
			return;
		}
		// One call at a time: the SDK refuses a second session anyway.
		if (machine.phase !== 'idle') return;
		incomingNumber = number;
		machine.incoming({ callId: null, personId: caller?.person_id ?? null, name: caller?.name ?? number });
		sync();
	}

	function settle(connected: boolean | null) {
		if (machine.phase !== 'ended') return;
		if (resultWait) clearTimeout(resultWait);
		resultWait = null;
		checking = false;
		const w = machine.settled(connected);
		if (w) wrapUp.open(w);
		machine.reset();
		caller = null;
		sync();
	}

	async function finish() {
		const c = machine.call;
		machine.ended();
		sync();
		// Hung up before the server's "started" reply arrived: wait for it, so the call has its id.
		if (c && !c.callId && c.direction === 'out' && starting) await starting.catch(() => null);
		const id = machine.call?.callId ?? null;
		if (!id) {
			machine.reset();
			sync();
			return;
		}
		checking = true;
		await calls.callEnded(id);
		// Up to 10 s for the provider's record; then the wrap-up opens with both forms.
		resultWait = setTimeout(async () => {
			const v = await calls.getCall(id);
			settle(v?.result ? v.result === 'answered' : null);
		}, RESULT_WAIT_MS);
		const v = await calls.getCall(id);
		if (v?.result) settle(v.result === 'answered');
	}

	async function onCallsHint(ids: string[]) {
		const c = machine.call;
		if (c?.callId && ids.includes(c.callId) && machine.phase === 'ended') {
			const v = await calls.getCall(c.callId);
			if (v?.result) settle(v.result === 'answered');
			return;
		}
		// An incoming call ringing this rep's phone: who is it?
		if (!leader) return;
		for (const id of ids) {
			const v = await calls.getCall(id);
			if (!v || v.direction !== 'in' || v.state !== 'ringing') continue;
			caller = await calls.getCaller(id);
			if (machine.phase === 'incoming' && machine.call) {
				machine.call.callId = id;
				machine.call.personId = caller?.person_id ?? null;
				machine.call.name = caller?.name ?? machine.call.name;
				sync();
			} else if (machine.phase === 'idle') {
				incomingNumber = v.number_e164;
				machine.incoming({ callId: id, personId: caller?.person_id ?? null, name: caller?.name ?? v.number_e164 });
				sync();
			}
		}
	}

	async function becomePhone(cfg: calls.CallingConfig) {
		try {
			const { startSoftphone } = await import('./sdk');
			soft = await startSoftphone(cfg.login, {
				registered(on) {
					registered = on;
					if (keepReady) clearInterval(keepReady);
					keepReady = on ? setInterval(() => void calls.setReady(true), KEEP_READY_MS) : null;
					if (!on) {
						dockState();
						void calls.setReady(false);
						return;
					}
					// "Ready" once the server knows: a Call pressed at once (Today's row opens the lead
					// with ?call=1, which dials as soon as the phone says Ready) is otherwise refused
					// "Your phone is not ready".
					void calls
						.setReady(true)
						.catch(() => false)
						.then(() => {
							if (registered) dockState();
						});
				},
				incoming: (c, number) => onIncoming(c.callSid ?? null, number),
				connected() {
					machine.connected();
					sync();
				},
				ended() {
					if (machine.phase === 'incoming') {
						machine.declined();
						caller = null;
						sync();
						return;
					}
					void finish();
				},
				problem: (m) => phone.set({ problem: m })
			});
		} catch {
			phone.set({ problem: 'The phone could not start. Reload the page to try again.' });
		}
	}

	function giveUpPhone() {
		if (keepReady) clearInterval(keepReady);
		keepReady = null;
		soft?.stop();
		soft = null;
		if (registered) {
			const body = new Blob([JSON.stringify({ ready: false })], { type: 'application/json' });
			navigator.sendBeacon?.('/api/sales/calling/ready', body);
		}
		registered = false;
	}

	onMount(() => {
		const narrow = window.matchMedia?.('(max-width: 640px)');
		const setNarrow = () => phone.set({ narrow: !!narrow?.matches });
		setNarrow();
		narrow?.addEventListener?.('change', setNarrow);
		let lead: { release(): void } | null = null;
		let offLive: (() => void) | null = null;
		let stopped = false;
		const waiter: { stop: (() => void) | null } = { stop: null };
		let wake: (() => void) | null = null;

		void (async () => {
			// A call that ended while no tab was open still waits for its wrap-up.
			const waiting = await calls.pendingWrapUps();
			const first = waiting.find((w) => w.person_id);
			if (first?.person_id && !wrapUp.pending) {
				wrapUp.open({
					personId: first.person_id,
					callId: first.id,
					connected: first.result === 'answered',
					source: 'browser'
				});
			}
			// The server says whether calling is on for this rep (`/api/me` `calling_on`): ask for
			// the config only then, never to be told 404.
			// It follows the page data: calling switched on mid-session starts without a reload.
			const on = () => !!(page.data.me as { calling_on?: boolean } | undefined)?.calling_on;
			if (!on()) {
				phone.set({ configKnown: true });
				await new Promise<void>((resolve) => {
					waiter.stop = $effect.root(() => {
						$effect(() => {
							if (on()) resolve();
						});
					});
					wake = resolve;
				});
				waiter.stop?.();
				waiter.stop = null;
				if (stopped) return;
			}
			const cfg = await calls.getConfig();
			if (!cfg || stopped) {
				if (!stopped) phone.set({ configKnown: true });
				return;
			}
			enabled = true;
			phone.set({ configKnown: true, calling: true, countries: cfg.countries, dock: 'offline', dial: (p, ph) => void dial(p, ph) });
			channel = typeof BroadcastChannel === 'undefined' ? null : new BroadcastChannel(CHANNEL);
			channel?.addEventListener('message', (e: MessageEvent) => {
				const m = e.data as {
					type: string;
					busy?: boolean;
					personId?: string;
					name?: string;
					callId?: string;
					providerCallId?: string | null;
				};
				if (m.type === 'busy' && !leader) phone.set({ busy: !!m.busy });
				if (m.type === 'dialled' && leader && m.personId && m.callId) {
					machine.dialledElsewhere({
						personId: m.personId,
						name: m.name ?? '',
						callId: m.callId,
						providerCallId: m.providerCallId ?? null
					});
					sync();
				}
			});
			offLive = onLive(['sales_calls'], (changes) => {
				const ids = changes.map((c) => c.s).filter((s): s is string => !!s);
				if (ids.length) void onCallsHint(ids);
			});
			const locks = (navigator as Navigator & { locks?: LockManagerLike & { query?: () => Promise<{ held?: { name?: string }[] }> } }).locks;
			lead = electLeader(locks, CHANNEL, (isLeader) => {
				leader = isLeader;
				dockState();
				if (!isLeader) {
					const asked = locks?.query?.();
					if (!asked) otherHolds = true;
					void (asked ?? Promise.resolve(null))
						.then((q) => {
							if (q) otherHolds = (q.held ?? []).some((l) => l.name === CHANNEL);
						})
						.catch(() => (otherHolds = true))
						.then(() => {
							if (!leader && !stopped) dockState();
						});
				}
				if (isLeader && !soft) void becomePhone(cfg);
				if (!isLeader && soft) giveUpPhone();
				// The phone tab can register again by hand ("Reconnect"); never during a call.
				phone.set({
					reconnect: isLeader
						? () => {
								if (machine.phase !== 'idle' || stopped) return;
								giveUpPhone();
								dockState();
								void becomePhone(cfg);
							}
						: null
				});
			});
		})();

		window.addEventListener('pagehide', giveUpPhone);
		return () => {
			stopped = true;
			waiter.stop?.();
			wake?.();
			window.removeEventListener('pagehide', giveUpPhone);
			narrow?.removeEventListener?.('change', setNarrow);
			offLive?.();
			lead?.release();
			giveUpPhone();
			channel?.close();
			if (resultWait) clearTimeout(resultWait);
			resetPhone();
		};
	});
</script>

{#if enabled}
	{#if phase === 'incoming' && call}
		<IncomingCard
			name={caller?.name ?? call.name}
			companyName={caller?.company_name ?? null}
			status={caller?.status ?? null}
			lastNote={caller?.last_note ?? null}
			number={caller?.number_e164 ?? incomingNumber}
			onanswer={() => soft?.answer()}
			ondecline={() => {
				soft?.hangup();
				machine.declined();
				caller = null;
				sync();
			}}
		/>
	{:else if call && (phase === 'starting' || phase === 'ringing' || phase === 'on_call' || phase === 'ended')}
		<CallCard
			{phase}
			name={call.name}
			connectedAt={call.connectedAt}
			{checking}
			{muted}
			onmute={() => {
				muted = !muted;
				soft?.mute(muted);
			}}
			ondigit={(d) => soft?.dtmf(d)}
			onhangup={hangUp}
		/>
	{/if}
{/if}
