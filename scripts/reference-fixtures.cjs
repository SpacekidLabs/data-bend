// Execute the original DSP callbacks, without a browser, to pin migration behavior.
const fs = require('node:fs');
const vm = require('node:vm');
const zlib = require('node:zlib');
const source = fs.readFileSync('web/app.js', 'utf8');
const html = fs.readFileSync('web/index.html', 'utf8');
const ctx = { Float32Array, Float64Array, Int16Array, Int32Array, Uint8Array, console };
ctx.Math = Object.create(Math);
let seed = 123456789;
ctx.Math.random = () => { seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0; return seed / 4294967296; };
ctx.audioCtx = { sampleRate: 44100 };
ctx.current = null;
ctx.setStatus = () => {};
ctx.sliceModeActive = false;
ctx.sliceThreshold = {value: '0.08'};
for (const id of source.matchAll(/const (\w+Btn) =|\b(\w+Btn)\.onclick/g)) ctx[id[1] || id[2]] = {};
let captured, processing;
ctx.showModal = c => { captured = c; };
ctx.applybend = fn => { processing = fn; };
vm.createContext(ctx);
vm.runInContext(source.slice(source.indexOf('  const waveletBases ='), source.indexOf('  /* ======= Selection & Playback ======= */')), ctx);
function loadFunction(name) {
 const start = source.indexOf('  function ' + name + '(');
 if (start < 0) throw new Error(name);
 const end = source.indexOf('\n  }', start) + 4;
 vm.runInContext(source.slice(start, end), ctx);
}
for(const name of ['extractWavesets','applyWsRepeat','applyWsOmit','applyWsReverse','applyWsScramble','applyWsMultiply','applyWsDivide','applyWsAverage','applyWsFilter','applyWsClip','detectTransients','applyDestroy','applyEnvelopesToBuffer']) loadFunction(name);
const menu = [...html.matchAll(/<h3 class="proc-category-title">([^<]+)<\/h3>([\s\S]*?)<\/nav>/g)];
const catalog = [];
for(const [,category,section] of menu) for(const [,id,label] of section.matchAll(/data-target="([^"]+)">([^<]+)</g)) {
 captured = null; processing = null;
 ctx[id].onclick();
 catalog.push({id:id.replace(/Btn$/, ''), label, category:category.replace(/&amp;/g, '&'), title:captured?.title || label, controls:captured?.controls || {}});
}
fs.writeFileSync('assets/processors.json', JSON.stringify(catalog,null,2)+'\n');
const cases = [];
for (const sr of [44100,48000]) {
 ctx.audioCtx.sampleRate = sr;
 const input = Float32Array.from({length:8193}, (_,i)=> Math.sin(i * 0.071) * 0.36 + Math.cos(i * 0.193) * 0.12);
 for(const c of catalog) {
  if(['spectralRotator','wavesetKMeans'].includes(c.id)) continue;
  captured=null; processing=null;
  ctx[c.id+'Btn'].onclick();
  const opts = Object.fromEntries(Object.entries(c.controls).map(([k,v])=>[k,v.defaultValue ?? v.options?.[0].value]));
  if(captured) captured.callback(opts);
  if(!processing) throw Error('No processor '+c.id);
  seed = 123456789;
  const output = processing(input.slice(), {sr});
  cases.push({id:c.id,sr,opts,input:Array.from(input),output:Array.from(output)});
 }
 seed=123456789;
 ctx.applyDestroy();
 cases.push({id:'destroy',sr,opts:{},input:Array.from(input),output:Array.from(processing(input.slice(),{sr}))});
}
// Alternate parameter values are evaluated by the original closures too.
ctx.audioCtx.sampleRate = 44100;
for (const c of catalog) {
 if (['spectralRotator','wavesetKMeans','wsScramble'].includes(c.id)) continue;
 const defaults=Object.fromEntries(Object.entries(c.controls).map(([k,v])=>[k,v.defaultValue ?? v.options?.[0].value]));
 for (const [key,control] of Object.entries(c.controls)) {
  const values=control.options ? control.options.map(x=>x.value).slice(1) : [control.min,control.max];
  for(const value of values) {
   const opts={...defaults,[key]:value};
   captured=null; processing=null; ctx[c.id+'Btn'].onclick();
   if(captured) captured.callback(opts);
   const input=Float32Array.from({length:2049},(_,i)=>Math.sin(i*0.039)*0.72+Math.cos(i*0.421)*0.03);
   seed=123456789;
   const output=processing(input.slice(),{sr:44100});
   if(!Array.from(output).every(Number.isFinite)) throw Error('Non-finite reference '+c.id+' '+key);
   cases.push({id:c.id,sr:44100,opts,input:Array.from(input),output:Array.from(output)});
  }
 }
}
// Run the original worker directly, using the same fixed random stream.
const workerCtx={Math:ctx.Math,Float32Array,Float64Array,Int32Array,Int8Array,console,self:{postMessage(message){if(message.output) workerCtx.result=message.output;if(message.error)throw Error(message.error);}}};
vm.createContext(workerCtx);
const workerSource=fs.readFileSync('web/kmeansWorker.js','utf8');
const wrapper={window:{}};vm.createContext(wrapper);vm.runInContext(workerSource+'\nwindow.code=KMEANS_WORKER_CODE;',wrapper);
vm.runInContext(wrapper.window.code,workerCtx);
for(const segmentation of ['WAVESET','FFT','DWT'])for(const clustering of ['KMEANS','FCM','BIRCH','OPTICS','SPECTRAL']) {
 const input=Float32Array.from({length:16385},(_,i)=>(0.2+0.6*(i%3001)/3001)*Math.sin(i*(0.025+0.08*Math.floor(i/4096))));
 const opts={segmentation,clustering,clustersPerSecond:20,featureWeight:1};seed=123456789;
 workerCtx.self.onmessage({data:{rawData:input,params:opts,sampleRate:44100}});
 cases.push({id:'wavesetKMeans',sr:44100,opts,input:Array.from(input),output:Array.from(workerCtx.result)});
}
const transientCases=[];
for(const sr of [22050,44100,48000,96000])for(const threshold of [0.01,0.08,0.5]) {
 ctx.audioCtx.sampleRate=sr;
 const input=Float32Array.from({length:sr},(_,i)=>{const t=i/sr;const phase=t%0.125;return 0.7*Math.sin(i*0.31)*Math.exp(-phase*90);});
 transientCases.push({sr,threshold,input:Array.from(input),markers:Array.from(ctx.detectTransients(input,threshold))});
}
fs.writeFileSync('tests/transients.json.gz',zlib.gzipSync(JSON.stringify(transientCases),{level:9}));
fs.writeFileSync('tests/reference.json.gz',zlib.gzipSync(JSON.stringify(cases),{level:9}));
console.log(`Captured ${catalog.length} processors and ${cases.length} original DSP outputs.`);
