<script lang="ts">
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { goto } from '$app/navigation';
	import { qcWatch } from '$lib/review/qc-watch';
	import { ROOM_ENDED, whenRoomGone } from '$lib/review/qc-rules';
	import { landing } from '$lib/nav';
	import { trail } from '$lib/ui/back-history.svelte';
	import { onMount } from 'svelte';

	const client = $derived(page.data.me?.side === 'client');
	// The way out (spec, "Not found, error"): Back to the page before, when it was one of ours,
	// and the person's landing page by its name.
	const home = $derived.by(() => {
		const me = page.data.me;
		if (!me) return { label: 'Back to your projects', href: '/' };
		switch (landing(me)) {
			case 'work':
				return { label: 'Go to My work', href: '/my-work' };
			case 'sales':
				return { label: 'Go to Today', href: '/sales/today' };
			default:
				return { label: 'Go to Home', href: '/' };
		}
	});
	const canGoBack = $derived(!!trail.previous);
	// A checker's room that stopped answering: their words stay; with none typed they go to My work.
	const gone = $derived(page.status === 404 ? whenRoomGone(qcWatch, page.url.pathname, page.data.me?.user_id ?? '') : 'plain');
	const kept = $derived(gone === 'keep' ? (qcWatch?.text ?? '') : '');
	let copied = $state('');
	async function copy() {
		try {
			await navigator.clipboard.writeText(kept);
			copied = 'Copied.';
		} catch {
			copied = 'It could not be copied here: select the text and copy it yourself.';
		}
	}
	$effect(() => {
		if (gone === 'leave') void goto('/my-work');
	});

	// Review 5.5: focus on the heading, and a failed page tries again by itself once the
	// connection is back.
	let box = $state<HTMLElement>();
	onMount(() => {
		box?.querySelector<HTMLElement>('h1')?.focus();
		const online = () => {
			if (page.status !== 404) window.location.assign(page.url.pathname + page.url.search);
		};
		window.addEventListener('online', online);
		return () => window.removeEventListener('online', online);
	});
</script>

<!-- Errors inside the signed-in area keep the shell, the sidebar or the top bar (and the
     preview banner, so an Admin can always exit a preview). -->
<svelte:head>
	<title>{page.status === 404 ? 'Not found' : 'Something went wrong'} · Xperienz</title>
</svelte:head>

<div class="box" bind:this={box}>
	{#if gone === 'keep'}
		<PageHeader title="Only the studio sees this" />
		<p class="muted" role="status" data-testid="qc-gone">{ROOM_ENDED}</p>
		<textarea class="input" rows="4" readonly value={kept} aria-label="Your comment" data-testid="qc-kept"></textarea>
		<p class="muted" role="status">{copied}</p>
		<p>
			<button type="button" class="btn quiet" onclick={copy} data-testid="qc-copy">Copy</button>
			<a class="btn quiet" href="/my-work" data-testid="qc-to-work">Back to My work</a>
		</p>
	{:else if gone === 'leave'}
		<p class="muted" role="status">This check ended. Taking you to My work.</p>
	{:else if page.status === 404}
		<PageHeader title="Not found" />
		<p class="muted">
			This page doesn't exist, or you don't have access to it.{#if client}{' '}If you could open it before, ask your contact at the studio.{/if}
		</p>
	{:else}
		<PageHeader title="Something went wrong" />
		<p class="muted">Please try again in a moment. Check your connection if it keeps happening.</p>
		<p><a class="btn" href={page.url.pathname + page.url.search} data-sveltekit-reload>Try again</a></p>
	{/if}
	{#if client}
		<!-- A client's page stays as it was (R31). -->
		<p><a class="btn quiet" href="/">Back to your projects</a></p>
	{:else}
		<!-- A failed page: "Try again" and one way out, Back when there is a page to go back to
		     (UI audit 23 Dec, no. 51: three ways out read alike). Not found: both ways out. -->
		<p class="ways">
			{#if canGoBack}<button type="button" class="btn quiet" onclick={() => history.back()} data-testid="error-back">Back</button>{/if}
			{#if !canGoBack || page.status === 404}<a class="btn quiet" href={home.href} data-testid="error-home">{home.label}</a>{/if}
		</p>
	{/if}
</div>

<style>
	/* Under today's top bar (a client, the review room) the box stays narrow and centred. */
	:global([data-shell='top']) .box {
		max-width: 28rem;
		margin: var(--space-6) auto;
	}
	.ways {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
	}
</style>
