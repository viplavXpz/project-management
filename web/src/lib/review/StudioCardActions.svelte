<!--
	The studio's controls on one comment: who has it (click the name to give it to someone else), and for
	the person who makes it the strip **Not started / In progress / Done** ("Done" = made, waiting for the
	next version; the client sees it as fixed only once that version is shared). A Lead Artist finds the same in
	"..." on other people's comments, with Not changing (a reason the client reads), Reopen and Resolve.

	It shows only what the API accepts: `allowedActions` follows the transition table, and comments of an
	extra round nobody has answered show that they wait and nothing else. Everything it reads from the
	page comes through `studio-context`; every write is `invalidate: false` followed by the page's
	`changed()`, so the player never reloads.
-->
<script lang="ts">
	import { api, sendJson } from '$lib/api/client';
	import FormMessage from '$lib/ui/FormMessage.svelte';
	import Icon from '$lib/ui/Icon.svelte';
	import OverflowMenu from '$lib/ui/OverflowMenu.svelte';
	import { CHEVRON_DOWN } from '$lib/ui/icons';
	import { messageOf, useMutator } from '$lib/ui/mutate.svelte';
	import type { MenuEntry } from '$lib/ui/types';
	import { firstName } from '$lib/project/contact';
	import AssigneePicker from './AssigneePicker.svelte';
	import PassOnDialog from '$lib/work/PassOnDialog.svelte';
	import { handedOverLine, type HandedOver } from '$lib/work/pass-on-rules';
	import { allowedActions, reopenLabel } from './board';
	import { getStudioContext } from './studio-context';
	import type { CommentStudio } from './types';

	let { comment, more = [] }: {
		comment: CommentStudio;
		/** The card's own rare actions, in the same menu. */
		more?: MenuEntry[];
	} = $props();

	const ctx = getStudioContext();
	const mutator = useMutator();
	let picking = $state(false);
	let reasoning = $state(false);
	let reason = $state('');
	let message = $state('');
	let people = $state<{ user_id: string; name: string }[] | null>(null);
	let passOpen = $state(false);

	const what = $derived(comment.number != null ? `comment ${comment.number}` : 'note');
	const assigneeId = $derived(comment.assignee?.user_id ?? null);
	const isMine = $derived(!!ctx && assigneeId === ctx.me);
	// Who gave it over and why, as the server says it (studio only).
	const handedOver = $derived((comment.assignee as { handed_over?: HandedOver | null } | null)?.handed_over ?? null);
	// This page showed the comment as mine and someone else has it now: say who, and keep what
	// was typed (the reason of "Not changing") so it is not lost.
	let hadIt = $state(false);
	$effect(() => {
		if (isMine) hadIt = true;
		// It came back to me: nothing to say any more.
		else if (!comment.assignee) hadIt = false;
	});
	const movedTo = $derived(hadIt && !isMine && comment.assignee ? comment.assignee.name : null);
	const rounds = $derived(ctx ? [...ctx.waitingRounds].map((id) => ({ id, extra_status: 'pending' as const })) : []);
	const actions = $derived(allowedActions(comment, !!ctx?.mayAssign, rounds));
	/** `comment.resolve_any`, or `comment.resolve_own` on a comment given to me. */
	const mayAct = $derived(!!ctx && (ctx.mayResolveAny || (ctx.mayResolveOwn && isMine)));
	const sent = $derived(comment.status !== 'logged' && comment.status !== 'pending');
	const client = $derived(comment.side === 'client');
	const workable = $derived(client && (comment.status === 'open' || comment.status === 'in_progress' || comment.status === 'reopened'));
	// Pass on: the holder with `comment.resolve_own`, or whoever gives out comments, on work in hand.
	// Who has it when the dialog opens is where Undo sends it back.
	let passFrom = $state('');
	const mayPass = $derived(!!ctx && workable && !!assigneeId && (ctx.mayAssign || (isMine && ctx.mayResolveOwn)));
	const step = $derived(comment.done ? 'done' : comment.status === 'in_progress' ? 'in_progress' : 'not_started');
	const STEPS = [
		['not_started', 'Not started'],
		['in_progress', 'In progress'],
		['done', 'Done']
	] as const;

	const base = $derived(ctx ? `/api/projects/${encodeURIComponent(ctx.projectId)}/comments/${encodeURIComponent(comment.id)}` : '');

	async function openPicker() {
		picking = !picking;
		if (!picking || people || !ctx?.canSeeNames) return;
		const res = await api(fetch, `/api/projects/${encodeURIComponent(ctx.projectId)}/assignable`).catch(() => null);
		people = res?.ok ? ((await res.json()) as { user_id: string; name: string }[]) : [];
	}

	async function save(call: () => Promise<Response>, done?: string, undo?: () => Promise<Response>) {
		if (!ctx || mutator.busy) return false;
		message = '';
		const result = await mutator.run(call, {
			invalidate: false,
			done,
			undo: undo
				? async () => {
						const res = await undo();
						ctx.changed();
						return res;
					}
				: undefined
		});
		if (result.status === 'ok') ctx.changed();
		else if (result.status === 'error') message = messageOf(result);
		return result.status === 'ok';
	}

	const put = (userId: string | null) => () => sendJson(fetch, 'PUT', `${base}/assignee`, { user_id: userId });
	async function assign(userId: string | null) {
		const before = assigneeId;
		const name = people?.find((p) => p.user_id === userId)?.name;
		const done = userId ? `Given to ${userId === ctx?.me ? 'you' : name ? firstName(name) : 'them'}` : 'Taken back';
		if (await save(put(userId), done, put(before))) picking = false;
	}

	const status = (action: string) => () =>
		sendJson(fetch, 'POST', `${base}/status`, action === 'not_changing' ? { action, reason: reason.trim() } : { action });
	const done = (on: boolean) => () => sendJson(fetch, 'PUT', `${base}/done`, { done: on });

	async function go(to: 'not_started' | 'in_progress' | 'done') {
		if (to === step) return;
		if (to === 'done') return void (await save(done(true), 'Done, waiting for the next version', done(false)));
		if (comment.done && !(await save(done(false)))) return;
		if (to === 'in_progress' && comment.status !== 'in_progress') await save(status('start'));
		else if (to === 'not_started' && comment.status === 'in_progress') await save(status('reopen'));
	}

	async function notChanging() {
		if (reason.trim() === '') return;
		if (await save(status('not_changing'), 'The client reads your reason')) {
			reasoning = false;
			reason = '';
		}
	}

	const menu = $derived.by<MenuEntry[]>(() => {
		if (!mayAct || actions.waiting) return more;
		const out: MenuEntry[] = [];
		if (!isMine && workable) {
			if (actions.start) out.push({ label: 'Start', onselect: () => void go('in_progress') });
			out.push(
				comment.done
					? { label: 'Not done after all', onselect: () => void save(done(false)) }
					: { label: 'Done', onselect: () => void go('done') }
			);
		}
		if (actions.notChanging) out.push({ label: 'Not changing…', onselect: () => (reasoning = true) });
		if (actions.reopen && !(isMine && comment.status === 'in_progress')) {
			out.push({ label: reopenLabel(comment.status), onselect: () => void save(status('reopen'), 'Reopened') });
		}
		if (actions.resolve) out.push({ label: 'Resolve', onselect: () => void save(status('resolve'), 'Resolved') });
		return [...out, ...more];
	});
</script>

{#if ctx && sent}
	<div class="studio" data-testid="studio-card-actions">
		{#if actions.waiting}
			<p data-testid="waiting-extra">Waiting for an answer to the extra round</p>
		{:else}
			<div class="row">
				{#if actions.assign}
					<button type="button" class="btn quiet small who" aria-expanded={picking} onclick={openPicker} data-testid="assign">
						<span data-testid="assignee-line">{comment.assignee ? comment.assignee.name : 'Assign'}</span><span class="sr-only">, {what}</span>
						<Icon path={CHEVRON_DOWN} size={16} />
					</button>
				{:else if client && comment.assignee}
					<p data-testid="assignee-line">{isMine ? 'Yours' : comment.assignee.name}</p>
				{/if}
				<!-- Sized to its words, beside the picker (round 5, ui S7: it took the card's width). -->
				{#if mayPass && !comment.done}
					<button type="button" class="btn quiet small" data-testid="pass-on" onclick={() => ((passFrom = assigneeId ?? ''), (passOpen = true))}>Pass on…<span class="sr-only"> {what}</span></button>
				{/if}
				{#if menu.length > 0}<OverflowMenu label="Work on {what}" items={menu} testid="work-menu" />{/if}
			</div>
			{#if movedTo}
				<p role="status" data-testid="moved-away">{firstName(movedTo)} has this now</p>
			{/if}
			{#if handedOver}<p data-testid="handed-over">{handedOverLine(handedOver)}</p>{/if}
			{#if isMine && mayAct && workable}
				<div class="steps" role="group" aria-label="State of {what}" data-testid="work-strip">
					{#each STEPS as [key, word] (key)}
						<button type="button" aria-pressed={step === key} aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => !mutator.busy && go(key)}>{word}</button>
					{/each}
				</div>
			{/if}
			{#if picking}
				<div class="pick">
					{#if assigneeId !== ctx.me}
						<button type="button" class="btn quiet" aria-disabled={mutator.busy ? 'true' : undefined} onclick={() => assign(ctx.me)}>Give it to me</button>
					{/if}
					{#if people}
						<AssigneePicker {people} current={assigneeId} id="assign-{comment.id}" onpick={(u) => assign(u)} />
					{:else if ctx.canSeeNames}
						<p role="status">Loading people</p>
					{:else}
						<p>Your role cannot see the team's names.</p>
					{/if}
				</div>
			{/if}
			{#if reasoning}
				<div class="pick">
					<label for="reason-{comment.id}">Why isn't this changing? The client reads it.</label>
					<textarea id="reason-{comment.id}" class="input" rows="2" maxlength="600" bind:value={reason}></textarea>
					<div class="row">
						<button type="button" class="btn quiet" aria-disabled={mutator.busy || reason.trim() === '' || movedTo ? 'true' : undefined} onclick={() => !movedTo && notChanging()}>
							Not changing it
						</button>
						<button type="button" class="btn quiet small" onclick={() => ((reasoning = false), (reason = ''))}>Cancel</button>
					</div>
				</div>
			{/if}
		{/if}
		<FormMessage {message} />
	</div>
	<!-- Stays while it is open, even when the comment is no longer this person's: the refusal and what was typed stay. -->
	{#if mayPass || passOpen}
		<PassOnDialog
			bind:open={passOpen}
			projectId={ctx.projectId}
			commentIds={[comment.id]}
			about={comment.number != null ? `Comment ${comment.number}` : 'This note'}
			undoTo={passFrom}
			onchanged={() => ctx.changed()}
		/>
	{/if}
{/if}

<style>
	.studio,
	.pick {
		display: grid;
		gap: var(--space-2);
	}
	p {
		margin: 0;
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.steps {
		display: grid;
		grid-template-columns: repeat(3, auto);
		justify-content: start;
		border: 1px solid var(--control-line);
		border-radius: var(--radius-input);
		width: fit-content;
		max-width: 100%;
	}
	.steps button {
		min-height: var(--hit);
		padding: 0 var(--space-3);
		background: none;
		border: 0;
		border-radius: 7px;
		font: var(--t-label);
		color: var(--text-2);
		cursor: pointer;
	}
	.steps button[aria-pressed='true'] {
		background: var(--surface-3);
		color: var(--text-strong);
	}
	.steps button:focus-visible {
		outline-offset: -2px;
	}
	/* A finger: Assign, Pass on and the small buttons are 44 px high on a phone (review of 13 Dec). */
	@media (max-width: 767px) {
		.studio :global(.btn.small),
		.studio :global(.btn.icon) {
			min-height: 44px;
		}
	}
</style>
