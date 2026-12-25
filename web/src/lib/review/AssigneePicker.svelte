<!--
	Pick who a comment goes to (Plan 4 Slice E, D27): a combobox over the project's studio people
	(`GET …/assignable`, which needs `comment.assign` and `people.view_artist_names`). "Nobody"
	takes the assignment back. The page decides what to do with the choice (`onpick`); this
	control never writes by itself, so the board can use it for one row or for a whole selection.
	`nobody={false}` (a dialog that only gives) has no "Nobody", and reports every pick, an emptied
	box as `null`, so what the box shows and what the caller does never differ (round 3, ux 6).
-->
<script lang="ts">
	import Combobox from '$lib/ui/Combobox.svelte';

	let {
		people,
		current = null,
		label = 'Assign to',
		id,
		nobody = true,
		onpick
	}: {
		people: { user_id: string; name: string }[];
		/** The current assignee's id, when there is one. */
		current?: string | null;
		label?: string;
		id?: string;
		/** Offer "Nobody (take it back)". Without it every change is reported, `null` when emptied. */
		nobody?: boolean;
		/** The chosen person's id, or `null` for "Nobody" (or an emptied box, see `nobody`). */
		onpick: (userId: string | null) => void;
	} = $props();

	const NOBODY = '__nobody__';
	let value = $state('');
	const options = $derived([
		...(nobody ? [{ value: NOBODY, label: 'Nobody (take it back)' }] : []),
		...people.map((p) => ({ value: p.user_id, label: p.name }))
	]);

	function changed(v: string | string[]) {
		const picked = Array.isArray(v) ? (v[0] ?? '') : v;
		if (!nobody) {
			onpick(picked || null);
			return;
		}
		if (!picked) return;
		const next = picked === NOBODY ? null : picked;
		if (next === current) return;
		onpick(next);
	}
</script>

<Combobox {id} {label} bind:value {options} placeholder="Search people…" emptyText="No one matches" onValueChange={changed} />
