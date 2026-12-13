import { expect, test } from 'bun:test'

const boot = String.raw`
import { mock } from 'bun:test';
import assert from 'node:assert/strict';
import { Window } from 'happy-dom';
const win=new Window({url:'http://localhost:5173'});
for(const key of ['window','document','navigator','Node','NodeFilter','Element','HTMLElement','HTMLInputElement','HTMLSelectElement',
  'MutationObserver','ResizeObserver','DOMParser','Range','Selection','Event','KeyboardEvent','InputEvent','MouseEvent',
  'ClipboardEvent','DataTransfer','DragEvent']){
  globalThis[key]=key==='window'?win:win[key];
}
globalThis.getComputedStyle=win.getComputedStyle.bind(win);
globalThis.requestAnimationFrame=win.requestAnimationFrame.bind(win);
globalThis.cancelAnimationFrame=win.cancelAnimationFrame.bind(win);
globalThis.scrollTo=()=>{};
globalThis.IS_REACT_ACT_ENVIRONMENT=true;
const {createElement:h,act,useState}=await import('react');
const {createRoot}=await import('react-dom/client');
const {QueryClient,QueryClientProvider}=await import('@tanstack/react-query');
const {createRouter,createRootRoute,createMemoryHistory,RouterProvider}=await import('@tanstack/react-router');
const {createNoteDocument}=await import('@/lib/client/trades/note-document');
const wait=()=>new Promise(resolve=>setTimeout(resolve,40));
const labeled=name=>document.querySelector('[aria-label="'+name+'"]');
const button=name=>[...document.querySelectorAll('button')].find(e=>e.textContent.trim()===name);
const item=name=>[...document.querySelectorAll('[role=menuitem]')].find(e=>e.textContent.trim()===name);
const option=name=>[...document.querySelectorAll('[role=option]')].find(e=>e.textContent.trim()===name);
let clicks=0;
async function click(element){
  clicks++;
  assert.ok(element,'Missing element at click '+clicks+': '+JSON.stringify([...document.querySelectorAll('[role=option],input')].map(e=>({text:e.textContent,value:e.value,label:e.getAttribute('aria-label'),expanded:e.getAttribute('aria-expanded')}))));
  await act(async()=>{
    (['switch','checkbox'].includes(element.getAttribute('role'))?element.closest('label'):element).click();
    await wait();
  });
}
async function type(input,value){
  assert.ok(input);
  await act(async()=>{
    Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,'value').set.call(input,value);
    input.dispatchEvent(new win.InputEvent('input',{bubbles:true,inputType:'insertText',data:value}));
    await wait();
  });
}
async function mount(Page){
  const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}});
  const route=createRootRoute({component:Page});
  const router=createRouter({routeTree:route,history:createMemoryHistory({initialEntries:['/']})});
  const container=document.createElement('div');document.body.append(container);
  const root=createRoot(container);
  await act(async()=>{root.render(h(QueryClientProvider,{client},h(RouterProvider,{router})));await router.load();await wait()});
  await act(wait);
  return async()=>{await act(async()=>{root.unmount();await wait()});client.clear();await win.happyDOM.close()};
}
const label=(id,kind,name)=>({id,kind,name,color:null,archived:false});
const labels=[label('volume-label','EDGE','High Volume'),label('other-label','EDGE','Other edge'),
  label('support-label','ENTRY_TACTIC','Volume Support'),label('whole-label','ENTRY_TACTIC','Whole Number'),
  label('close-label','ENTRY_TACTIC','High Volume Close')];
const tactic=(id,label,entryRules=[])=>({id,label,position:0,archived:false,entryRules,exitRules:[]});
const book={id:'book',name:'Volume setups',version:1,archived:false,edges:[],entryTactics:[],notes:createNoteDocument(),
  entryRules:[{id:'global',text:'Shared plan'}],exitRules:[{id:'exit',text:'Respect the stop'}],
  structure:[{...tactic('volume',labels[0],[{id:'edge-rule',text:'Confirm volume'}]),tactics:[
    tactic('support',labels[2],[{id:'local',text:'Support rule'}]),tactic('whole',labels[3])]},
    {...tactic('other',labels[1]),tactics:[]}]};
`

async function run(script: string) {
  const child = Bun.spawn([process.execPath, '--eval', boot + script], {
    cwd: new URL('../../../', import.meta.url).pathname, stdout: 'pipe', stderr: 'pipe',
  })
  const [code, output, errors] = await Promise.all([child.exited, new Response(child.stdout).text(), new Response(child.stderr).text()])
  expect({ code, output, errors }).toEqual({ code: 0, output: '', errors: '' })
}

test('edge and tactic cards preserve rule identity and confirm only saved deletions', () => run(String.raw`
const writes=[],confirms=[];
let approval=true;
let createGate=null;
win.confirm=message=>{confirms.push(message);return approval};
mock.module('@/lib/client/backend',()=>({graphql:async(query,variables)=>{
  if(query.includes('query JournalLabels'))return {journalLabels:labels};
  if(query.includes('mutation CreateLabel')){
    if(createGate)await createGate;
    const id='created-'+labels.length;
    labels.push(label(id,variables.kind,variables.input.name));
    return {createJournalLabel:{id}};
  }
  assert.ok(query.includes('mutation SavePlaybook'),query);
  writes.push(structuredClone(variables.input));
  return {saved:{...book,version:2}};
}}));
const {PlaybookEditor}=await import('@/components/playbooks/playbook-editor');
const cleanup=await mount(()=>h(PlaybookEditor,{current:book,onClose:()=>{},onSaved:()=>{}}));
try{
  await click(labeled('Expand High Volume'));
  await type(document.getElementById('playbook-name'),'Volume revised');
  let finishCreate;
  createGate=new Promise(resolve=>{finishCreate=resolve});
  await type(labeled('Choose an edge'),'New volume');
  await click(option('Create “New volume”'));
  assert.equal(button('Save playbook').disabled,true,'wait for a new label before saving the draft');
  await act(async()=>{finishCreate();await wait()});
  createGate=null;
  await type(labeled('Choose an edge'),'High Volume');
  await click(option('High Volume'));
  await click(labeled('Add entry tactic to High Volume'));
  const input=labeled('Choose an entry tactic');
  assert.equal(document.activeElement,input);
  await type(input,'High Volume Close');
  await click(option('High Volume Close'));
  await click(labeled('Actions for High Volume Close'));
  assert.equal(item('Archive'),undefined);
  await click(item('Delete'));
  assert.equal(confirms.length,0,'unsaved cards delete without confirmation');
  assert.equal(document.activeElement,labeled('Add entry tactic to High Volume'));
  await click(button('Add edge'));
  assert.equal(document.activeElement,labeled('Choose an edge'));
  await type(labeled('Choose an edge'),'Momentum');
  await click(option('Create “Momentum”'));
  await click(labeled('Actions for Momentum'));
  await click(item('Delete'));
  assert.equal(confirms.length,0);
  assert.equal(document.activeElement,button('Add edge'));

  await click(labeled('Expand High Volume'));
  await click(labeled('Expand Volume Support'));
  await click(button('2 shared entry rules apply'));
  assert.equal(document.querySelectorAll('#global').length,1);
  await click(labeled('Volume Support Entry rule 1: shared'));
  assert.equal(document.getElementById('local').getAttribute('aria-label'),'High Volume Entry rule 2');
  assert.equal(document.activeElement,document.getElementById('local'));
  const shared=()=>labeled('High Volume Entry rule 2: shared');
  await click(shared());
  assert.ok(document.body.textContent.includes('Choose where this rule applies'));
  await click(button('Keep shared'));
  assert.equal(shared().getAttribute('aria-checked'),'true');
  await click(shared());
  await act(async()=>{document.activeElement.dispatchEvent(new win.KeyboardEvent('keydown',{key:'Escape',bubbles:true}));await wait()});
  assert.ok(!document.body.textContent.includes('Choose where this rule applies'));
  await click(shared());
  await click(button('Whole Number'));
  assert.equal(document.getElementById('local').getAttribute('aria-label'),'Whole Number Entry rule 1');
  await click(labeled('Whole Number Entry rule 1: shared'));
  await click(labeled('Sharing options for High Volume Entry rule 2'));
  await click(item('Share across playbook'));
  assert.equal(document.getElementById('local').getAttribute('aria-label'),'Playbook Entry rule 2');
  await click(labeled('Playbook Entry rule 2: shared'));
  await click(button('High Volume'));
  assert.equal(document.getElementById('local').getAttribute('aria-label'),'High Volume Entry rule 2');
  assert.equal(document.querySelectorAll('#local').length,1);

  await click(labeled('Actions for Whole Number'));
  await click(item('Move up'));
  await click(labeled('Actions for Whole Number'));
  assert.equal(item('Move up'),undefined);
  await click(item('Archive'));
  await click(labeled('Actions for Whole Number'));
  await click(item('Restore'));
  await click(labeled('Actions for Whole Number'));
  approval=false;
  await click(item('Delete'));
  assert.ok(labeled('Actions for Whole Number'),'cancelled deletion retains the card');
  await click(labeled('Actions for Whole Number'));
  approval=true;
  await click(item('Delete'));
  assert.equal(labeled('Actions for Whole Number'),null);
  assert.ok(confirms.at(-1).includes('Past trade reviews stay unchanged'));
  await click(labeled('Actions for High Volume'));
  await click(item('Move down'));
  await click(labeled('Actions for High Volume'));
  await click(item('Move up'));
  assert.equal(writes.length,0,'card changes remain draft edits');
  await click(button('Save playbook'));
  assert.equal(writes.length,1);
  const saved=writes[0];
  assert.equal(saved.structure.length,2);
  assert.equal(saved.structure[0].id,'volume');
  assert.deepEqual(saved.structure[0].tactics.map(t=>t.id),['support']);
  assert.deepEqual(saved.structure[0].entryRules,[{id:'edge-rule',text:'Confirm volume'},{id:'local',text:'Support rule'}]);
  assert.deepEqual(saved.entryRules,[{id:'global',text:'Shared plan'}]);
}finally{await cleanup()}
process.exit(0);
`), 20_000)

test('trade selection includes multiple tactics and groups shared rules once', () => run(String.raw`
const previews=[],applied=[];
mock.module('@/lib/client/backend',()=>({graphql:async(query,variables)=>{
  if(query.includes('query Playbooks'))return {playbooks:[book]};
  if(query.includes('query Playbook('))return {playbook:book};
  assert.ok(query.includes('query Preview'),query);
  previews.push(structuredClone(variables.c));
  const snapshot={...book,structure:[],selections:variables.c.selections,selectedEdges:[{id:'volume',name:'High Volume',tactics:[{id:'support',name:'Volume Support'},{id:'whole',name:'Whole Number'}]}],
    entryRules:[book.entryRules[0],book.structure[0].entryRules[0],book.structure[0].tactics[0].entryRules[0],{id:'whole-rule',text:'Whole rule'}],
    ruleGroups:[
      {name:'Volume setups',edgeId:null,tacticId:null,entryRuleIds:['global'],exitRuleIds:['exit']},
      {name:'High Volume',edgeId:'volume',tacticId:null,entryRuleIds:['edge-rule'],exitRuleIds:[]},
      {name:'Volume Support',edgeId:'volume',tacticId:'support',entryRuleIds:['local'],exitRuleIds:[]},
      {name:'Whole Number',edgeId:'volume',tacticId:'whole',entryRuleIds:['whole-rule'],exitRuleIds:[]}
    ]};
  return {playbookAssignmentPreview:{snapshot,addedLabels:[],removedLabels:[],retainedLegacyLabels:[],answersToClear:0,unchanged:false,annotationVersion:null,definitionVersion:1}};
}}));
const {TradePlaybook,Checklist}=await import('@/components/playbooks/trade-playbook');
let showReview;
const review={snapshot:{...book,entryRules:[{id:'global',text:'Shared plan'},{id:'edge-rule',text:'Confirm volume'},{id:'local',text:'Support rule'},{id:'whole-rule',text:'Whole rule'}],
  ruleGroups:[
    {name:'Volume setups',entryRuleIds:['global'],exitRuleIds:['exit']},
    {name:'High Volume',edgeId:'volume',entryRuleIds:['edge-rule'],exitRuleIds:[]},
    {name:'Volume Support',edgeId:'volume',tacticId:'support',entryRuleIds:['local'],exitRuleIds:[]},
    {name:'Whole Number',edgeId:'volume',tacticId:'whole',entryRuleIds:['whole-rule'],exitRuleIds:[]}
  ],selectedEdges:[{id:'volume',name:'High Volume',tactics:[{id:'support',name:'Volume Support'},{id:'whole',name:'Whole Number'}]}]},
  answers:[],entry:{followed:0,broken:0,pending:4,notApplicable:0},exit:{followed:0,broken:0,pending:1,notApplicable:0},overall:{followed:0,broken:0,pending:5,notApplicable:0}};
let updated=review;
function Page(){
  const [checking,setChecking]=useState(false);showReview=setChecking;
  const [value,setValue]=useState(review);
  return checking?h(Checklist,{review:value,change:next=>{updated=next;setValue(next)}})
    :h(TradePlaybook,{workspaceId:'w',tradeId:'t',version:null,disabled:false,onChange:async(change,version)=>{applied.push({change,version});return true}});
}
const cleanup=await mount(Page);
try{
  await click(button('Choose playbook'));
  await click(button('Volume setups'));
  await click(labeled('Use High Volume'));
  assert.equal(button('Apply playbook'),undefined,'a tactic must be chosen before applying');
  await click(labeled('Use Volume Support under High Volume'));
  await click(labeled('Use Whole Number under High Volume'));
  assert.deepEqual(previews.at(-1).selections,[{edgeId:'volume',tacticIds:['support','whole']}]);
  await click(button('Apply playbook'));
  assert.equal(applied.length,1);
  assert.deepEqual(applied[0].change.edgeIds,['volume-label']);
  assert.deepEqual(applied[0].change.entryTacticIds,['support-label','whole-label']);
  assert.equal(applied[0].version,null);
  await act(async()=>{showReview(true);await wait()});
  assert.equal([...document.querySelectorAll('p')].filter(e=>e.textContent==='1. Shared plan').length,1);
  assert.ok(document.body.textContent.includes('High Volume · Volume Support'));
  const whole=document.querySelector('[role=group][aria-labelledby]');
  assert.ok(whole);
  await click([...document.querySelectorAll('button')].find(e=>e.textContent==='Followed'));
  assert.equal(updated.overall.followed,1);
  assert.equal(updated.overall.pending,4);
}finally{await cleanup()}
process.exit(0);
`), 15_000)

test('deleting the last saved edge can save an empty playbook', () => run(String.raw`
const writes=[];
win.confirm=()=>true;
const current={...book,entryRules:[],exitRules:[],structure:[book.structure[0]]};
mock.module('@/lib/client/backend',()=>({graphql:async(query,variables)=>{
  if(query.includes('query JournalLabels'))return {journalLabels:labels};
  assert.ok(query.includes('mutation SavePlaybook'));
  writes.push(variables.input);
  return {saved:{...current,structure:[],version:2}};
}}));
const {PlaybookEditor}=await import('@/components/playbooks/playbook-editor');
const cleanup=await mount(()=>h(PlaybookEditor,{current,onClose:()=>{},onSaved:()=>{}}));
try{
  await click(labeled('Actions for High Volume'));
  await click(item('Delete'));
  assert.equal(button('Save playbook').disabled,false);
  await click(button('Save playbook'));
  assert.equal(writes.length,1);
  assert.deepEqual(writes[0].structure,[]);
  assert.deepEqual(writes[0].entryRules,[]);
}finally{await cleanup()}
process.exit(0);
`), 10_000)
