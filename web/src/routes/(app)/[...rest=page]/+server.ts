import { error } from '@sveltejs/kit';
import type { RequestHandler } from './$types';

/** Anything but a browser asking for a page (a JSON post, PUT, DELETE, a script's GET): Not found,
 *  as before this route existed. */
export const fallback: RequestHandler = () => {
	error(404, 'Not found');
};
