<!--
	Showcase of the UI kit (src/lib/ui): every wrapper once, for the browser suite
	tests/e2e/ui-kit.spec.ts and for looking at. 404 unless PUBLIC_TEST_HARNESS=1.
-->
<script lang="ts">
	import Combobox from '$lib/ui/Combobox.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Field from '$lib/ui/Field.svelte';
	import EmptyState from '$lib/ui/EmptyState.svelte';
	import ActionButton from '$lib/ui/ActionButton.svelte';
	import List from '$lib/ui/List.svelte';
	import PageHeader from '$lib/ui/PageHeader.svelte';
	import ListRow from '$lib/ui/ListRow.svelte';
	import Status from '$lib/ui/Status.svelte';
	import type { StatusKind } from '$lib/ui/icons';
	import Menu from '$lib/ui/Menu.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import Select from '$lib/ui/Select.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import Redesign from './Redesign.svelte';
	import DataTableSample from '$lib/ui/table/Sample.svelte';
	import Shell from './Shell.svelte';
	import type { DayRange } from '$lib/ui/types';

	const roles = [
		{ value: 'lead', label: 'Lead Artist', hint: 'Runs the project' },
		{ value: 'artist', label: 'Artist' },
		{ value: 'client', label: 'Client viewer', disabled: true }
	];
	const people = [
		{ value: 'asha', label: 'Asha Rao', hint: 'asha@xperie.nz' },
		{ value: 'ben', label: 'Ben Mathew', hint: 'ben@xplorazzi.com' },
		{ value: 'chitra', label: 'Chitra Nair', hint: 'chitra@xperie.nz' }
	];

	const LONG = 'Concept boards for the Lumen launch film, second pass';
	const longOptions = [
		{ value: 'long', label: LONG },
		{ value: 'short', label: 'Final delivery' }
	];
	const statusKinds: StatusKind[] = ['not_started', 'in_progress', 'with_client', 'done', 'at_risk', 'late', 'neutral'];
	let longValue = $state('long');
	let longDay = $state('2026-12-23');
	let boxStatus = $state<StatusKind>('in_progress');

	let role = $state('');
	let person = $state('');
	let team = $state<string[]>([]);
	let tab = $state<string | undefined>();
	let due = $state('');
	let window = $state<DayRange>({ start: '', end: '' });
	let dialogOpen = $state(false);
	let dialogRole = $state('');
	let dialogDay = $state('');
	let dialogNote = $state('');
	let dialogError = $state('');
	function saveDialog(event: SubmitEvent) {
		event.preventDefault();
		dialogError = dialogRole ? '' : 'Choose a role.';
		if (!dialogError) dialogOpen = false;
	}
	let popoverOpen = $state(false);
	let pinOpen = $state(false);
	let pin = $state({ x: 0, y: 0 });
	let last = $state('none');

	function dropPin(event: MouseEvent) {
		pin = { x: event.clientX, y: event.clientY };
		pinOpen = true;
	}
</script>

<svelte:head><title>UI kit · Xperienz</title></svelte:head>

<div class="kit">
	<PageHeader title="UI kit" meta="Every wrapper in src/lib/ui." />
	<p class="muted">Last menu action: <span data-testid="last-action">{last}</span></p>

	<section aria-labelledby="k-dialog" data-testid="kit-dialog">
		<h2 id="k-dialog">Dialog</h2>
		<button type="button" class="btn" data-testid="open-dialog" onclick={() => (dialogOpen = true)}>Open dialog</button>
		<!-- The form dialog as every screen builds it (17 Dec): Field (label on top, the error under
		     it), ui-form, the action row (Cancel, then the one filled button), and `dirty` so typed
		     words are not thrown away by Escape. -->
		<Dialog bind:open={dialogOpen} title="Assign the review" description="Pick a role and a day. Escape closes this window." dirty={dialogNote.trim() !== ''}>
			<form class="ui-form" novalidate onsubmit={saveDialog}>
				<Field label="Role" error={dialogError}>
					{#snippet children(a)}<Select bind:value={dialogRole} options={roles} {...a.kit} />{/snippet}
				</Field>
				<Field label="Day" width="date" optional>
					{#snippet children(a)}<DatePicker bind:value={dialogDay} label="Day" {...a.kit} />{/snippet}
				</Field>
				<Field label="Note" width="full" optional hint="The artist sees it with the review.">
					{#snippet children(a)}<textarea class="input" rows="2" bind:value={dialogNote} {...a.input}></textarea>{/snippet}
				</Field>
				<div class="ui-dialog__actions">
					<button type="button" class="btn quiet" onclick={() => (dialogOpen = false)}>Cancel</button>
					<button type="submit" class="btn">Save</button>
				</div>
			</form>
		</Dialog>
	</section>

	<section aria-labelledby="k-menu" data-testid="kit-menu">
		<h2 id="k-menu">Menu</h2>
		<Menu
			label="Actions for Final 2"
			items={[
				{ label: 'Rename', onselect: () => (last = 'rename') },
				{ label: 'Duplicate', onselect: () => (last = 'duplicate') },
				{ type: 'separator' },
				{ label: 'Take back', danger: true, onselect: () => (last = 'take back') }
			]}
		/>
	</section>

	<section aria-labelledby="k-select" data-testid="kit-select">
		<h2 id="k-select">Select</h2>
		<label class="field-label" for="kit-role">Role</label>
		<Select id="kit-role" bind:value={role} options={roles} name="role" />
		<p>Chosen: <span data-testid="select-value">{role || 'none'}</span></p>
	</section>

	<section aria-labelledby="k-combo" data-testid="kit-combobox">
		<h2 id="k-combo">Combobox</h2>
		<label class="field-label" for="kit-person">Artist</label>
		<Combobox id="kit-person" bind:value={person} options={people} />
		<p>Chosen: <span data-testid="combo-value">{person || 'none'}</span></p>
		<label class="field-label" for="kit-team">Team</label>
		<Combobox id="kit-team" multiple bind:values={team} options={people} />
		<p>Team: <span data-testid="combo-values">{team.join(',') || 'none'}</span></p>
	</section>

	<section aria-labelledby="k-pop" data-testid="kit-popover">
		<h2 id="k-pop">Popover</h2>
		<Popover bind:open={popoverOpen} label="More about delivery">
			{#snippet trigger({ props })}
				<button {...props} type="button" class="btn quiet">About delivery</button>
			{/snippet}
			<p>Finals are released to the client one version at a time.</p>
			<label class="field-label" for="pop-note">Note</label>
			<input id="pop-note" class="input" />
		</Popover>
		<p class="muted">Click the grey box to drop a pin: a popover anchored to a point.</p>
		<button type="button" class="stage" data-testid="pin-stage" aria-label="Drop a comment pin on the frame" onclick={dropPin}></button>
		<Popover bind:open={pinOpen} label="Comment at this point" anchor={pin}>
			<label class="field-label" for="pin-text">Comment</label>
			<textarea id="pin-text" class="input" rows="2"></textarea>
		</Popover>
	</section>

	<section aria-labelledby="k-tip" data-testid="kit-tooltip">
		<h2 id="k-tip">Tooltip</h2>
		<Tooltip text="Copy the link">
			{#snippet children({ props })}
				<button {...props} type="button" class="btn quiet icon" aria-label="Copy the link">⧉</button>
			{/snippet}
		</Tooltip>
	</section>

	<section aria-labelledby="k-tabs" data-testid="kit-tabs">
		<h2 id="k-tabs">Tabs</h2>
		<Tabs
			bind:value={tab}
			label="Project sections"
			tabs={[
				{ value: 'overview', label: 'Overview' },
				{ value: 'files', label: 'Files' },
				{ value: 'history', label: 'History' }
			]}
		>
			{#snippet panel(value)}
				<p>The {value} panel.</p>
			{/snippet}
		</Tabs>
	</section>

	<section aria-labelledby="k-date" data-testid="kit-date">
		<h2 id="k-date">DatePicker</h2>
		<p class="field-label">Due date</p>
		<DatePicker bind:value={due} label="Due date" clearable />
		<p>Chosen: <span data-testid="date-value">{due || 'none'}</span></p>
		<h2 id="k-range">DateRangePicker</h2>
		<p class="field-label">Delivery window</p>
		<DateRangePicker bind:value={window} label="Delivery window" clearable />
		<p>Chosen: <span data-testid="range-value">{window.start || 'none'} to {window.end || 'none'}</span></p>
	</section>

	<section aria-labelledby="k-long" data-testid="kit-long">
		<h2 id="k-long">Long values</h2>
		<p class="muted">A 60-character name in a 220 px box: it ends in "…", the arrow stays inside, the full text shows on hover.</p>
		<div class="narrow">
			<label class="field-label" for="kit-long-select">Milestone</label>
			<Select id="kit-long-select" bind:value={longValue} options={longOptions} />
			<p class="field-label">Delivery day</p>
			<DatePicker bind:value={longDay} label="Delivery day" text={LONG} clearable min="2026-12-01" max="2026-12-31" />
		</div>
	</section>

	<section aria-labelledby="k-greyed" data-testid="kit-greyed">
		<h2 id="k-greyed">Greyed main button and checkbox</h2>
		<ActionButton action={{ label: 'Save', reason: 'Nothing has changed yet.', testid: 'greyed-save' }} />
		<label class="check"><input type="checkbox" data-testid="kit-check" /> Send me a copy</label>
	</section>

	<section aria-labelledby="k-pills" data-testid="kit-pills">
		<h2 id="k-pills">Status pills</h2>
		<p class="pills">
			{#each statusKinds as k (k)}<Status kind={k} text={k === 'neutral' ? 'Built-in' : undefined} />{/each}
			<Status kind={boxStatus} label="Status of Modelling" options={['not_started', 'in_progress', 'done']} onchange={(k) => (boxStatus = k)} />
		</p>
	</section>

	<section aria-labelledby="k-lists" data-testid="kit-lists">
		<h2 id="k-lists">Lists</h2>
		<List label="Needs you" count={4} note="oldest first">
			<ListRow name="Meera is double-booked" tone="red" detail="28 Nov to 7 Dec, Lumen film and Orbit spot" href="#fix" />
			<ListRow name="Send the plan" tone="orange" detail="Alpha" href="#plan" action={{ label: 'Send', onclick: () => (last = 'send') }} menu={[{ label: 'Copy message', onselect: () => (last = 'copy') }]} />
			<ListRow name="Lumen Studios" tone="blue" detail="new date for Final delivery, day 1 of 3" href="#date" />
			<ListRow name="Atlas reel" tone="green" detail="on track" href="#atlas">
				{#snippet status()}<Status kind="done" />{/snippet}
			</ListRow>
			<ListRow name="Plain row without a dot" detail="no tone" href="#plain" />
		</List>
		<List
			label="People"
			count={2}
			testid="kit-columns"
			columns={{ name: 'Person', detail: 'Next step', date: 'Due', status: 'Status', action: '', menu: true }}
			filtered={{ note: 'Showing 2 of 41', onclear: () => (last = 'clear filters') }}
		>
			<ListRow name="Asha Rao" detail="Send the plan" date="Sun 29 Nov" action={{ label: 'Send', onclick: () => (last = 'send') }} menu={[{ label: 'Copy message', onselect: () => (last = 'copy') }]}>
				{#snippet status()}<Status kind="late" text="3 days late" />{/snippet}
			</ListRow>
			<ListRow name="Ben Mathew" detail="Call back" date="Mon 30 Nov" action={null} menu={[]}>
				{#snippet status()}<Status kind="done" />{/snippet}
			</ListRow>
		</List>
		<List label="Finished" count={0}>
			{#snippet empty()}<EmptyState line="Nothing finished yet." />{/snippet}
		</List>
	</section>
</div>
<div class="redesign"><Redesign /></div>
<Shell />
<!-- Last on the page: on a phone its rows are the page's own and load 100 at a time as they near the
     view, so anything below it moves down by thousands of pixels while a spec works there (a menu
     open on the kit's top bar went with its button out of the window). -->
<DataTableSample />

<style>
	.kit {
		max-width: 60rem;
		margin: 0 auto;
		padding: var(--space-4);
		display: grid;
		gap: var(--space-5);
	}
	section {
		display: grid;
		gap: var(--space-2);
		justify-items: start;
	}
	[data-testid='kit-lists'] {
		justify-items: stretch;
	}
	section > :global(*) {
		max-width: 100%;
	}
	.field-label {
		font-weight: 600;
		color: var(--text-strong);
	}
	.redesign {
		margin-top: var(--space-7);
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-6);
	}
	.narrow {
		width: 220px;
		display: grid;
		grid-template-columns: minmax(0, 1fr);
		gap: var(--space-2);
	}
	.pills {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-3);
		align-items: center;
	}
	.stage {
		width: 100%;
		min-height: 120px;
		background: var(--surface-3);
		border: 1px dashed var(--text-2);
		border-radius: var(--radius-input);
		cursor: crosshair;
	}
	.icon {
		width: var(--hit-icon);
		padding: 0;
	}
</style>
