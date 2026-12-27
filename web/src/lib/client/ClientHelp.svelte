<script lang="ts">
	/**
	 * The client's Help: a few short answers from what the app really does, and a way to write to
	 * the studio (the project's contact). Nothing about prices or terms.
	 */
	import { firstName } from '$lib/project/contact';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import { helpAnswers, mailTo } from './words';

	let { projects }: {
		projects: { id: string; name: string; contact?: { name: string; email?: string | null } | null; roundLimit: number | null }[];
	} = $props();

	const limits = $derived([...new Set(projects.map((p) => p.roundLimit).filter((n): n is number => n != null))]);
	const answers = $derived(helpAnswers(limits.length === 1 ? { limit: limits[0] } : null));
	const several = $derived(projects.length > 1);
</script>

<div class="page" data-testid="client-help">
	<PageHeader title="Help" />
	<section aria-labelledby="answers-h">
		<h2 id="answers-h" class="sr-only">Answers</h2>
		{#each answers as a (a.id)}
			<details data-testid="help-answer">
				<summary>{a.question}</summary>
				{#each a.text as para, i (i)}<p>{para}</p>{/each}
			</details>
		{/each}
	</section>

	<section class="write" aria-labelledby="write-h" data-testid="write-to-studio">
		<h2 id="write-h">Write to the studio</h2>
		{#if projects.length === 0}
			<p>When you are on a project, the person to write to is named here.</p>
		{:else}
			<ul role="list">
				{#each projects as p (p.id)}
					{@const link = mailTo(p.contact, `About ${p.name}`)}
					<li>
						{#if p.contact}
							<span class="who">{#if several}<strong>{p.name}</strong>{': '}{/if}{p.contact.name}</span>
							{#if link}
								<a class="btn quiet" href={link} aria-label="Write to {firstName(p.contact.name)} about {p.name}">Write to {firstName(p.contact.name)}</a>
							{:else}
								<span class="note">No email address is kept for this contact. Use the studio's usual way of reaching you.</span>
							{/if}
						{:else}
							<span class="who">{#if several}<strong>{p.name}</strong>{': '}{/if}Reply to any email from the studio about this project: it reaches the team.</span>
						{/if}
					</li>
				{/each}
			</ul>
		{/if}
	</section>
</div>

<style>
	.page {
		max-width: 720px;
		margin: 0 auto;
	}
	section {
		margin: 0 0 var(--space-6);
	}
	details {
		border-bottom: 1px solid var(--border);
	}
	details:first-of-type {
		border-top: 1px solid var(--border);
	}
	summary {
		display: flex;
		align-items: center;
		min-height: var(--hit);
		padding: var(--space-2) 0;
		font: var(--t-strong);
		color: var(--text-strong);
		cursor: pointer;
	}
	details p {
		margin: 0 0 var(--space-3);
		color: var(--text);
	}
	h2 {
		margin: 0 0 var(--space-2);
		font: var(--t-head);
		color: var(--text-strong);
	}
	ul {
		list-style: none;
		margin: 0;
		padding: 0;
	}
	li {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2) var(--space-4);
		padding: var(--space-3) 0;
		border-bottom: 1px solid var(--border);
	}
	.note {
		color: var(--text-2);
	}
	@media (max-width: 767px) {
		li .btn {
			width: 100%;
		}
	}
</style>
