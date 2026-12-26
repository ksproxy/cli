// Counts for Parts 2 and 4 of research/language.md, from research/messages.json. Changes nothing.
// Run: node research/count.cjs        (from any folder; it reads git ls-files of the repository it stands in)
'use strict';
const path = require('node:path');
process.chdir(path.join(__dirname, '..'));

console.log("\n=== a ===");
{
const r=require('./messages.json').records.filter(x=>x.kind!=='name');
const txt=r.map(x=>({...x,f:x.text.replace(/\$\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}/g,'\u2026')}));
const groups={
target:['target','connection','server','host','service','endpoint','machine','destination'],
inventory:['inventory','config','configuration','file','settings'],
project:['project','workspace','profile','default project'],
kind:['kind','type','flavour'],
rule:['rule','pattern','allowlist','allow list','allow','block','whitelist','deny list'],
refused:['refused','blocked','denied','not allowed','rejected','forbidden','not permitted','never allowed'],
secret:['secret','credential','password','key','token','passphrase','vault','store','keychain','variable'],
session:['session','start','run'],
state:['up','down','skipped','warn','open','opened','connected','closed','stopped','ended','connecting','opening','reachable','running','live','dead','gone','answers'],
agent:['agent','client','program','model','assistant','caller'],
forward:['port forward','forward','portforward','tunnel','proxy','relay'],
call:['call','command','request','query','statement','operation','invocation'],
review:['reviewer','model review','review','reviewed'],
log:['log','history','audit','record','entry','line','row'],
user:['user','owner','you','your','person'],
output:['answer','reply','response','result','output'],
remove:['remove','delete','revoke','forget','drop','clear'],
stop:['stop','close','end','exit','quit','terminate','kill','cancel'],
start_:['start','open','connect','run','launch','begin','serve','listen'],
dir:['folder','directory','dir'],
check:['check','test','validate','verify','probe','ping','health check'],
show:['show','shown','view','list','print','display'],
set:['set','give','name','write','add','use','pass','specify'],
choose:['choose','pick','select'],
timeout:['timeout','time limit','took longer','in time','timed out'],
limit:['limit','at most','maximum','too long','too large','longer than','more than','over the'],
bad:['invalid','unknown','missing','not found','no such','unreadable','unsupported','not set','wrong','bad','malformed','not a valid','cannot be read','unexpected'],
mustbe:['must be','must','needs','need','required','requires','has to','should'],
fail:['cannot','could not','failed','unable','did not','can not',"can't",'does not','is not'],
cut:['cut','truncated','left out','clipped','shortened','hidden','redacted','not shown'],
env:['environment variable','variable','env var'],
addr:['address','host','url','uri','port','socket','route'],
};
const re=w=>new RegExp('(?<![\\w-])'+w.replace(/ /g,'[ -]')+'(e?s)?(?![\\w-])','i');
const counts={};
for(const [g,ws] of Object.entries(groups)){counts[g]={};for(const w of ws){const x=re(w);const hit=txt.filter(t=>x.test(t.f));counts[g][w]={n:hit.length,person:hit.filter(t=>t.reader!=='agent').length,ex:hit.filter(t=>/ /.test(t.f.trim())&&t.f.length<150).slice(0,400)}}}
const mode=undefined;
if(mode==='ex'){for(const g of process.argv.slice(3)){console.log('##',g);for(const [w,v] of Object.entries(counts[g])){console.log('--',w,v.n);v.ex.filter((_,i)=>i%Math.max(1,Math.floor(v.ex.length/5))===0).slice(0,5).forEach(t=>console.log('   ',t.file.replace(/^src\//,'')+':'+t.line,JSON.stringify(t.text.slice(0,120))))}}}
else for(const [g,v] of Object.entries(counts)) console.log(g,Object.entries(v).sort((a,b)=>b[1].n-a[1].n).map(([w,o])=>w+' '+o.n).join(', '));
console.log('texts',r.length,'distinct',new Set(r.map(x=>x.text)).size);
}

console.log("\n=== f ===");
{
const r=require('./messages.json').records.filter(x=>x.kind!=='name');
const T=x=>x.text.replace(/\$\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}/g,'§');
const c=(name,f,set=r)=>{const h=set.filter(x=>f(T(x),x));console.log(name,h.length,h.slice(0,3).map(x=>x.file+':'+x.line+' '+JSON.stringify(x.text.slice(0,90))).join(' | '))};
const msg=r.filter(x=>['error','refusal','warning','note'].includes(x.kind)&&x.surface!=='web page');
console.log('messages',msg.length);
c('start cannot',t=>/^cannot /i.test(t),msg);c('start could not',t=>/^could not /i.test(t),msg);c('start failed',t=>/^failed /i.test(t),msg);c('start unable',t=>/^unable /i.test(t),msg);c('start error:',t=>/^error: /i.test(t),msg);c('start ${where}/at:',t=>/^§: /.test(t),msg);c('start invalid',t=>/^invalid /i.test(t),msg);c('start unknown',t=>/^unknown /i.test(t),msg);c('start no ',t=>/^no /i.test(t),msg);c('start the/a',t=>/^(the|a|an) /i.test(t),msg);c('start capital',t=>/^[A-Z][a-z]/.test(t),msg);c('start lower',t=>/^[a-z]/.test(t),msg);c('start ksproxy',t=>/^ksproxy\b/.test(t),msg);c('start ksproxy:',t=>/^ksproxy[\w -]*: /.test(t),msg);c('start -flag',t=>/^-/.test(t),msg);
c('contains cannot',t=>/\bcannot\b/i.test(t));c('could not',t=>/could not/i.test(t));c('did not',t=>/did not/i.test(t));c('failed',t=>/\bfailed\b/i.test(t));
c('is not set',t=>/(is|are) not set/.test(t));c('not found',t=>/not found/.test(t));c('missing',t=>/missing/.test(t));c('no such',t=>/no such/i.test(t));c('unknown',t=>/unknown/i.test(t));c('there is no',t=>/there is no/i.test(t));c('has no',t=>/has no /i.test(t));
c('; run',t=>/[;:,.] (then )?run\b/.test(t));c('Run start',t=>/^Run /.test(t));c('see ',t=>/\bsee (the |`|docs|§|ksproxy|[A-Z])/.test(t));c('use ',t=>/[;:,.] use /i.test(t));c('set ',t=>/[;:,] set /i.test(t));c('ask the user',t=>/ask the user/i.test(t));c('or ',t=>/; or /.test(t));
c('backtick',t=>/`[^`]+`/.test(t));c('dq',t=>/"[^"]+"/.test(t));c('sq',t=>/(^|\s)'[^']{1,40}'(\s|$|[,.;:])/.test(t));c('quoted hole "${}"',t=>/"§"/.test(t));c('backtick hole',t=>/`§`/.test(t));c('bare hole',t=>/(^|[^"`§\w])§($|[^"`§\w])/.test(t));
c('ends .',(t)=>/[^.]\.$/.test(t),msg);c('no end punct',t=>!/[.!?:]\s*$/.test(t),msg);
c('has semicolon',t=>/; /.test(t),msg);
c('you/your',t=>/\byou(r)?\b/i.test(t));c('the user',t=>/the user/i.test(t));c('the owner',t=>/the owner/i.test(t));
c('was (past)',t=>/\b(was|were)\b/.test(t),msg);
c('(s)',t=>/\w\(s\)/.test(t));c('plural ternary',(t,x)=>/===? ?1 \? /.test(x.text));c('counted(',(t,x)=>/counted\(/.test(x.text));c('N things fixed plural',t=>/§ (rules|calls|targets|seconds|bytes|lines|words|characters|entries|secrets|projects)\b/.test(t));
c('seconds word',t=>/(§|\d+) seconds/.test(t));c('s suffix',t=>/(§|\d)s\b/.test(t));c('ms',t=>/(§|\d) ?ms\b/.test(t));c('bytes',t=>/(§|\d) ?bytes/.test(t));c('B suffix',t=>/(§|\d)B\b/.test(t));c('KiB',t=>/KiB/.test(t));c('MiB',t=>/MiB/.test(t));c('minutes',t=>/(§|\d) ?(minutes|min)\b/.test(t));c('hours',t=>/(§|\d) ?(hours|h)\b/.test(t));c('days',t=>/(§|\d) ?days/.test(t));
c('toISOString',(t,x)=>/toISOString|UTC|toLocale/.test(x.text));
c('WARN ',t=>/^WARN /.test(t));c('WARNING',t=>/WARNING/.test(t));c('warning:',t=>/warning:/i.test(t));c('note:',t=>/\bnote: /i.test(t));c('hint:',t=>/\bhint: /i.test(t));c('error:',t=>/\berror: /i.test(t));c('usage:',t=>/usage: /i.test(t));c('Usage:',t=>/Usage: /.test(t));
c('…',t=>/…/.test(t));c('...',t=>/\.\.\./.test(t));c('em dash',t=>/—/.test(t));c(' - ',t=>/ - /.test(t));c('·',t=>/·/.test(t));
c("can't/don't",t=>/\b(can't|don't|isn't|doesn't|won't|didn't|couldn't)\b/.test(t));
// near duplicates
const norm=t=>t.toLowerCase().replace(/§/g,'X').replace(/[^a-z x]+/g,' ').trim();
const toks=r.filter(x=>T(x).split(/\s+/).length>=5).map(x=>({x,s:new Set(norm(T(x)).split(/\s+/))}));
const uniq=[...new Map(toks.map(o=>[o.x.text,o])).values()];
const pairs=[];for(let i=0;i<uniq.length;i++)for(let j=i+1;j<uniq.length;j++){const a=uniq[i].s,b=uniq[j].s;if(Math.abs(a.size-b.size)>2)continue;let n=0;for(const w of a)if(b.has(w))n++;const s=n/(a.size+b.size-n);if(s>=0.7&&s<1)pairs.push([s,uniq[i].x,uniq[j].x])}
console.log('near pairs',pairs.length);pairs.sort((a,b)=>b[0]-a[0]);pairs.filter((_,i)=>i%Math.ceil(pairs.length/50)===0).forEach(([s,a,b])=>console.log(s.toFixed(2),a.file.replace('src/','')+':'+a.line,JSON.stringify(a.text.slice(0,100)),'\n     ',b.file.replace('src/','')+':'+b.line,JSON.stringify(b.text.slice(0,100))));
const same=new Map();for(const x of r){if(!/ /.test(x.text))continue;(same.get(x.text)??same.set(x.text,[]).get(x.text)).push(x)}
const d=[...same.values()].filter(a=>a.length>1);console.log('same text written at 2+ places',d.length,'places',d.reduce((s,a)=>s+a.length,0));d.sort((a,b)=>b.length-a.length).slice(0,10).forEach(a=>console.log(a.length,JSON.stringify(a[0].text.slice(0,80)),a[0].file+':'+a[0].line,a[1].file+':'+a[1].line));
}

console.log("\n=== g ===");
{
const fs=require('fs'),cp=require('child_process');
const r=require('./messages.json').records.filter(x=>x.kind!=='name');
// One page of docs/ is left out, by the owner's rule.
const ls=(a)=>cp.execFileSync('git',['ls-files',...a],{encoding:'utf8'}).split('\n').filter(f=>f&&!/^docs\/[^/]*session/i.test(f));
const load=(fsl)=>fsl.map(f=>[f,fs.readFileSync(f,'utf8').replace(/\\(["'`])/g,'$1')]);
const tests=load(ls(['test','e2e'])), docs=load([...ls(['docs']).filter(f=>f.endsWith('.md')),'README.md','site/index.html','SECURITY.md']);
const frag=t=>t.split(/\$\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}/).map(s=>s.split('\n')[0].trim()).sort((a,b)=>b.length-a.length)[0]??'';
const uniq=[...new Map(r.map(x=>[x.text,x])).values()].filter(x=>{const f=frag(x.text);return f.length>=+(process.env.MIN||12)&&/\S \S/.test(f)});
const inT=[],inD=[],tf=new Set(),df=new Map();
for(const x of uniq){const f=frag(x.text);let a=tests.filter(([,s])=>s.includes(f));if(a.length){inT.push(x);a.forEach(z=>tf.add(z[0]))}let b=docs.filter(([,s])=>s.includes(f));if(b.length){inD.push(x);b.forEach(z=>df.set(z[0],(df.get(z[0])??0)+1))}}
console.log('checkable',uniq.length,'of distinct',new Set(r.map(x=>x.text)).size,'in tests',inT.length,'test files',tf.size,'of',tests.length,'in docs',inD.length,'doc files',df.size);
console.log([...df].sort((a,b)=>b[1]-a[1]).slice(0,8));
const by=(l,k)=>l.reduce((m,x)=>(m[x[k]]=(m[x[k]]??0)+1,m),{});
console.log('by surface all',by(uniq,'surface'),'tests',by(inT,'surface'),'docs',by(inD,'surface'));
const bd=inD.filter(x=>['error','refusal','warning','status'].includes(x.kind));console.log('err/refusal/warn/status in docs',bd.length);
for(const x of bd.filter((_,i)=>i%Math.ceil(bd.length/8)===0)){const f=frag(x.text);const [d,s]=docs.find(([,s])=>s.includes(f));console.log(x.file+':'+x.line,JSON.stringify(f.slice(0,60)),d+':'+(s.slice(0,s.indexOf(f)).split('\n').length))}
// words in src and tests
let asserts=0;for(const [,s] of tests)asserts+=(s.match(/assert\.(equal|strictEqual|deepEqual|deepStrictEqual|match|throws|rejects)\(/g)??[]).length;console.log('assert calls',asserts);
const all=Object.values(require('./messages.json').records);console.log('unsure',all.filter(x=>!x.sure).length,'files with texts',new Set(all.map(x=>x.file)).size);
const srcFiles=ls(['src','bin']).filter(f=>f.endsWith('.js')&&!f.includes('vendor'));console.log('js',srcFiles.length);
let sites=0;for(const f of srcFiles){const s=fs.readFileSync(f,'utf8');sites+=(s.match(/\b(new \w*Error|refuse|say|note|fail|warn|refusal|write|line)\(/g)??[]).length}console.log('call sites',sites);
}

console.log("\n=== p ===");
{
const r=require('./messages.json').records.filter(x=>x.kind!=='name');
const T=x=>x.text.replace(/\$\{(?:[^{}]|\{(?:[^{}]|\{[^{}]*\})*\})*\}/g,'…');
const u=[...new Map(r.map(x=>[x.text,x])).values()].map(T);
const re=w=>new RegExp('(?<![\\w-])(?:'+w+')(?![\\w-])','i');
const n=w=>u.filter(t=>re(w).test(t)).length;
for(const [k,v] of Object.entries({refused:'refused|refuses',notallowed:'not allowed',blocked:'blocked|blocks',denied:'denied',rej:'rejected|forbidden|never allowed|not permitted',closed:'keeps [\\w ]+ closed|closed flags?',
allowlist:'allowlist|allow list',rules:'rules?',pattern:'patterns?',
folder:'folders?',dir:'director(y|ies)|dir',
inv:'inventory',config:'configuration|config',settings:'settings',
kind:'kinds?',type:'types?',
log:'audit log',logw:'logs?',history:'history',entry:'entry|entries',line:'lines?',row:'rows?',
agent:'agents?',clientw:'clients?',user:'the user',owner:'the owner',you:'you|your',
sec:'secrets?',cred:'credentials?',store:'store',vault:'vault',
pf:'port forwards?',fwd:'forwards?',portforward:'portforwards?',tunnel:'tunnels?',
reviewer:'reviewer',modelrev:'model',
cmd:'commands?',call:'calls?',req:'requests?',stmt:'statements?',query:'quer(y|ies)',
remove:'remov(e|es|ed)',del:'delet(e|es|ed)',forget:'forget|forgot|forgets',revoke:'revoke[sd]?',
stop:'stop(s|ped)?',end:'end(s|ed)?',close:'close(s|d)?',
answer:'answers?',reply:'repl(y|ies)',response:'responses?',
show:'show(s|n)?',print:'print(s|ed)?',list:'list(s|ed)?',
choose:'choose|chosen',pick:'pick(s|ed)?',select:'select(s|ed)?',
needs:'needs?',mustbe:'must',isneeded:'(is|are) needed',
unknown:'unknown',notfound:'not found',nosuch:'no such',missing:'missing',notset:'(is|are) not set',
cannot:'cannot',couldnot:'could not',didnot:'did not',failed:'failed',
cut:'cut',leftout:'left out',hidden:'hidden',notshown:'not shown',shortened:'shortened',
timedout:'timed out',timelimit:'time limit',tooklonger:'took longer',notfinish:'did not finish within',intime:'in time',
envvar:'environment variables?',variable:'variables?',
host:'hosts?',server:'servers?',service:'services?',connection:'connections?',target:'targets?',endpoint:'endpoints?',machine:'machine|computer',
project:'projects?',session:'sessions?',start:'starts?',run:'runs?'
})) console.log(k,n(v));
console.log(u.length);
}
