/**
 * The 3D viewer core (D24): plain three.js with GLTFLoader + KTX2Loader + MeshoptDecoder,
 * OrbitControls, a fixed `RoomEnvironment` light (PMREM) and PBR Neutral tone mapping.
 *
 * It is only ever imported dynamically (by `ModelViewer.svelte`, and by Task 20's poster
 * renderer as a standalone bundle), so three.js stays out of every page's initial JavaScript.
 * The KTX2 transcoder is self-hosted under `/vendor/basis/` (copied by `scripts/copy-vendor.mjs`).
 */
import {
	Box3,
	NeutralToneMapping,
	PerspectiveCamera,
	PMREMGenerator,
	SRGBColorSpace,
	Scene,
	Spherical,
	Vector3,
	WebGLRenderer,
	type Material,
	type Object3D,
	type Texture
} from 'three';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { KTX2Loader } from 'three/addons/loaders/KTX2Loader.js';
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js';
import { OrbitControls } from 'three/addons/controls/OrbitControls.js';
import { RoomEnvironment } from 'three/addons/environments/RoomEnvironment.js';
import { useMobileModel } from '../player';

export const TRANSCODER_PATH = '/vendor/basis/';

export interface ViewerOptions {
	/** `glb_web`. */
	src: string;
	/** `glb_mobile`, used on phone-width screens or low-memory devices. */
	mobileSrc?: string | null;
	/** Called once the model is shown. */
	onReady?: () => void;
	/** Override the phone/low-memory choice (the poster renderer always wants `glb_web`). */
	preferMobile?: boolean;
	transcoderPath?: string;
}

export interface Viewer {
	/** The URL that was loaded. */
	readonly loadedSrc: string;
	/** Back to the framing the model was first shown with. */
	resetView(): void;
	/** Orbit by angles in radians (left/right, up/down). */
	orbit(azimuth: number, polar: number): void;
	/** Move closer (factor < 1) or further (factor > 1). */
	zoom(factor: number): void;
	/** Match the canvas's current CSS size. */
	resize(): void;
	/** Draw one frame now. */
	render(): void;
	/** Free the GPU and every listener. */
	dispose(): void;
}

/** Whether this browser can create a WebGL2 context (the viewer requires it). */
export function hasWebGL2(): boolean {
	try {
		const c = document.createElement('canvas');
		const gl = c.getContext('webgl2');
		const ok = !!gl;
		gl?.getExtension('WEBGL_lose_context')?.loseContext();
		return ok;
	} catch {
		return false;
	}
}

/** Choose `glb_mobile` when `(max-width: 767px)` matches or `deviceMemory <= 4`. */
export function chooseSource(opts: Pick<ViewerOptions, 'src' | 'mobileSrc' | 'preferMobile'>): string {
	if (!opts.mobileSrc) return opts.src;
	const mobile =
		opts.preferMobile ??
		useMobileModel({
			narrow: typeof matchMedia === 'function' && matchMedia('(max-width: 767px)').matches,
			deviceMemory: (navigator as Navigator & { deviceMemory?: number }).deviceMemory
		});
	return mobile ? opts.mobileSrc : opts.src;
}

function disposeObject(root: Object3D) {
	root.traverse((o) => {
		const mesh = o as Object3D & { geometry?: { dispose(): void }; material?: Material | Material[] };
		mesh.geometry?.dispose();
		const mats = Array.isArray(mesh.material) ? mesh.material : mesh.material ? [mesh.material] : [];
		for (const m of mats) {
			for (const value of Object.values(m)) {
				if (value && typeof value === 'object' && (value as Texture).isTexture) (value as Texture).dispose();
			}
			m.dispose();
		}
	});
}

/** Create the viewer on `canvas` and load the model. Rejects if WebGL2 is missing or loading fails. */
export async function createViewer(canvas: HTMLCanvasElement, opts: ViewerOptions): Promise<Viewer> {
	// WebGLRenderer (since r163) only creates WebGL2 contexts and throws when it cannot.
	let renderer: WebGLRenderer;
	try {
		renderer = new WebGLRenderer({ canvas, antialias: true, alpha: false });
	} catch {
		throw new Error('webgl2_unavailable');
	}
	renderer.setPixelRatio(Math.min(2, window.devicePixelRatio || 1));
	renderer.toneMapping = NeutralToneMapping;
	renderer.outputColorSpace = SRGBColorSpace;
	renderer.setClearColor(0x262626, 1);

	const scene = new Scene();
	const pmrem = new PMREMGenerator(renderer);
	const room = new RoomEnvironment();
	const envMap = pmrem.fromScene(room, 0.04).texture;
	scene.environment = envMap;
	room.dispose?.();

	const camera = new PerspectiveCamera(40, 1, 0.01, 1000);
	const controls = new OrbitControls(camera, canvas);
	controls.enableDamping = false;
	controls.screenSpacePanning = true;

	const ktx2 = new KTX2Loader().setTranscoderPath(opts.transcoderPath ?? TRANSCODER_PATH).detectSupport(renderer);
	const loader = new GLTFLoader().setKTX2Loader(ktx2).setMeshoptDecoder(MeshoptDecoder);

	let disposed = false;
	let model: Object3D | null = null;
	const render = () => {
		if (!disposed) renderer.render(scene, camera);
	};
	const resize = () => {
		const w = canvas.clientWidth || 1;
		const h = canvas.clientHeight || 1;
		renderer.setSize(w, h, false);
		camera.aspect = w / h;
		camera.updateProjectionMatrix();
		render();
	};
	controls.addEventListener('change', render);

	const cleanup = () => {
		disposed = true;
		controls.removeEventListener('change', render);
		controls.dispose();
		if (model) {
			scene.remove(model);
			disposeObject(model);
		}
		envMap.dispose();
		pmrem.dispose();
		ktx2.dispose();
		renderer.dispose();
		renderer.forceContextLoss();
	};

	const loadedSrc = chooseSource(opts);
	try {
		const gltf = await loader.loadAsync(loadedSrc);
		model = gltf.scene;
	} catch (e) {
		cleanup();
		throw e;
	}
	scene.add(model);

	// Frame the model: look at its centre from the front, a little above, at a distance that fits
	// its bounding sphere in the vertical field of view.
	const box = new Box3().setFromObject(model);
	const centre = box.getCenter(new Vector3());
	const radius = Math.max(1e-3, box.getSize(new Vector3()).length() / 2);
	const distance = radius / Math.sin(((camera.fov / 2) * Math.PI) / 180);
	camera.near = distance / 100;
	camera.far = distance * 100;
	camera.position.copy(centre).add(new Vector3(0, radius * 0.35, distance));
	controls.target.copy(centre);
	controls.minDistance = radius * 0.2;
	controls.maxDistance = distance * 8;
	camera.updateProjectionMatrix();
	controls.update();
	controls.saveState();
	resize();

	const offset = new Vector3();
	const spherical = new Spherical();
	const viewer: Viewer = {
		loadedSrc,
		resetView() {
			controls.reset();
			render();
		},
		orbit(azimuth, polar) {
			offset.copy(camera.position).sub(controls.target);
			spherical.setFromVector3(offset);
			spherical.theta += azimuth;
			spherical.phi = Math.min(Math.PI - 0.01, Math.max(0.01, spherical.phi + polar));
			offset.setFromSpherical(spherical);
			camera.position.copy(controls.target).add(offset);
			controls.update();
			render();
		},
		zoom(factor) {
			offset.copy(camera.position).sub(controls.target);
			const len = Math.min(controls.maxDistance, Math.max(controls.minDistance, offset.length() * factor));
			offset.setLength(len);
			camera.position.copy(controls.target).add(offset);
			controls.update();
			render();
		},
		resize,
		render,
		dispose: cleanup
	};
	opts.onReady?.();
	return viewer;
}
