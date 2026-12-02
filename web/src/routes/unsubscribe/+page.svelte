<script lang="ts">
	import { page } from '$app/state';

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
		<h1 data-testid="unsub-done">Done</h1>
		<p>You will not get {what} from the studio portal any more. Everything else stays as it was.</p>
		<p class="muted">You can change this in Settings after you sign in.</p>
	{:else if form?.lastChannel}
		<h1 data-testid="unsub-last-channel">We cannot stop these emails</h1>
		<p>
			They are the only way we can reach you about an answer the studio added for you. Sign in to the portal and
			turn on another way of reaching you (WhatsApp) in Settings first.
		</p>
	{:else if !data.valid || form?.done === false}
		<h1 data-testid="unsub-invalid">This link does not work</h1>
		<p>It may be old or incomplete. Sign in and use Settings to choose what you get.</p>
	{:else}
		<h1>Stop {what}?</h1>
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
	h1 {
		margin: 0 0 var(--space-3);
		font: var(--t-title);
		color: var(--text-strong);
	}
	p {
		margin: 0 0 var(--space-4);
	}
	form {
		margin-top: var(--space-5);
	}
</style>
