<!--
	The studio's controls on one comment card of the review page (Plan 4 Slice E): who it is
	assigned to, Assign (a Lead; `AssigneePicker`, or "Assign to me"), and the status actions the
	rules allow (Start, Not changing with a reason the client reads, Reopen, Resolve). It shows
	only what the API will accept: `allowedActions` follows the transition table, rows of a
	pending extra round show "Waiting for a Lead to accept the extra round" instead, and
	`resolve_own` holders see the actions only on comments assigned to them. Everything it reads
	from the page comes through `studio-context`; every write is `invalidate: false` followed by
	the page's `changed()`, so the player never reloads.
-->
<script lang="ts">
	import { api, sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import AssigneePicker from './AssigneePicker.svelte';
	import { allowedActions, reopenLabel } from './board';
	import { getStudioContext } from './studio-context';
	import type { CommentStudio } from './types';

	let { comment, compact = false }: { comment: CommentStudio; compact?: boolean } = $props();

	const ctx = getStudioContext();
	const mutator = useMutator();
	let picking = $state(false);
	let reasoning = $state(false);
	let reason = $state('');
	let message = $state('');
	let people = $state<{ user_id: string; name: string }[] | null>(null);

	const assigneeId = $derived(comment.assignee?.user_id ?? null);
	const rounds = $derived(
		ctx ? [...ctx.waitingRounds].map((id) => ({ id, extra_status: 'pending' as const })) : []
	);
	const actions = $derived(allowedActions(comment, !!ctx?.mayAssign, rounds));
	/** `comment.resolve_any`, or `comment.resolve_own` on a comment assigned to me. */
	const mayAct = $derived(!!ctx && (ctx.mayResolveAny || (ctx.mayResolveOwn && assigneeId === ctx.me)));
	const sent = $derived(comment.status !== 'logged' && comment.status !== 'pending');
	const assigneeText = $derived(
		!comment.assignee
			? 'Not assigned'
			: assigneeId
				? `Assigned to ${comment.assignee.name}`
				: 'Assigned'
	);

	async function loadPeople() {
		if (people || !ctx?.canSeeNames) return;
		const res = await api(fetch, `/api/projects/${encodeURIComponent(ctx.projectId)}/assignable`);
		people = res.ok ? ((await res.json()) as { user_id: string; name: string }[]) : [];
	}

	async function openPicker() {
		picking = !picking;
		if (picking) await loadPeople();
	}

	async function assign(userId: string | null, trigger: HTMLElement | null = null) {
		if (!ctx) return;
		message = '';
		const result = await mutator.run(
			() =>
				sendJson(
					fetch,
					'PUT',
					`/api/projects/${encodeURIComponent(ctx.projectId)}/comments/${encodeURIComponent(comment.id)}/assignee`,
					{ user_id: userId }
				),
			{ invalidate: false, trigger, done: userId ? 'Assigned.' : 'Assignment removed.' }
		);
		if (result.status === 'ok') {
			picking = false;
			ctx.changed();
		} else if (result.status === 'error') message = messageOf(result);
	}

	async function act(action: 'start' | 'not_changing' | 'reopen' | 'resolve', trigger: HTMLElement | null = null) {
		if (!ctx) return;
		message = '';
		const result = await mutator.run(
			() =>
				sendJson(
					fetch,
					'POST',
					`/api/projects/${encodeURIComponent(ctx.projectId)}/comments/${encodeURIComponent(comment.id)}/status`,
					action === 'not_changing' ? { action, reason: reason.trim() } : { action }
				),
			{
				invalidate: false,
				trigger,
				done: { start: 'Started.', not_changing: 'Marked as not changing.', reopen: 'Reopened.', resolve: 'Resolved.' }[action]
			}
		);
		if (result.status === 'ok') {
			reasoning = false;
			reason = '';
			ctx.changed();
		} else if (result.status === 'error') message = messageOf(result);
	}
</script>

{#if ctx && sent}
	<div class="studio-actions" data-testid="studio-card-actions">
		{#if comment.side === 'client' && !compact}
			<p class="muted small" data-testid="assignee-line">{assigneeText}</p>
		{/if}
		{#if actions.waiting}
			<p class="muted small" data-testid="waiting-extra">Waiting for a Lead to accept the extra round</p>
		{:else}
			<div class="row">
				{#if actions.assign}
					<button type="button" class="btn secondary small" aria-expanded={picking} onclick={openPicker} data-testid="assign">
						{comment.assignee ? 'Reassign' : 'Assign'}<span class="sr-only"> this comment</span>
					</button>
					{#if assigneeId !== ctx.me}
						<button
							type="button"
							class="btn secondary small"
							aria-disabled={mutator.busy}
							onclick={(e) => !mutator.busy && assign(ctx.me, e.currentTarget)}
						>
							Assign to me
						</button>
					{/if}
				{/if}
				{#if mayAct}
					{#if actions.start}
						<button type="button" class="btn secondary small" aria-disabled={mutator.busy} onclick={(e) => !mutator.busy && act('start', e.currentTarget)} data-testid="start">
							Start
						</button>
					{/if}
					{#if actions.notChanging}
						<button type="button" class="btn secondary small" aria-expanded={reasoning} onclick={() => (reasoning = !reasoning)} data-testid="not-changing">
							Not changing
						</button>
					{/if}
					{#if actions.reopen}
						<button type="button" class="btn secondary small" aria-disabled={mutator.busy} onclick={(e) => !mutator.busy && act('reopen', e.currentTarget)}>
							{reopenLabel(comment.status)}
						</button>
					{/if}
					{#if actions.resolve}
						<button type="button" class="btn secondary small" aria-disabled={mutator.busy} onclick={(e) => !mutator.busy && act('resolve', e.currentTarget)}>
							Resolve
						</button>
					{/if}
				{/if}
			</div>
			{#if picking}
				{#if people}
					<AssigneePicker {people} current={assigneeId} id="assign-{comment.id}" onpick={(u) => assign(u)} />
				{:else if !ctx.canSeeNames}
					<p class="muted small">Your role cannot see the team's names. Use "Assign to me".</p>
				{:else}
					<p class="muted small" role="status">Loading people…</p>
				{/if}
			{/if}
			{#if reasoning && mayAct}
				<div class="reason">
					<label for="reason-{comment.id}">Why isn't this changing? The client reads it.</label>
					<textarea id="reason-{comment.id}" class="field" rows="2" maxlength="600" bind:value={reason}></textarea>
					<div class="row">
						<button
							type="button"
							class="btn small"
							aria-disabled={mutator.busy || reason.trim() === ''}
							onclick={(e) => !mutator.busy && reason.trim() !== '' && act('not_changing', e.currentTarget)}
						>
							Mark as not changing
						</button>
						<button type="button" class="btn secondary small" onclick={() => ((reasoning = false), (reason = ''))}>Cancel</button>
					</div>
				</div>
			{/if}
		{/if}
		<FormMessage {message} />
	</div>
{/if}

<style>
	.studio-actions {
		display: grid;
		gap: var(--space-1);
		margin-top: var(--space-1);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.small {
		margin: 0;
		font-size: 0.85rem;
	}
	.btn.small {
		min-height: 44px;
	}
	.reason {
		display: grid;
		gap: var(--space-1);
	}
</style>
