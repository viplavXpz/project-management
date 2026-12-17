/**
 * "Describe the project" on the Create screen (AI helper plan, Phase 3): what the person types
 * goes to the helper as a drafting message (`POST /api/assistant/chat`, `flow: "draft"`), the
 * conversation carried on (the helper's question, the person's answer), and every draft the
 * helper makes is handed to the screen by its id. The helper never creates anything: the person
 * checks the draft and presses Create.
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
	/** The conversation as the API last sent it back, sent again with the next message. */
	#wire: unknown[] = [];

	constructor(call: ChatCall, onDraft: (d: DraftRef) => void | Promise<void>) {
		this.#call = call;
		this.#onDraft = onDraft;
	}

	/** Send what is typed. True when the helper answered. */
	async send(): Promise<boolean> {
		const text = this.text.trim();
		if (!text || this.busy) return false;
		this.busy = true;
		this.failed = false;
		try {
			const res = await this.#call({
				context: CREATE_PAGE,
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
