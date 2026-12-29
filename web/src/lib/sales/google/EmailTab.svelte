<script lang="ts">
	/**
	 * The person's Email tab (design §8.5): the conversation with this person and a composer with
	 * templates. Without a Google connection it says so and offers Connect Google. Loads only when
	 * opened; a live hint for the person reloads it (a reply that came in).
	 */
	import { shortWhen } from '$lib/format';
	import { onMount } from 'svelte';
	import { page } from '$app/state';
	import { api } from '$lib/api/client';
	import { onLive } from '$lib/live/connection.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import ConnectGoogle from './ConnectGoogle.svelte';
	import EmailComposer from './EmailComposer.svelte';
	import LinkedText from './LinkedText.svelte';
	import { WHY_NOT } from './composer';
	import type { EmailView } from './types';

	let { personId, onactiondone }: {
		personId: string;
		/** An email did the lead's due Email next action: the page asks "What next?" (CRM feedback,
		 *  14 Dec). */
		onactiondone?: () => void;
	} = $props();
	// Opened for a due Email next action (`?compose=followup`): start from the follow-up template.
	const followUp = $derived(page.url.searchParams.get('compose') === 'followup');

	let view = $state<EmailView | null>(null);
	let failed = $state('');
	let threadId = $state<string | null>(null);

	async function load() {
		try {
			const res = await api(fetch, `/api/sales/email/${personId}`);
			if (!res.ok) {
				failed = res.status === 404 ? 'This person is not in your list.' : 'Email could not be loaded. Try again.';
				return;
			}
			failed = '';
			view = (await res.json()) as EmailView;
		} catch {
			failed = 'Email could not be loaded. Check your connection and try again.';
		}
	}

	onMount(() => {
		load();
		return onLive(['sales_person'], (changes, reset) => {
			if (reset || changes.some((c) => c.s === personId)) load();
		});
	});

	const when = (at: string) => shortWhen(at);
	// Oldest first, so the newest email sits next to the box. In the Inbox the conversation has its
	// own scroll: it opens at that end.
	const threads = $derived(view ? [...view.threads].reverse() : []);
	let history = $state<HTMLDivElement>();
	$effect(() => {
		void threads;
		if (history) history.scrollTop = history.scrollHeight;
	});
	const personBlock = $derived(
		view && !view.can_send && ['no_email', 'opted_out', 'bounced'].includes(view.why_not ?? '') ? WHY_NOT[view.why_not ?? ''] : null
	);
</script>

<section class="email" data-testid="email-tab" aria-label="Email">
	{#if failed}
		<FormMessage message={failed} />
	{:else if !view}
		<p class="quiet">Loading…</p>
	{:else}
		{#if view.google.state !== 'connected'}
			<!-- Back from Google on this tab, not on the page's first one. -->
			<ConnectGoogle status={view.google} returnTo="{page.url.pathname}?tab=email" compact />
		{/if}
		{#if personBlock}
			<p class="quiet" data-testid="email-person-block">{personBlock}</p>
		{/if}

		<!-- svelte-ignore a11y_no_noninteractive_tabindex -->
		<div class="history" role="group" aria-label="Earlier email" tabindex="0" bind:this={history}>
		{#if threads.length === 0}
			<EmptyState line="No email with {view.name} yet." testid="email-empty" />
		{:else}
			<ol class="threads">
				{#each threads as t (t.id)}
					<li class="thread" data-testid="email-thread">
						<header>
							<h3>{t.subject || '(no subject)'}</h3>
							{#if t.mine && view.can_send}
								<button type="button" class="btn quiet" onclick={() => (threadId = t.id)} data-testid="email-reply">Reply</button>
							{/if}
						</header>
						<ol class="messages">
							{#each t.messages as m (m.id)}
								<li class="message" class:in={m.direction === 'in'} data-testid="email-message">
									<p class="meta">
										<span>{m.direction === 'in' ? view.name : m.from}</span>
										<time datetime={m.at}>{when(m.at)}</time>
										{#if m.has_attachments}<span>· with a file</span>{/if}
									</p>
									<!-- Only what we sent is read for links; a received email shows as it came. -->
									<p class="text">{#if m.direction === 'out'}<LinkedText text={m.body_text || m.snippet} skipQuoted />{:else}{m.body_text || m.snippet}{/if}</p>
								</li>
							{/each}
						</ol>
					</li>
				{/each}
			</ol>
		{/if}
		</div>

		{#if view.google.state === 'connected' && !personBlock}
			<EmailComposer
				{personId}
				{view}
				{followUp}
				bind:threadId
				onsent={(done) => {
					void load();
					if (done) onactiondone?.();
				}}
			/>
		{/if}
	{/if}
</section>

<style>
	.email {
		display: grid;
		gap: var(--space-4);
	}
	.quiet {
		color: var(--text-2);
		margin: 0;
	}
	.history {
		min-width: 0;
	}
	.threads,
	.messages {
		list-style: none;
		margin: 0;
		padding: 0;
		display: grid;
		gap: var(--space-3);
	}
	.thread header {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.thread h3 {
		font: var(--t-label);
		margin: 0;
	}
	.message {
		border-left: 3px solid var(--border);
		padding-left: var(--space-3);
	}
	.message.in {
		border-left-color: var(--text-2);
	}
	.meta {
		margin: 0;
		display: flex;
		gap: var(--space-2);
		color: var(--text-2);
		font-size: 0.875rem;
	}
	.text {
		margin: var(--space-1) 0 0;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}
</style>
