// Removes what a GLB says about who made it, in place (W-6): the renditions go to clients.
//
//   glb-clean --version        prints the tool version
//   glb-clean <file.glb>       rewrites the file
//
// - every name (scenes, nodes, meshes, materials, textures, animations, skins, cameras,
//   accessors, buffers) becomes `<type>_<index>`: artists name objects after people, clients
//   and studio jobs;
// - `extras` are cleared everywhere (DCC tools write user properties there);
// - KHR_xmp_json_ld (XMP: authors, tools, dates) is removed;
// - `asset.generator` becomes "Xperienz" and `asset.copyright` is cleared.
//
// The worker runs it before the `meshopt` step, on a file whose geometry is not compressed
// and whose textures are already KTX2 (read as opaque images, never decoded). Exit 2 on a
// usage or read error (the message goes to stderr).
import { NodeIO, PropertyType } from '@gltf-transform/core';
import { ALL_EXTENSIONS } from '@gltf-transform/extensions';

const VERSION = 'glb-clean 1';
const args = process.argv.slice(2);
if (args.length === 1 && args[0] === '--version') {
	console.log(VERSION);
	process.exit(0);
}
if (args.length !== 1 || args[0].startsWith('-')) {
	console.error('usage: glb-clean <file.glb> | --version');
	process.exit(2);
}

/** Lists of the root, each renamed `<prefix>_<i>`. */
const LISTS = [
	['listScenes', 'scene'],
	['listNodes', 'node'],
	['listMeshes', 'mesh'],
	['listMaterials', 'material'],
	['listTextures', 'texture'],
	['listAnimations', 'animation'],
	['listSkins', 'skin'],
	['listCameras', 'camera'],
	['listAccessors', 'accessor'],
	['listBuffers', 'buffer']
];

try {
	const io = new NodeIO().registerExtensions(ALL_EXTENSIONS);
	const doc = await io.read(args[0]);
	const root = doc.getRoot();
	for (const [list, prefix] of LISTS) {
		root[list]().forEach((p, i) => {
			p.setName(`${prefix}_${i}`);
			p.setExtras({});
		});
	}
	// Properties below the root lists (primitives, texture infos, animation channels...).
	for (const mesh of root.listMeshes()) {
		for (const prim of mesh.listPrimitives()) {
			prim.setName('');
			prim.setExtras({});
			for (const target of prim.listTargets()) {
				target.setName('');
				target.setExtras({});
			}
		}
	}
	for (const anim of root.listAnimations()) {
		for (const c of anim.listChannels()) c.setExtras({});
		for (const s of anim.listSamplers()) s.setExtras({});
	}
	for (const material of root.listMaterials()) {
		for (const edge of doc.getGraph().listChildEdges(material)) {
			const child = edge.getChild();
			if (child.propertyType === PropertyType.TEXTURE_INFO) child.setExtras({});
		}
	}
	root.setExtras({});
	for (const ext of root.listExtensionsUsed()) {
		if (ext.extensionName === 'KHR_xmp_json_ld') ext.dispose();
	}
	const asset = root.getAsset();
	asset.generator = 'Xperienz';
	delete asset.copyright;
	delete asset.extras;
	await io.write(args[0], doc);
	process.exit(0);
} catch (err) {
	console.error(`glb-clean: ${err instanceof Error ? err.message : String(err)}`);
	process.exit(2);
}
