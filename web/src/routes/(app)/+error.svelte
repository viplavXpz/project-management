<script lang="ts">
	import { page } from '$app/state';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { goto } from '$app/navigation';
	import { qcWatch } from '$lib/review/qc-watch';
	import { ROOM_ENDED, whenRoomGone } from '$lib/review/qc-rules';

	const client = $derived(page.data.me?.side === 'client');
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
</script>

<!-- Errors inside the signed-in area keep the header (and the preview banner, so an Admin can
     always exit a preview). -->
<svelte:head>
	<title>{page.status === 404 ? 'Not found' : 'Something went wrong'} · Xperienz</title>
</svelte:head>

<div class="box">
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
	<p><a class="btn quiet" href="/">Back to your projects</a></p>
</div>

<style>
	.box {
		max-width: 28rem;
		margin: var(--space-6) auto;
	}
</style>
