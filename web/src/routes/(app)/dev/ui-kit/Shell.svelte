<!-- The new shell's pieces (UI redesign Part 1, Task S2) with sample data: the sidebar open,
     folded and in Settings, its foot, and the phone's strip, bottom bar and More sheet. Each sits
     in a frame (a `transform` keeps the bar's `position: fixed` inside it). -->
<script lang="ts">
	import { mainGroups, settingsGroups, barItems, brandName } from '$lib/shell/items';
	import BottomBar from '$lib/shell/BottomBar.svelte';
	import MoreSheet from '$lib/shell/MoreSheet.svelte';
	import Sidebar from '$lib/shell/Sidebar.svelte';
	import TopStrip from '$lib/shell/TopStrip.svelte';
	import SetupBlock from '$lib/shell/SetupBlock.svelte';
	import type { NavCounts } from '$lib/shell/counts.svelte';
	import { assistant } from '$lib/assistant/instance';
	import { phone } from '$lib/sales/calls/phone.svelte';
	import type { MenuEntry } from '$lib/ui/types';

	const SALES = ['sales.use', 'sales.see_all', 'sales.assign', 'sales.import', 'sales.settings', 'sales.numbers', 'sales.calling_admin'];
	const ADMIN = {
		side: 'studio',
		studio_caps: ['project.view', 'project.create', 'schedule.view_all', 'work.status_own', 'users.manage', 'roles.manage', 'settings.manage', 'audit.view'],
		sales_caps: SALES
	};
	const REP = { side: 'studio', studio_caps: [], sales_caps: ['sales.use'] };
	const counts: NavCounts = { home: 5, my_work: 2, today: { called: 18, target: 50, due: 0 }, inbox: 2, parked: 1 };

	let last = $state('none');
	const account: MenuEntry[] = [
		{ label: 'Help', href: '#help' },
		{ label: 'Sign out', onselect: () => (last = 'sign out') },
		{ label: 'Leave the preview', onselect: () => (last = 'leave the preview') }
	];

	let folded = $state(false);
	const adminMain = mainGroups(ADMIN, '/sales/inbox', false);
	const adminSettings = settingsGroups(ADMIN, '/settings/people');
	const repMain = mainGroups(REP, '/sales/today', false);

	let moreOpen = $state(false);
	let moreButton = $state<HTMLButtonElement>();

	/** The foot's phone row, as during a call (the real one follows `PhoneDock`). */
	function pretendCall() {
		phone.set({ calling: true, dock: 'ready', onCall: true, onCallSince: Date.now() - 134_000, problem: null });
	}
	function pretendProblem() {
		phone.set({ calling: true, dock: 'offline', onCall: false, onCallSince: null, problem: 'The microphone is blocked. Allow it in the browser and reload.' });
	}
	function pretendReady() {
		phone.set({ calling: true, dock: 'ready', onCall: false, onCallSince: null, problem: null });
	}
</script>

<section class="shell" aria-labelledby="k-shell" data-testid="kit-shell">
	<h2 id="k-shell">Shell</h2>
	<p class="muted">
		The sidebar (236 px, folded 64 px), its foot, and the phone's top strip, bottom bar and More. Last action: <span data-testid="shell-last">{last}</span>
	</p>
	<div class="buttons">
		<button type="button" class="btn quiet" onclick={pretendReady}>Show the phone as ready</button>
		<button type="button" class="btn quiet" onclick={pretendCall}>Show the phone on a call</button>
		<button type="button" class="btn quiet" onclick={pretendProblem}>Show the phone offline with a problem</button>
		<!-- Sample only: the panel opens; a question would still ask the server. -->
		<button type="button" class="btn quiet" onclick={() => (assistant.available = true)}>Show Ask as on</button>
	</div>

	<div class="row">
		<div class="frame side" data-testid="kit-sidebar-open">
			<Sidebar
				groups={adminMain}
				brand={brandName(adminMain)}
				person="Asha Rao"
				role="Admin"
				{account}
				{folded}
				onfold={() => (folded = !folded)}
				{counts}
				problems={2}
				settingsHref="/settings/health"
			>
				{#snippet setup({ folded: f })}
					<SetupBlock block={{ text: 'Setup: 3 of 7', href: '#setup', icon: 'list-check', progress: 3 / 7 }} folded={f} />
				{/snippet}
			</Sidebar>
		</div>
		<div class="frame side" data-testid="kit-sidebar-folded">
			<Sidebar groups={adminMain} brand={brandName(adminMain)} person="Asha Rao" role="Admin" {account} folded onfold={() => {}} {counts} problems={2} />
		</div>
		<div class="frame side" data-testid="kit-sidebar-settings">
			<Sidebar
				groups={adminSettings}
				mode="settings"
				brand={brandName(adminMain)}
				person="Asha Rao"
				role="Admin"
				{account}
				onfold={() => {}}
				backHref="/sales/inbox"
			/>
		</div>
		<div class="frame phone" data-testid="kit-phone">
			<TopStrip brand={brandName(repMain)} />
			<div class="page">
				<p class="muted">A rep's phone: the first three items and More.</p>
			</div>
			<BottomBar items={barItems(repMain)} {counts} onmore={() => (moreOpen = true)} {moreOpen} bind:moreButton />
		</div>
	</div>
	<MoreSheet bind:open={moreOpen} groups={repMain} settings="/settings/notifications" {account} person="Ravi Kumar" role="Sales rep" {counts} returnFocus={() => moreButton} />
</section>

<style>
	.shell {
		display: grid;
		gap: var(--space-3);
		padding: 0 var(--space-4) var(--space-7);
	}
	.buttons {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
	}
	.row {
		display: flex;
		flex-wrap: wrap;
		align-items: flex-start;
		gap: var(--space-5);
	}
	.frame {
		position: relative;
		/* Fixed and sticky pieces stay inside the frame. */
		transform: translateZ(0);
		height: 760px;
		overflow: hidden;
		border: 1px dashed var(--control-line);
		border-radius: var(--radius-card);
		background: var(--bg);
	}
	.frame.side {
		display: flex;
	}
	.frame :global(.sidebar) {
		height: 100%;
	}
	.frame.phone {
		width: min(390px, 100%);
		height: 640px;
		overflow-y: auto;
	}
	.page {
		padding: var(--space-4);
	}
</style>
