/**
 * "Describe the project" on the Create screen (AI helper plan, Phase 3): what the person types
 * goes to the helper as a drafting message (`POST /api/assistant/chat`, `flow: "draft"`), the
 * conversation carried on (the helper's question, the person's answer, more changes), and every
 * draft the helper makes or changes is handed to the screen by its id. What is on the screen is
 * saved first (`ready`), so the helper changes that. The helper never creates anything: the
 * person checks the draft and presses Create.
 *
 * No `$app/*` here, so the unit tests run it in Node.
 */
import type { DraftRef } from './helper';

export type ChatCall = (body: unknown) => Promise<Response>;

const COULD_NOT = 'The helper could not fill it in just now. Please try again, or fill in the page yourself.';
const NO_SERVER = 'We could not reach the server. Check your connection and try again.';

/** The page the helper is told the person is on. */
export const CREATE_PAGE = {
	route: '/projects/new',
	title: 'New project',
	guides: []
};

export class Describer {
	text = $state('');
	/** What the helper last said. */
	reply = $state('');
	/** The last answer could not be had. */
	failed = $state(false);
	busy = $state(false);

	#call: ChatCall;
	#onDraft: (d: DraftRef) => void | Promise<void>;
	#ready: () => Promise<string | null>;
	/** The conversation as the API last sent it back, sent again with the next message. */
	#wire: unknown[] = [];

	/** `ready`: saves what is on the screen and gives its stored draft's id, if there is one. */
	constructor(call: ChatCall, onDraft: (d: DraftRef) => void | Promise<void>, ready: () => Promise<string | null> = async () => null) {
		this.#call = call;
		this.#onDraft = onDraft;
		this.#ready = ready;
	}

	/** Another project on the page: the conversation about the last one is over. */
	reset(): void {
		this.#wire = [];
		this.reply = '';
		this.failed = false;
	}

	/** Send what is typed. True when the helper answered. */
	async send(): Promise<boolean> {
		const text = this.text.trim();
		if (!text || this.busy) return false;
		this.busy = true;
		this.failed = false;
		try {
			const open = await this.#ready().catch(() => null);
			const res = await this.#call({
				context: open ? { ...CREATE_PAGE, draftId: open } : CREATE_PAGE,
				flow: 'draft',
				history: this.#wire,
				text
			});
			if (!res.ok) {
				this.reply = COULD_NOT;
				this.failed = true;
				return false;
			}
			const answer = (await res.json()) as {
				reply: string;
				draft?: DraftRef | null;
				history?: unknown[];
			};
			this.#wire = answer.history ?? [];
			this.reply = answer.reply;
			this.text = '';
			if (answer.draft) await this.#onDraft(answer.draft);
			return true;
		} catch {
			this.reply = NO_SERVER;
			this.failed = true;
			return false;
		} finally {
			this.busy = false;
		}
	}
}
