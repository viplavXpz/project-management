<script lang="ts">
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';

	let { data, form } = $props();
	const q = $derived(page.url.searchParams);
	const what = $derived(data.category ? `${data.category} emails` : 'these emails');
</script>

<svelte:head>
	<title>Stop emails · Xperienz</title>
	<meta name="robots" content="noindex" />
</svelte:head>

<main class="wrap">
	{#if form?.done}
		<div data-testid="unsub-done"><PageHeader title="Done" /></div>
		<p>You will not get {what} from the studio portal any more. Everything else stays as it was.</p>
		<p class="muted">You can change this in Settings after you sign in.</p>
	{:else if form?.lastChannel}
		<div data-testid="unsub-last-channel"><PageHeader title="We cannot stop these emails" /></div>
		<p>
			They are the only way we can reach you about an answer the studio added for you. Sign in to the portal and
			turn on another way of reaching you (WhatsApp) in Settings first.
		</p>
	{:else if !data.valid || form?.done === false}
		<div data-testid="unsub-invalid"><PageHeader title="This link does not work" /></div>
		<p>It may be old or incomplete. Sign in and use Settings to choose what you get.</p>
	{:else}
		<PageHeader title="Stop {what}?" />
		<p>You will still get everything else.</p>
		<form method="POST">
			{#each ['u', 'c', 'ch', 't'] as k (k)}
				<input type="hidden" name={k} value={q.get(k) ?? ''} />
			{/each}
			<button class="btn" type="submit" data-testid="unsub-button">Stop {what}</button>
		</form>
	{/if}
</main>

<style>
	.wrap {
		max-width: 32rem;
		margin: var(--space-8) auto;
		padding: 0 var(--space-4);
	}
	p {
		margin: 0 0 var(--space-4);
	}
	form {
		margin-top: var(--space-5);
	}
</style>
