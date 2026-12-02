// The Basis Universal (KTX2) transcoder of `three` builds its Embind glue with `new Function`, which
// our Content-Security-Policy refuses ('wasm-unsafe-eval' only, and KTX2Loader's blob worker inherits
// it): without this patch a textured 3D model never loads in production. Each piece is replaced by
// the closure Emscripten itself generates with `-sDYNAMIC_EXECUTION=0`; the wasm is untouched.
// Every expected text must be there exactly once, or the build stops: check the patch again when
// `three` is upgraded.

/** [what it is, first text, last text, replacement of everything from the first to the last] */
const PIECES = [
	[
		'newFunc',
		'function newFunc(constructor,argumentList){',
		'return r instanceof Object?r:obj}',
		''
	],
	[
		'createJsInvoker',
		'function createJsInvoker(argTypes,isClassMethodFunc,returns,isAsync){',
		'return[args1,invokerFnBody]}',
		''
	],
	[
		'craftInvokerFunction',
		'let[args,invokerFnBody]=createJsInvoker(argTypes,isClassMethodFunc,returns,isAsync);',
		'var invokerFn=newFunc(Function,args)(...closureArgs);',
		`var invokerFn=function(...args){
if(args.length!==argCount-2){throwBindingError("function "+humanName+" called with "+args.length+" arguments, expected "+(argCount-2))}
var destructors=needsDestructorStack?[]:null;
var thisWired;var wired=[];
if(isClassMethodFunc){thisWired=argTypes[1]["toWireType"](destructors,this)}
for(var i=2;i<argCount;++i){wired.push(argTypes[i]["toWireType"](destructors,args[i-2]))}
var rv=isClassMethodFunc?cppInvokerFunc(cppTargetFunc,thisWired,...wired):cppInvokerFunc(cppTargetFunc,...wired);
if(needsDestructorStack){runDestructors(destructors)}else{for(var i=isClassMethodFunc?1:2;i<argCount;++i){if(argTypes[i].destructorFunction!==null){argTypes[i].destructorFunction(i===1?thisWired:wired[i-2])}}}
if(returns){return argTypes[0]["fromWireType"](rv)}
};`
	],
	[
		'emval_get_global',
		'return function(){return Function}()("return this")()',
		'',
		'return self'
	],
	[
		'emval_get_method_caller',
		'var functionBody=`return function (obj, func, destructorsRef, args) {',
		'var invokerFunction=newFunc(Function,params)(...args);',
		`var invokerFunction=function(obj,func,destructorsRef,args){
var offset=0;var values=[];
for(var i=0;i<argCount;++i){values.push(types[i].readValueFromPointer(args+offset));offset+=types[i]["argPackAdvance"]}
var rv=kind===1?new func(...values):kind===0?func.call(obj,...values):func.call(...values);
if(!retType.isVoid){return emval_returnValue(retType,destructorsRef,rv)}
};`
	]
];

/** Code the policy refuses: the Function constructor (named as a value) and eval. */
export const DYNAMIC_CODE = /\bnew\s+Function\b|(?<![\w$.])Function\s*\(|\(\s*Function\s*[,)]|return\s+Function\b|(?<![\w$.])eval\s*\(/;

/**
 * @param {string} source `basis_transcoder.js` of `three`
 * @returns {string} the same without generated code
 */
export function patchBasis(source) {
	let text = source;
	for (const [name, first, last, replacement] of PIECES) {
		const from = text.indexOf(first);
		const end = last ? text.indexOf(last, from) : from;
		if (from < 0 || end < 0 || text.indexOf(first, from + 1) >= 0) {
			throw new Error(`patch-basis: ${name} was not found exactly once; three's transcoder changed, so check scripts/patch-basis.mjs`);
		}
		text = text.slice(0, from) + replacement + text.slice(end + (last || first).length);
	}
	const left = DYNAMIC_CODE.exec(text);
	if (left) throw new Error(`patch-basis: generated code is left in the transcoder: ${text.slice(Math.max(0, left.index - 60), left.index + 60)}`);
	// A rejection nobody handles is silent in a worker; as an error, the page hears of it (model/core.ts).
	return `${text}
self.addEventListener("unhandledrejection",e=>{throw e.reason});
`;
}
