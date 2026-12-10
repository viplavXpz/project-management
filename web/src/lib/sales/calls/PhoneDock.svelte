<script lang="ts">
	/**
	 * The phone dock (design §8.1), mounted once in the signed-in layout for people in sales. For a rep with calling set
	 * up it shows Offline · Ready · On call, or "This tab is not your phone"; for anyone else it
	 * renders nothing and loads no calling code.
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
	import { askedRecently, markAsked, tabStore } from '../quiet-asks';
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
	const CALLING_OFF_MS = 10 * 60_000;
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
		phone.set({ busy });
		if (leader) channel?.postMessage({ type: 'busy', busy });
	}

	function dockState() {
		phone.set({ dock: !leader ? 'other_tab' : registered ? 'ready' : 'offline' });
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
					dockState();
					void calls.setReady(on);
					if (keepReady) clearInterval(keepReady);
					keepReady = on ? setInterval(() => void calls.setReady(true), KEEP_READY_MS) : null;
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
			// Calling off for this rep is the usual answer (404) and does not change from one page
			// to the next: a tab asks again only after ten minutes.
			const offKey = `calling-off:${page.data.me?.user_id ?? ''}`;
			if (askedRecently(tabStore(), offKey, Date.now(), CALLING_OFF_MS)) return;
			const { config: cfg, off } = await calls.getConfig();
			if (off) markAsked(tabStore(), offKey, Date.now());
			if (!cfg || stopped) return;
			enabled = true;
			phone.set({ calling: true, countries: cfg.countries, dock: 'offline', dial: (p, ph) => void dial(p, ph) });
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
			const locks = (navigator as Navigator & { locks?: LockManagerLike }).locks;
			lead = electLeader(locks, CHANNEL, (isLeader) => {
				leader = isLeader;
				dockState();
				if (isLeader && !soft) void becomePhone(cfg);
				if (!isLeader && soft) giveUpPhone();
			});
		})();

		window.addEventListener('pagehide', giveUpPhone);
		return () => {
			stopped = true;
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

	// While the dock shows, the page keeps room for it (QA I3): a row scrolled into view, by the
	// keyboard or a link, stops above it, and the end of the page clears it.
	$effect(() => {
		if (!enabled) return;
		const root = document.documentElement;
		root.setAttribute('data-phone-dock', '');
		return () => root.removeAttribute('data-phone-dock');
	});

	const label = $derived(
		phone.state.dock === 'other_tab'
			? 'This tab is not your phone'
			: phase === 'on_call'
				? 'On call'
				: phone.state.dock === 'ready'
					? 'Ready'
					: 'Offline'
	);
</script>

{#if enabled}
	<div class="dock" data-testid="phone-dock" data-state={phone.state.dock} role="status" aria-live="polite">
		<span class="dot" data-on={phone.state.dock === 'ready' || phase === 'on_call'}></span>
		<span>{label}</span>
		{#if phone.state.problem}<span class="problem">{phone.state.problem}</span>{/if}
	</div>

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
			onhangup={() => {
				soft?.hangup();
				if (machine.phase === 'starting' || machine.phase === 'ringing') void finish();
			}}
		/>
	{/if}
{/if}

<style>
	.dock {
		position: fixed;
		left: var(--space-4);
		bottom: var(--space-4);
		display: inline-flex;
		align-items: center;
		gap: var(--space-2);
		padding: var(--space-1) var(--space-3);
		border: 1px solid var(--border);
		border-radius: 999px;
		background: var(--surface-1);
		font: var(--t-label);
		/* Above the page, under the wrap-up card (40) and every dialog, menu and toast. */
		z-index: 30;
	}
	/* A phone: a strip across the bottom, never a pill over a line of text. */
	@media (max-width: 640px) {
		.dock {
			left: 0;
			right: 0;
			bottom: 0;
			padding: var(--space-2) var(--space-4);
			border-width: 1px 0 0;
			border-radius: 0;
			background: var(--bg);
		}
	}
	:global(html[data-phone-dock]) {
		scroll-padding-bottom: var(--space-8);
	}
	:global(html[data-phone-dock] main#main) {
		padding-bottom: calc(var(--space-8) + var(--space-7));
	}
	.dot {
		width: 8px;
		height: 8px;
		border-radius: 50%;
		background: var(--text-2);
	}
	.dot[data-on='true'] {
		background: var(--success);
	}
	.problem {
		color: var(--danger);
	}
</style>
