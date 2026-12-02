<!--
	Showcase of the UI kit (src/lib/ui): every wrapper once, for the browser suite
	tests/e2e/ui-kit.spec.ts and for looking at. 404 unless PUBLIC_TEST_HARNESS=1.
-->
<script lang="ts">
	import Combobox from '$lib/ui/Combobox.svelte';
	import DatePicker from '$lib/ui/DatePicker.svelte';
	import DateRangePicker from '$lib/ui/DateRangePicker.svelte';
	import Dialog from '$lib/ui/Dialog.svelte';
	import Menu from '$lib/ui/Menu.svelte';
	import Popover from '$lib/ui/Popover.svelte';
	import Select from '$lib/ui/Select.svelte';
	import Tabs from '$lib/ui/Tabs.svelte';
	import Tooltip from '$lib/ui/Tooltip.svelte';
	import Redesign from './Redesign.svelte';
	import type { DayRange } from '$lib/ui/types';

	const roles = [
		{ value: 'lead', label: 'Lead', hint: 'Runs the project' },
		{ value: 'artist', label: 'Artist' },
		{ value: 'client', label: 'Client viewer', disabled: true }
	];
	const people = [
		{ value: 'asha', label: 'Asha Rao', hint: 'asha@xperie.nz' },
		{ value: 'ben', label: 'Ben Mathew', hint: 'ben@xplorazzi.com' },
		{ value: 'chitra', label: 'Chitra Nair', hint: 'chitra@xperie.nz' }
	];

	let role = $state('');
	let person = $state('');
	let team = $state<string[]>([]);
	let tab = $state<string | undefined>();
	let due = $state('');
	let window = $state<DayRange>({ start: '', end: '' });
	let dialogOpen = $state(false);
	let dialogRole = $state('');
	let dialogDay = $state('');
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
	<h1>UI kit</h1>
	<p class="muted">Every wrapper in <code>src/lib/ui</code>. Last menu action: <span data-testid="last-action">{last}</span></p>

	<section aria-labelledby="k-dialog" data-testid="kit-dialog">
		<h2 id="k-dialog">Dialog</h2>
		<button type="button" class="btn" data-testid="open-dialog" onclick={() => (dialogOpen = true)}>Open dialog</button>
		<Dialog bind:open={dialogOpen} title="Assign the review" description="Pick a role and a day. Escape closes this window.">
			<label class="field-label" for="dlg-role">Role</label>
			<Select id="dlg-role" bind:value={dialogRole} options={roles} />
			<p class="label-gap"><span class="field-label" id="dlg-day-l">Day</span></p>
			<DatePicker bind:value={dialogDay} label="Day" />
			<div class="ui-dialog__actions">
				<button type="button" class="btn secondary" onclick={() => (dialogOpen = false)}>Cancel</button>
				<button type="button" class="btn" onclick={() => (dialogOpen = false)}>Save</button>
			</div>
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
				<button {...props} type="button" class="btn secondary">About delivery</button>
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
				<button {...props} type="button" class="btn secondary icon" aria-label="Copy the link">⧉</button>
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
</div>
<div class="redesign"><Redesign /></div>

<style>
	.kit {
		max-width: 40rem;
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
	.label-gap {
		margin: var(--space-3) 0 0;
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
		width: 44px;
		padding: 0;
	}
</style>
