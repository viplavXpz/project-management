# UI components: how to use them

For whoever builds a screen of the redesign. Look at them live on `/dev/ui-kit` (needs `PUBLIC_TEST_HARNESS=1`). Every component's file starts with the same notes in more detail. All live in `web/src/lib/ui`; the look is in `web/src/lib/theme/tokens.css` and `ui-kit.css`.

## Rules that tests hold

- **Orange (`--accent`) is the main button, nothing else.** `theme.test.ts` fails on any other use. One main button per view; an open dialog or side panel is its own view. Links are light text with a thin underline; current, selected and focus are white.
- **Every `var(--x)` must exist**, no text under 12 px, greys are R=G=B.
- **Edges:** `--control-line` for anything you can type in or press. `--border` only for lines between rows.
- **Type:** `font: var(--t-title | --t-head | --t-body | --t-strong | --t-label | --t-tiny)`. No other sizes. Full sentences in label size get `font-weight: 400`. Numbers that line up: `class="num"`.
- **Space:** `--space-3` inside, `--space-5` between groups, `--space-7` between sections; the container owns the gap.
- **Widths:** only `max-width: 767px`, `min-width: 1024px` (or `max-width: 1023px`), and 1280 for the schedule.
- **No boxes round lists.** Filled surfaces are for things that float and for the one NowBlock.
- **Icons** come from `icons.ts`, drawn by `Icon`. No typed characters, no emoji.
- Native fields have `class="input"`. There is no global `.field`.
- Fields are 16 px on phones by a global rule (iOS zoom). Do not override it.
- axe with an open picker: limit it to the panel (`.include('.ui-panel')`); a list lying over the next row is otherwise reported as a small target.

**Short windows** (under 800 px tall, 768 px wide or more, beside the sidebar): `tokens.css` tightens the spacing tokens, list rows (44 px), table rows (`--table-row` 36 px with a mouse, 44 by touch; `--table-row-tall` 44 px for two-line rows) and group rows (28 px), and stat numbers drop to body size. Use the tokens and it follows by itself. Buttons keep their size. A table page keeps only `--table-foot` (16 px) under its grid.

## `Action` and `MenuEntry` (`types.ts`)

NowBlock, ActionBar, ListRow and EmptyState take buttons as data, so there is never more than one main button.

```ts
const send: Action = { label: 'Send 3 comments', onclick: send3, busy: m.busy, busyLabel: 'Sending', testid: 'send' };
const open: Action = { label: 'Open', name: 'Open Alpha', href: `/projects/${id}` };
const menu: MenuEntry[] = [{ label: 'Rename', onselect: rename }, { label: 'Remove', danger: true, onselect: remove }];
```

`name` is the full name for a screen reader when the page repeats the label; it must start with the label.

## 1. TopBar

Drawn by the app layout; pages never use it. The menu per role is in `lib/nav.ts`. A page that needs the room returns `topBar` from its `load` and gets the 48 px head with Back and its name (the review room does this):

```ts
return { topBar: { title: 'Hero film', back: { label: 'Alpha', href: `/projects/${id}` } } };
```

`version: { label: 'Version 2', others: [{ label, href, note }] }` adds the version with a menu of the others (the review room). The project's name stands before the title, above it on a phone.

## 2. PageHeader

```svelte
<PageHeader title="Alpha" parent={{ label: 'Home', href: '/' }} meta="Kestrel, delivery Tue 22 Dec"
  menu={[{ label: 'Archive', onselect: archive }]}>
  {#snippet status()}<Status kind="at_risk" text="At risk: Modelling is 3 days late" />{/snippet}
  {#snippet side()}<a class="btn" href="/projects/new">New project</a>{/snippet}
</PageHeader>
```

It draws the page's only `h1`. Remove the old back link and breadcrumbs.

## 3. NowBlock

```svelte
<NowBlock sentence={need?.sentence} detail="Due tomorrow, Thu 3 Dec"
  action={{ label: 'Client said…', onclick: record }} second={{ label: 'Copy message', onclick: copy }}
  more={[{ sentence: '9 comments are not assigned', action: { label: 'Assign 9 comments', onclick: assign } }]}
  nothing="Nothing for you. Next: Extra review, Tue 22 Dec" />
```

One per page, at the top. Change its props rather than swapping two of them, so a live change is read out. `more`: at most two further lines.

## 4. List and ListRow

```svelte
<List label="Milestones" count={rows.length}>
  {#snippet empty()}<EmptyState line="No milestones yet." action={{ label: 'Add milestone', onclick: add }} />{/snippet}
  {#each rows as m (m.id)}
    <ListRow name={m.name} onopen={() => panel.open(m.id)} selected={panel.id === m.id}
      detail={m.people} date={rowDay(m.end)} menu={[{ label: 'Move up', onselect: () => up(m) }]}>
      {#snippet status()}<Status kind={m.kind} text={m.text} />{/snippet}
    </ListRow>
  {/each}
</List>
```

The name is the link (`href`) or button (`onopen`) and covers the row; cells and the menu lie above it. Columns exist when their prop is given, so give all rows of a list the same props (`''`, `[]` or `action={null}` keeps an empty cell). `detail` and `date` may be snippets (an InlineEdit), `lead` is a 44 px cell for a thumbnail, `action` the row's own button. `dense` for long studio lists. `foldable bind:folded` on List for "Finished". `rowDay` (`lib/format.ts`) writes "Tue 22 Dec".

## 5. SidePanel with usePanel

```svelte
<script lang="ts">
  const panel = usePanel({ dirty: () => form.dirty });
  const m = $derived(milestones.find((x) => x.id === panel.id));
</script>

<SidePanel key={m ? panel.id : null} title={m?.name ?? ''} onclose={panel.close}>
  {#if m}<MilestoneForm {m} />{/if}
  {#snippet footer()}<button class="btn" type="submit" form="milestone">Save milestone</button>{/snippet}
</SidePanel>
```

`usePanel` keeps the id in the address (`?open=id`): links work, Back closes, nothing is loaded again. `dirty` is asked before Close, Escape, Back, another row and a link away. Call it once, in the page's script. `refresh: true` where rows or the panel save in place: going back in the history stops a reload that is still running, so it loads once more. From 1024 px the page moves over and stays usable; below, it is a full-screen sheet.

## 6. OverflowMenu

```svelte
<OverflowMenu label="More for Modelling" items={menu} />
```

At most 7, rare things only. Dangerous items go last by themselves. PageHeader, ListRow and ActionBar have a `menu` prop and draw it for you. `Menu` is the version with a text button.

## 7. InlineEdit

```svelte
<InlineEdit as="text" label="Milestone name" value={m.name} maxlength={120}
  save={(name) => sendJson(fetch, 'PATCH', `/api/milestones/${m.id}`, { name })}
  done={(name) => `Renamed to ${name}`} messages={{ name_taken: 'Another milestone has this name.' }} />
<InlineEdit as="dates" label="Dates of Modelling" value={{ start: m.start, end: m.end }} save={saveDates} />
<InlineEdit as="date" label="Delivery date" value={p.delivery} save={saveDay} />
<InlineEdit as="person" label="Person on Modelling" value={m.person ?? ''} options={people} placeholder="Add a person" save={savePerson} />
<InlineEdit as="people" label="People on Modelling" value={m.people} options={people} save={savePeople} />
<InlineEdit as="status" label="Status of Modelling" value={t.kind} states={['not_started', 'in_progress', 'done']} save={saveStatus} />
```

`save` gets the value and returns the call's `Response` (or null when the person said no to a question it asked: the old value comes back); the page's data is reloaded and the toast offers Undo (the old value, sent the same way). Each InlineEdit has its own mutator and queue: two fast edits both arrive. Pass one `queue={createQueue()}` to the edits of a row when their order matters. `readonly` for people without the permission. `undo={false}` where the rules refuse the opposite change. Text is required unless `required={false}`.

## 8. Status

```svelte
<Status kind="late" text="3 days late" />
```

Kinds: `not_started`, `in_progress`, `with_client`, `done`, `at_risk`, `late`. **Never `at_risk` for a client.** With `options`, `label` and `onchange` it becomes a list (InlineEdit does this for you).

## 9. Buttons (classes)

```svelte
<button class="btn">Send 3 comments</button>
<button class="btn quiet">Cancel</button>
<button class="btn text">Copy message</button>
<button class="btn icon" aria-label="Search"><Icon path={SEARCH} /></button>
<button class="btn" aria-disabled={m.busy}>{m.busy ? 'Sending' : 'Send'}</button>
```

`.btn.danger` only inside a confirm. Prefer letting people press and saying what is missing over `disabled` (under the field, with `Field`'s `error`); a disabled button of any kind, danger too, is the same grey.

## 10. Field

```svelte
<Field label="Project name" error={nameError} hint="The client reads it">
  {#snippet children(a)}<input class="input" bind:value={name} {...a.input} />{/snippet}
</Field>
<Field label="Role">
  {#snippet children(a)}<Select bind:value={role} options={roles} {...a.kit} />{/snippet}
</Field>
```

`a.input` for native controls, `a.kit` for Select, Combobox and the date pickers. `width`: `text` (360 px; the dialog's whole width inside a dialog, except a number or a date), `date`, `full`. `optional` marks the exception. A field label is always this kit's label: no bold "Reason", no body-size labels.

## 11. ActionBar

```svelte
<ActionBar label="Review" note="2 by Dev, 1 by you. Uses round 1 of 3."
  main={{ label: 'Send 3 comments', onclick: send }} menu={[{ label: 'General comment', onselect: general }]} />
```

Last in its column. One per page. Fixed on a phone (the note on its own line, the buttons under it), sticky on a desktop. It reserves its own space, lifts the toasts and hides while the keyboard is up.

## 12. Toast with Undo

```ts
toast('Invited. The invitation lasts 7 days');
toast('Hero film moved to Arjun', { undo: () => void moveBack() });
await m.run(() => assign(id, arjun), { done: 'Given to Arjun', undo: () => assign(id, before) });
```

8 s with Undo, 4 s without; an error stays until closed; at most two. Ctrl+Z works while it is up. **Undo is allowed** for names, internal dates, people, order, status of own work, comment assignment, archive, deleting one's own unsent comment (hold the delete 8 s). **Never for** sending feedback, approving, confirming or sending a plan, sharing, taking back, delivering, recording an answer, inviting, removing a person, erasing: those keep a confirm (confirming a plan as a client is one tap, by the owner's answer). The same reversal must also be possible from the page.

## 13. EmptyState

```svelte
<EmptyState line="No comments for Arjun." action={{ label: 'Clear', onclick: clear }} />
```

"Nothing yet" has an action, "All done" has none.

## 14. Dialog and confirm

```ts
const ok = await confirmAction({
  title: 'Share Version 3 with Kestrel?', body: 'Riya and Dev get a message.', confirmLabel: 'Share Version 3'
});
```

```svelte
<Dialog bind:open title="Client said…">
  ...
  <div class="ui-dialog__actions">
    <button class="btn quiet" onclick={() => (open = false)}>Cancel</button>
    <button class="btn" onclick={record}>Record</button>
  </div>
</Dialog>
```

Only when it cannot be undone, the client is told, or access ends. Two sentences at most; buttons named by their result. Put the main button last: on a phone the dialog is a bottom sheet and it comes on top. Nothing goes after the `.ui-dialog__actions` row: a note belongs above it. While a long dialog has more below its buttons, the row draws a line and the content fades above it (`data-more-below`, set by Dialog).

## 15. Client said… (`lib/said/ClientSaid.svelte`)

The one sheet for an answer given on a call, in a meeting, by email or on WhatsApp: home rows, project page, review room.

```svelte
<script lang="ts">
	import ClientSaid from '$lib/said/ClientSaid.svelte';
	let said = $state(false);
</script>

<ActionBar label="Review" main={{ label: 'Client said…', onclick: () => (said = true) }} />
<ClientSaid bind:open={said} projectId={id} subject={{ kind: 'version', id: versionId }} invalidate={false}
	onrecorded={() => refresh()} />
```

- Put it anywhere in the page; it draws nothing while closed and reads what it needs itself (`overview`, `plan`, the version's round panel, items and comments, `approval-check`). It offers only what can be recorded now and only with `client_decision.record`, so show the button with that right and nothing else.
- `subject` puts that thing's answers first (`{ kind: 'plan' }`, `{ kind: 'date', id: requestId }`, `{ kind: 'version', id: versionId, answer?: 'approve' | 'changes' }`); the others stay behind "Something else too?". With one possible answer, or an `answer`, it starts ticked. How they told you never does.
- `invalidate={false}` in the review room: the page refreshes itself in `onrecorded`, so the player never reloads. Comments noted in the room and not recorded (`logged`) are listed and go with the recording; so are the client's checks of fixes and approved items. `answer: 'changes'` opens with the comments to record.
- `AgreedFields.svelte` (how, when, note) and `Permanent.svelte` are the parts to reuse where a decision is written down outside this sheet (the schedule's "Past the client date"): `const agreed = await fields.agreed()` gives the body or null.

## 16. AddFiles (`lib/upload`)

The one way to put files into a milestone's next draft, from My work, the versions page and the project page.

```svelte
<AddFiles project={id} milestoneId={m.id} milestoneName={m.name} main />
<AddFiles project={id} fromVersionId={vid} milestoneName="Hero film" fixes={fixes} />
<AddFiles project={id} milestoneId={m.id} milestoneName={m.name} replace={{ id: slot.id, name: slot.name }} label="Replace" />
```

- The button opens the file chooser first (a drop on it works too). One sheet follows: each file becomes a new item with a neutral name ("Item 1", never the file's name, which can carry artists' names) or replaces an item the milestone has (the sheet guesses; the person can change it).
- `fixes` (`FixOption[]`: `id`, `number`, `body`, `done`, `waiting`) adds "Which comments does this fix?". **Only comments marked Done start ticked**; "Tick all" ticks the rest. Without `fixes` the sheet reads the milestone's open client comments itself; with none there is no such question. The button names its result: "Add Draft 2, 1 of 8 fixed".
- Confirming closes the sheet and uploads in the background. The draft is the milestone's never-shared one or a new one that starts with the items of the version before it. Progress, Pause/Resume, Cancel and a failed file show under the button ("Draft 2 is uploading, 34%"), so put it where the card has room.
- `uploadActivity.get(versionId)` (`activity.svelte.ts`) says whether files of a draft are still arriving. The server knows it too: an upload session carries its version (`VersionStudio.uploading`, names), the share is refused with `upload_unfinished`, and the studio home does not offer the draft. **A draft is not offered for sharing before every file has arrived.** Whoever may share can stop waiting for an upload nobody finishes (`lib/project/stop-uploads.ts`).
- `bare`: without its own button; the page calls `choose()` (the review room's bar).
- `main` makes it the orange button: only one per view. Give `milestoneId` or `fromVersionId` (any version of that milestone). The page needs `provideMutator()`.
- Logic (names, ticks, labels) is in `add-files.ts` and tested in `add-files.test.ts`. The older `Uploader.svelte` stays for the final files; the brief is `lib/files/BriefFiles.svelte`, for both sides.

## Saving

One `provideMutator()` per page for forms and buttons (it ignores a second press while one save runs); InlineEdit brings its own. See `mutate.svelte.ts`.
