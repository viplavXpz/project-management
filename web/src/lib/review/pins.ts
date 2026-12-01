/**
 * 3D pins (D11, D12, D36): mesh paths, building and validating the pin a comment stores,
 * resolving a pin back to a point in the loaded scene, and the phone's precise-picking rule.
 *
 * Pure and free of three.js values (the scene is used through the few `Object3D` members
 * listed in `NodeLike`), so this file can be imported by pages without pulling the 3D chunk.
 */
import { pinProblem, type PinLike } from './anchors';

export type Vec3 = [number, number, number];

/** What the viewer's raycast returns. */
export interface PickResult {
	/** The node names from the root joined with `/` (see {@link meshPath}). */
	meshPath: string;
	/** The triangle hit; `null` when the pick is approximate. */
	faceIndex: number | null;
	/** The hit point in the mesh's own space. */
	localPoint: Vec3;
	/** The surface normal in the mesh's own space. */
	normal: Vec3 | null;
}

export interface CameraView {
	eye: Vec3;
	target: Vec3;
	/** Vertical field of view in degrees. */
	fov: number;
}

export interface LookSetting {
	mode: 'shaded' | 'clay' | 'wireframe';
	lighting: 'studio' | 'softbox' | 'daylight';
	exposure: number;
}

/** The pin as the API stores it (`Pin` in the contract). */
export interface PinData {
	rendition_id: string;
	mesh_path: string;
	face_index: number | null;
	local_point: Vec3;
	normal: Vec3 | null;
	eye: Vec3;
	target: Vec3;
	fov: number;
	render_mode: LookSetting['mode'];
	lighting: LookSetting['lighting'];
	exposure: number;
	approximate: boolean;
}

/** One numbered badge on the model. */
export interface PinMarker {
	id: string;
	/** `#12`, or null for a draft. */
	number: number | null;
	pin: PinData;
	selected?: boolean;
	/** For assistive technology: "Comment #12 by Riya". */
	label: string;
}

/** The members of three's `Object3D` used here. */
export interface NodeLike {
	name: string;
	parent: NodeLike | null;
	children: NodeLike[];
	position: { clone(): { set(x: number, y: number, z: number): unknown } };
	localToWorld(v: never): { x: number; y: number; z: number };
}

const SLASH = '%2F';

/**
 * A node's name as one path step: `%` first, then `/`, `[`, `]` and `#` percent-escaped (gate C-10),
 * so a name can forge neither a step (`a/b`), nor a sibling index (`Cap[1]`), nor an unnamed step (`#0`).
 */
function segmentName(n: NodeLike): string {
	return n.name
		.replaceAll('%', '%25')
		.replaceAll('/', SLASH)
		.replaceAll('[', '%5B')
		.replaceAll(']', '%5D')
		.replaceAll('#', '%23');
}

/**
 * The path of `node` below `root`: its ancestors' names joined with `/`, the root excluded.
 * Names shared by siblings get their index among those siblings (`Cap[0]`, `Cap[1]`), a name
 * of its own stays plain, an empty name is `#{child index}`. A `/` inside a name is escaped, so
 * a name can never forge a path.
 */
export function meshPath(node: NodeLike, root: NodeLike): string {
	const parts: string[] = [];
	for (let n: NodeLike | null = node; n && n !== root; n = n.parent) {
		const parent = n.parent;
		if (!parent) break;
		const seg = segmentName(n);
		if (seg === '') {
			parts.push(`#${parent.children.indexOf(n)}`);
			continue;
		}
		const same = parent.children.filter((c) => segmentName(c) === seg);
		parts.push(same.length > 1 ? `${seg}[${same.indexOf(n)}]` : seg);
	}
	return parts.reverse().join('/');
}

/** The node at `path` below `root` (the inverse of {@link meshPath}), or null. */
export function findNode<T extends NodeLike>(root: T, path: string): T | null {
	let cur: NodeLike = root;
	if (path === '') return root;
	for (const part of path.split('/')) {
		const hash = /^#(\d+)$/.exec(part);
		const indexed = /^(.*)\[(\d+)\]$/.exec(part);
		let next: NodeLike | undefined;
		if (hash) next = cur.children[Number(hash[1])];
		else if (indexed) next = cur.children.filter((c) => segmentName(c) === indexed[1])[Number(indexed[2])];
		else {
			const same = cur.children.filter((c) => segmentName(c) === part);
			next = same.length === 1 ? same[0] : undefined;
		}
		if (!next) return null;
		cur = next;
	}
	return cur as T;
}

/** Build the pin a comment stores: the surface point, the camera and the look it was placed under. */
export function makePin(
	pick: PickResult,
	view: CameraView,
	rendition: string,
	look: LookSetting,
	approximate: boolean
): PinData {
	return {
		rendition_id: rendition,
		mesh_path: pick.meshPath,
		face_index: approximate ? null : pick.faceIndex,
		local_point: [...pick.localPoint],
		normal: pick.normal ? [...pick.normal] : null,
		eye: [...view.eye],
		target: [...view.target],
		fov: view.fov,
		render_mode: look.mode,
		lighting: look.lighting,
		exposure: look.exposure,
		approximate
	};
}

/** The server's pin rules (`domain::review::validate_pin`), checked here first. */
export function validatePin(p: PinLike): 'ok' | 'bad_pin' {
	return pinProblem(p) ?? 'ok';
}

/**
 * Where a pin sits in the loaded scene: its local point through the named node. When the node is
 * gone ("Model changed since this comment") the point falls back to where the camera looked.
 */
export function resolvePinPosition(
	pin: Pick<PinData, 'mesh_path' | 'local_point' | 'target'>,
	root: NodeLike
): { point: Vec3; missing: boolean } {
	const node = findNode(root, pin.mesh_path);
	if (!node) return { point: [...pin.target], missing: true };
	const local = node.position.clone();
	local.set(...pin.local_point);
	const world = node.localToWorld(local as never);
	return { point: [world.x, world.y, world.z], missing: false };
}

/** Phones load the precise geometry for a pick within this long. */
export const PROXY_TIMEOUT_MS = 20_000;
/**
 * D12's fallback switch: `true` places every phone pin on the displayed mobile geometry
 * (approximate). Real-device testing may say so; nothing else changes.
 */
export const ALWAYS_APPROXIMATE = false;

export interface PrecisePickOptions {
	phone: boolean;
	loadProxy(): Promise<void>;
	pickProxy(): PickResult | null;
	pickDisplayed(): PickResult | null;
	timeoutMs?: number;
	alwaysApproximate?: boolean;
}

/**
 * Pick the surface point for a pin. On a desktop: the displayed geometry. On a phone the
 * displayed model is `glb_mobile`, so the precise `glb_web` geometry is loaded first (without
 * textures) and the same ray is cast against it; if that fails or takes too long the pin is
 * placed on the mobile geometry and marked approximate (no face index).
 */
export async function precisePick(o: PrecisePickOptions): Promise<{ pick: PickResult | null; approximate: boolean }> {
	if (!o.phone) return { pick: o.pickDisplayed(), approximate: false };
	const fallback = () => ({ pick: o.pickDisplayed(), approximate: true });
	if (o.alwaysApproximate ?? ALWAYS_APPROXIMATE) return fallback();
	try {
		let timer: ReturnType<typeof setTimeout> | undefined;
		const timeout = new Promise<never>((_, reject) => {
			timer = setTimeout(() => reject(new Error('proxy_timeout')), o.timeoutMs ?? PROXY_TIMEOUT_MS);
		});
		try {
			await Promise.race([o.loadProxy(), timeout]);
		} finally {
			clearTimeout(timer);
		}
		const pick = o.pickProxy();
		return pick ? { pick, approximate: false } : fallback();
	} catch {
		return fallback();
	}
}
