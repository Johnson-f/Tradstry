import { expect, test } from 'bun:test'

test('compact variation cards preserve draft edits, focus and shared rule identity', async () => {
  const component = new URL('./playbook-editor.tsx', import.meta.url).href
  const script = `
    import { mock } from 'bun:test';
    import assert from 'node:assert/strict';
    import { Window } from 'happy-dom';
    const win = new Window({url:'http://localhost:5173'});
    for (const key of ['window','document','navigator','Node','Element','HTMLElement','HTMLInputElement',
      'HTMLSelectElement','MutationObserver','ResizeObserver','DOMParser','Range','Selection','Event',
      'KeyboardEvent','InputEvent','MouseEvent','ClipboardEvent','DataTransfer','DragEvent']) {
      globalThis[key] = key === 'window' ? win : win[key];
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
    const writes=[];
    mock.module('@/lib/client/backend',()=>({graphql:async(query,variables)=>{
      if(query.includes('query JournalLabels'))return {journalLabels:[]};
      assert.ok(query.includes('mutation SavePlaybook'),query);
      writes.push(variables.input);
      return {saved:{...book,...variables.input,version:2}};
    }}));
    const {PlaybookEditor}=await import(${JSON.stringify(component)});
    const variant=(id,name)=>({id,name,position:0,archived:false,edges:[],entryTactics:[],entryRules:[],exitRules:[]});
    const book={id:'book',name:'Range',version:1,archived:false,edges:[],entryTactics:[],
      notes:createNoteDocument(),entryRules:[{id:'stable-rule',text:'Wait for confirmation'}],
      exitRules:[{id:'exit',text:'Respect the stop'}],variations:[variant('a','Pullback'),variant('b','Breakout')]};
    let setDefinition;
    function Page(){
      const [current,setCurrent]=useState(book);
      const [revision,setRevision]=useState(0);
      setDefinition=next=>{setCurrent(next);setRevision(value=>value+1)};
      return h(PlaybookEditor,{key:revision,current,onClose:()=>{},onSaved:()=>{}});
    }
    const page=createRootRoute({component:Page});
    const router=createRouter({routeTree:page,history:createMemoryHistory({initialEntries:['/']})});
    const client=new QueryClient({defaultOptions:{queries:{retry:false},mutations:{retry:false}}});
    const container=document.createElement('div');document.body.append(container);
    const root=createRoot(container);
    const wait=()=>new Promise(resolve=>setTimeout(resolve,30));
    const button=name=>[...document.querySelectorAll('button')].find(b=>b.textContent.trim()===name);
    const labeled=name=>document.querySelector('[aria-label="'+name+'"]');
    const item=name=>[...document.querySelectorAll('[role="menuitem"]')].find(el=>el.textContent.trim()===name);
    const sharing=()=>document.querySelector('[aria-label="Shared Entry rule 1: shared"]');
    async function type(input,value){
      await act(async()=>{
        Object.getOwnPropertyDescriptor(win.HTMLInputElement.prototype,'value').set.call(input,value);
        input.dispatchEvent(new win.Event('input',{bubbles:true}));
        await wait();
      });
    }
    async function click(element){
      assert.ok(element);
      await act(async()=>{
        (element.getAttribute('role')==='switch' ? element.closest('label') : element).click();
        await wait();
      });
    }
    try {
      await act(async()=>{
        root.render(h(QueryClientProvider,{client},h(RouterProvider,{router})));
        await router.load();await wait();
      });
      await act(wait);
      assert.ok(labeled('Expand Pullback').textContent.includes('1 entry · 1 exit rules'));
      await click(labeled('Expand Pullback'));
      const toggle=labeled('Collapse Pullback');
      assert.equal(labeled('Variation name').value,'Pullback');
      await click(button('1 shared entry rule applies'));
      assert.ok(document.body.textContent.includes('Wait for confirmation'));
      assert.equal(document.querySelectorAll('#stable-rule').length,1);
      await click(labeled('Add pullback entry rule'));
      assert.equal(document.activeElement,labeled('Pullback Entry rule 1'));
      await type(labeled('Pullback Entry rule 1'),'Wait for a retest');
      await click(toggle);
      assert.equal(labeled('Expand Pullback'),toggle);
      assert.ok(toggle.textContent.includes('2 entry · 1 exit rules'));
      await click(labeled('Expand Breakout'));
      assert.equal(labeled('Variation name').value,'Breakout');
      await click(labeled('Expand Pullback'));
      assert.equal(document.querySelectorAll('[aria-label="Variation name"]').length,1);
      assert.equal(labeled('Pullback Entry rule 1').value,'Wait for a retest');
      await click(labeled('Remove Pullback Entry rule 1'));

      await click(button('Add variation'));
      const addedName=labeled('Variation name');
      assert.equal(document.activeElement,addedName);
      assert.equal(addedName.value,'New variation');
      assert.equal(addedName.selectionStart,0);
      assert.equal(addedName.selectionEnd,addedName.value.length);
      await type(addedName,'Retest');
      await click(labeled('Collapse Retest'));
      assert.ok(labeled('Expand Retest'));
      assert.equal(writes.length,0);
      await act(async()=>{setDefinition(book);await wait()});
      await act(wait);

      assert.equal(sharing().getAttribute('aria-checked'),'true');
      await click(sharing());
      assert.ok(document.body.textContent.includes('Choose a variation to turn off sharing'));
      assert.equal(document.getElementById('stable-rule').getAttribute('aria-label'),'Shared Entry rule 1');
      await click(button('Keep shared'));
      assert.ok(!document.body.textContent.includes('Choose a variation to turn off sharing'));
      assert.equal(sharing().getAttribute('aria-checked'),'true');
      assert.equal(document.activeElement,sharing());
      await click(sharing());
      await act(async()=>{
        document.activeElement.dispatchEvent(new win.KeyboardEvent('keydown',{key:'Escape',bubbles:true}));
        await wait();
      });
      assert.ok(!document.body.textContent.includes('Choose a variation to turn off sharing'));
      assert.equal(sharing().getAttribute('aria-checked'),'true');
      assert.ok(button('Save playbook'));
      await click(sharing());
      await click(button('Pullback'));
      assert.equal(document.getElementById('stable-rule').getAttribute('aria-label'),'Pullback Entry rule 1');
      assert.equal(document.querySelectorAll('#stable-rule').length,1);
      assert.equal(document.activeElement,document.getElementById('stable-rule'));
      const localSwitch=document.querySelector('[aria-label="Pullback Entry rule 1: shared"]');
      assert.equal(localSwitch.getAttribute('aria-checked'),'false');
      await click(localSwitch);
      assert.equal(document.getElementById('stable-rule').getAttribute('aria-label'),'Shared Entry rule 1');
      assert.equal(document.activeElement,document.getElementById('stable-rule'));

      await click(labeled('Actions for Pullback'));
      assert.equal(item('Move up'),undefined);
      await click(item('Move down'));
      assert.deepEqual([...document.querySelectorAll('button[aria-label^="Actions for "]')].map(el=>el.getAttribute('aria-label')),['Actions for Breakout','Actions for Pullback']);
      await click(labeled('Actions for Pullback'));
      assert.equal(item('Move down'),undefined);
      await click(item('Archive'));
      await click(labeled('Actions for Pullback'));
      assert.ok(item('Restore'));
      await click(item('Restore'));
      await click(labeled('Actions for Pullback'));
      await click(item('Move up'));
      assert.deepEqual([...document.querySelectorAll('button[aria-label^="Actions for "]')].map(el=>el.getAttribute('aria-label')),['Actions for Pullback','Actions for Breakout']);
      await act(async()=>{setDefinition({...book,variations:[variant('a','Pullback')]});await wait()});
      await act(wait);
      await click(labeled('Actions for Pullback'));
      assert.equal(item('Move up'),undefined);
      assert.equal(item('Move down'),undefined);
      await click(item('Archive'));
      await click(labeled('Actions for Pullback'));
      await click(item('Restore'));
      await click(sharing());
      assert.ok(!document.body.textContent.includes('Choose a variation to turn off sharing'));
      assert.equal(document.getElementById('stable-rule').getAttribute('aria-label'),'Pullback Entry rule 1');
      await type(labeled('Variation name'),'Retest');
      await click(button('Save playbook'));
      assert.equal(writes.length,1);
      assert.deepEqual(writes[0].entryRules,[]);
      assert.deepEqual(writes[0].variations[0].entryRules,[{id:'stable-rule',text:'Wait for confirmation'}]);
      assert.equal(writes[0].variations[0].name,'Retest');
      assert.deepEqual(writes[0].exitRules,[{id:'exit',text:'Respect the stop'}]);
    } finally {
      await act(async()=>{root.unmount();await wait()});
      client.clear();await win.happyDOM.close();
    }
    process.exit(0);
  `
  const child = Bun.spawn([process.execPath, '--eval', script], {
    cwd: new URL('../../../', import.meta.url).pathname,
    stdout: 'pipe',
    stderr: 'pipe',
  })
  const [code, output, errors] = await Promise.all([
    child.exited,
    new Response(child.stdout).text(),
    new Response(child.stderr).text(),
  ])
  expect({ code, output, errors }).toEqual({ code: 0, output: '', errors: '' })
}, 10_000)
