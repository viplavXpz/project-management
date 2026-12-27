<script lang="ts">
	/**
	 * The person's WhatsApp tab (design §8.4): the thread, how long the rep can write freely, and
	 * the box. Opening it never marks anything handled; sending does (the server clears the Inbox
	 * flag up to what the rep had on screen). It refetches on a live hint about this person, and
	 * when the tab comes back into view, never on a timer.
	 */
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api, sendJson } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import Composer from './Composer.svelte';
	import { refusalText, sendQueue } from './composer';
	import Thread from './Thread.svelte';
	import { newestSeen } from './window';
	import type { WaMessage, WaThread } from './types';

	let { personId, onactiondone }: {
		personId: string;
		/** A message did the lead's due WhatsApp next action: the page asks "What next?" (CRM
		 *  feedback, 14 Dec). */
		onactiondone?: () => void;
	} = $props();

	type Phase = 'loading' | 'ready' | 'claim' | 'gone' | 'failed';

	let thread = $state<WaThread | null>(null);
	let phase = $state<Phase>('loading');
	let sending = $state(false);
	let problem = $state('');
	let more = $state(false);
	let loadingMore = $state(false);
	// "Open with the box ready" (the phone-number menu sends ?compose=1).
	const autofocus = $derived(page.url.searchParams.get('compose') === '1');

	const PAGE = 50;

	async function load() {
		try {
			const res = await api(fetch, `/api/sales/whatsapp/${personId}?limit=${PAGE}`);
			if (res.status === 404) return void (phase = 'gone');
			if (res.status === 409) return void (phase = 'claim');
			if (!res.ok) throw new Error('thread');
			const t = (await res.json()) as WaThread;
			// Keep the older pages already shown; the first page is replaced by the fresh one.
			const fresh = new Set(t.messages.map((m) => m.id));
			const oldest = t.messages[t.messages.length - 1];
			const older = (thread?.messages ?? []).filter((m) => !fresh.has(m.id) && (!oldest || m.at <= oldest.at));
			thread = { ...t, messages: [...t.messages, ...older] };
			more = t.messages.length === PAGE || older.length > 0;
			phase = 'ready';
		} catch {
			if (!thread) phase = 'failed';
		}
	}

	async function older() {
		if (!thread || loadingMore) return;
		const last = thread.messages[thread.messages.length - 1];
		if (!last) return;
		loadingMore = true;
		try {
			const res = await api(fetch, `/api/sales/whatsapp/${personId}?limit=${PAGE}&before=${last.id}`);
			if (!res.ok) return;
			const t = (await res.json()) as WaThread;
			thread = { ...thread, messages: [...thread.messages, ...t.messages] };
			more = t.messages.length === PAGE;
		} finally {
			loadingMore = false;
		}
	}

	// One send at a time, in the order asked: a template pressed while another goes waits for it.
	const queue = sendQueue();
	let sendingTemplate = $state<string | null>(null);
	const post = (body: { text?: string; template?: string }): Promise<boolean> => queue(() => postNow(body));
	async function postNow(body: { text?: string; template?: string }): Promise<boolean> {
		if (!thread) return false;
		sending = true;
		sendingTemplate = body.template ?? null;
		problem = '';
		try {
			const res = await sendJson(fetch, 'POST', `/api/sales/whatsapp/${personId}/send`, { ...body, seen_at: newestSeen(thread.messages) ?? undefined });
			if (res.ok) {
				const sent = (await res.clone().json().catch(() => ({}))) as { next_action_cleared?: boolean };
				await load();
				if (sent.next_action_cleared) onactiondone?.();
				return true;
			}
			const j = (await res.json().catch(() => ({}))) as { code?: string; message?: string };
			problem = refusalText(j.code, j.message);
			// A refusal by WhatsApp is kept in the thread as a message that did not go.
			if (res.status === 502) await load();
			return false;
		} catch {
			problem = 'We could not send that. Check your connection and try again.';
			return false;
		} finally {
			sending = false;
			sendingTemplate = null;
		}
	}

	// Retry waits for its send, so its row stays grey meanwhile and a double press sends once
	// (round 7, 4.5). A refusal is said under the row retried, as on the lead page (4.6).
	async function retry(m: WaMessage): Promise<string> {
		const ok = await (m.template ? post({ template: m.template }) : post({ text: m.body }));
		if (ok) return '';
		const why = problem || 'WhatsApp did not take it. Try again later.';
		problem = '';
		return why;
	}

	onMount(() => {
		void load();
		const visible = () => {
			if (document.visibilityState === 'visible') void load();
		};
		document.addEventListener('visibilitychange', visible);
		return () => document.removeEventListener('visibilitychange', visible);
	});

	$effect(() =>
		onLive(['sales_person'], (changes, reset) => {
			if (reset || changes.some((c) => c.s === personId)) void load();
		})
	);
</script>

<section class="wa" aria-label="WhatsApp" data-testid="wa-tab">
	{#if phase === 'loading'}
		<p class="muted pad" role="status">Loading…</p>
	{:else if phase === 'claim'}
		<p class="muted pad">No rep has this lead yet. Claim them in the Inbox to write.</p>
	{:else if phase === 'gone'}
		<p class="muted pad">We could not find this lead.</p>
	{:else if phase === 'failed' || !thread}
		<p class="muted pad" role="alert">We could not load the messages. <button type="button" class="btn text small" onclick={load}>Try again</button></p>
	{:else}
		<Thread messages={thread.messages} hasMore={more} {loadingMore} {sending} onolder={older} onretry={retry} />
		{#if problem}<p class="problem" role="alert">{problem}</p>{/if}
		<Composer {thread} {sending} {sendingTemplate} {autofocus} onsend={(text) => post({ text })} ontemplate={(name) => post({ template: name })} />
	{/if}
</section>

<style>
	.wa {
		display: flex;
		flex-direction: column;
		border: 1px solid var(--border);
		border-radius: var(--radius-card);
		background: var(--surface-1);
	}
	.pad {
		margin: 0;
		padding: var(--space-4);
	}
	.problem {
		margin: 0;
		padding: 0 var(--space-3) var(--space-2);
		color: var(--danger);
	}
</style>
