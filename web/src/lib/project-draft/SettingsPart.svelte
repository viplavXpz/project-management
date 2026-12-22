<!--
	The project's settings, prefilled with the studio's usual ones and marked so: review rounds, who
	sends feedback, who shares with the client, QC, and the kind of project. One line each, and
	"Change" opens the fields.
-->
<script lang="ts">
	import HelperMark from './HelperMark.svelte';
	import Field from '$lib/ui/Field.svelte';
	import Select from '$lib/ui/Select.svelte';
	import { issueText, settingsLines } from './draft';
	import type { DraftEditor } from './editor.svelte';

	let { editor, canShare }: { editor: DraftEditor; canShare: boolean } = $props();

	let open = $state(false);
	const settings = $derived(editor.preview?.settings);
	const assumed = $derived(new Set(editor.preview?.assumed ?? []));
	const lines = $derived(settings ? settingsLines(settings) : []);
	const issues = $derived(
		['round_limit', 'round_mode', 'feedback_send_mode', 'share_by', 'qc_required', 'job_type'].flatMap((f) => editor.issuesAt(f)).filter((x) => x.blocking)
	);
	// Something here cannot go as it is: the fields are shown, with what is wrong.
	$effect(() => {
		if (issues.length > 0) open = true;
	});

	const rounds = $derived(editor.draft.round_limit ?? settings?.round_limit ?? 3);
	const roundMode = $derived(editor.draft.round_mode ?? settings?.round_mode ?? 'project');
	/** The steps that get rounds of their own: review and delivery rows of the plan. */
	const steps = $derived((editor.preview?.plan ?? []).filter((r) => r.kind !== 'internal').length);
	const sendMode = $derived(editor.draft.feedback_send_mode ?? settings?.feedback_send_mode ?? 'any_member');
	const shareBy = $derived(editor.draft.share_by ?? settings?.share_by ?? 'artist');
	const qc = $derived(editor.draft.qc_required ?? settings?.qc_required ?? false);
	const roundsError = $derived(editor.issuesAt('round_limit').map((x) => issueText(x))[0] ?? '');
</script>

<div class="summary" data-testid="draft-settings">
	<ul aria-label="Settings">
		{#each lines as l (l.key)}
			<li>{l.text}{#if assumed.has(l.key)}{' '}<span class="usual">(usual)</span>{/if}<HelperMark {editor} field={l.key} /></li>
		{/each}
	</ul>
	<button type="button" class="btn quiet small" aria-expanded={open} aria-controls="draft-settings-fields" onclick={() => (open = !open)}>
		{open ? 'Done' : 'Change'}<span class="sr-only">{' the settings'}</span>
	</button>
</div>
{#if open}
	<div class="fields" id="draft-settings-fields">
		<Field label="How review rounds are counted" error={editor.issuesAt('round_mode').map((x) => issueText(x))[0] ?? ''}>
			{#snippet children(a)}
				<Select
					value={roundMode}
					options={[
						{ value: 'project', label: 'Shared across the project', hint: 'One count for the whole project' },
						{ value: 'milestone', label: 'On each review milestone', hint: 'Every review milestone gets the same number' }
					]}
					onValueChange={(v) => editor.change({ ...editor.draft, round_mode: v })}
					{...a.kit}
				/>
			{/snippet}
		</Field>
		<Field
			label={roundMode === 'milestone' ? 'Review rounds on each milestone' : 'Review rounds included'}
			width="date"
			error={roundsError}
			hint={rounds === 0
				? 'Every review round needs your OK: each send arrives as an extra round for a Lead Artist to accept.'
				: roundMode === 'milestone'
					? `Each review milestone${steps > 0 ? ` (${steps} in this plan, ${steps * rounds} rounds in all)` : ''} gets ${rounds}. Past that, a send on that milestone arrives as an extra round for a Lead Artist to accept or decline.`
					: 'Past this, a send arrives as an extra round for a Lead Artist to accept or decline.'}
		>
			{#snippet children(a)}
				<input
					class="input"
					type="number"
					min="0"
					max="20"
					step="1"
					inputmode="numeric"
					value={editor.draft.round_limit ?? ''}
					placeholder={String(settings?.round_limit ?? 3)}
					oninput={(e) => {
						const n = e.currentTarget.valueAsNumber;
						editor.change({ ...editor.draft, round_limit: Number.isFinite(n) ? n : null }, { typing: true });
					}}
					{...a.input}
				/>
			{/snippet}
		</Field>
		<Field label="Who can send feedback">
			{#snippet children(a)}
				<Select
					value={sendMode}
					options={[
						{ value: 'any_member', label: 'Anyone at the client' },
						{ value: 'client_lead_only', label: 'Only client leads' }
					]}
					onValueChange={(v) => editor.change({ ...editor.draft, feedback_send_mode: v })}
					{...a.kit}
				/>
			{/snippet}
		</Field>
		{#if canShare}
			<Field label="Who shares with the client">
				{#snippet children(a)}
					<Select
						value={shareBy}
						options={[
							{ value: 'artist', label: 'The artist', hint: 'Artists share their own versions' },
							{ value: 'lead', label: 'The Lead Artist', hint: 'Versions wait for the Lead Artist' }
						]}
						onValueChange={(v) => editor.change({ ...editor.draft, share_by: v })}
						{...a.kit}
					/>
				{/snippet}
			</Field>
			<Field label="QC by a colleague">
				{#snippet children(a)}
					<Select
						value={qc ? 'required' : 'optional'}
						options={[
							{ value: 'optional', label: 'Optional', hint: 'Artists may share without it' },
							{ value: 'required', label: 'Required', hint: 'Sharing waits for QC' }
						]}
						onValueChange={(v) => editor.change({ ...editor.draft, qc_required: v === 'required' })}
						{...a.kit}
					/>
				{/snippet}
			</Field>
		{:else}
			<p class="quiet">Sharing and QC stay as they are for a new project: you can't change them.</p>
		{/if}
		<Field label="Kind of project" optional error={editor.issuesAt('job_type').map((x) => issueText(x))[0] ?? ''}>
			{#snippet children(a)}
				<input
					class="input"
					type="text"
					maxlength="60"
					autocomplete="off"
					value={editor.draft.job_type ?? ''}
					oninput={(e) => editor.change({ ...editor.draft, job_type: e.currentTarget.value }, { typing: true })}
					{...a.input}
				/>
			{/snippet}
		</Field>
		{#each issues.filter((x) => x.field !== 'round_limit' && x.field !== 'job_type') as x, k (`${x.code}-${x.field}-${k}`)}
			<p class="bad" role="alert">{issueText(x)}</p>
		{/each}
	</div>
{/if}

<style>
	.summary {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-3);
	}
	ul {
		display: grid;
		gap: var(--space-1);
		margin: 0;
		padding: 0;
		list-style: none;
		color: var(--text-strong);
	}
	.usual,
	.quiet {
		font: var(--t-label);
		font-weight: 400;
		color: var(--text-2);
	}
	.fields {
		display: grid;
		gap: var(--space-3);
		margin-top: var(--space-4);
	}
	.fields :global(.fld + .fld) {
		margin: 0;
	}
	.quiet,
	.bad {
		margin: 0;
	}
	.bad {
		font: var(--t-label);
		font-weight: 400;
		color: var(--danger);
	}
</style>
