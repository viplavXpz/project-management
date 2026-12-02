/**
 * The review API's types (Plan 4), re-exported from the generated contract so the review page
 * and its parts import one module. Per-audience pairs stay separate: a client comment has no
 * internal keys at all. Slices B and C append their own re-exports below.
 */
import type { components } from '$lib/api/schema';

type Schemas = components['schemas'];

// Slice A: comments, anchors, conflict flags.
export type Anchor = Schemas['AnchorView'];
export type AnchorBody = Schemas['AnchorBody'];
export type AnchorKind = Schemas['AnchorKind'];
export type Pin = Schemas['Pin'];
export type CommentClient = Schemas['CommentClient'];
export type CommentStudio = Schemas['CommentStudio'];
export type CommentsClient = Schemas['CommentsClient'];
export type CommentsStudio = Schemas['CommentsStudio'];
export type CommentStatus = Schemas['CommentStatus'];
export type ClientStatus = Schemas['ClientStatus'];
export type CommentSide = Schemas['CommentSide'];
export type Composer = Schemas['Composer'];
export type ConflictFlag = Schemas['ConflictFlag'];
export type Dispute = Schemas['Dispute'];
export type OnBehalfClient = Schemas['OnBehalfClient'];
export type Comment = CommentClient | CommentStudio;

/** A studio comment has an `author` object; a client comment an `author_name`. */
export function isStudioComment(c: Comment): c is CommentStudio {
	return 'author' in c;
}

/** Who wrote it, as this audience reads it. */
export function authorName(c: Comment): string {
	const name = isStudioComment(c) ? c.author.name : c.author_name;
	return name === 'the studio' ? 'The studio' : name;
}

/** A client draft (client side) or a logged, unrecorded comment (studio side): not sent yet. */
export function isUnsent(c: Comment): boolean {
	return isStudioComment(c) ? c.status === 'logged' : c.status === 'draft';
}

// Slice B: rounds, approvals, extra-round requests, addressed marks.
export type {
	AddressesView,
	ListedComment,
	ListedItem,
	RequestClient,
	RequestStudio,
	RoundClient,
	RoundPanel,
	RoundPanelClient,
	RoundPanelStudio,
	RoundStudio,
	SentAnswer
} from './dialogs';
