const assert=require('node:assert/strict'),fs=require('node:fs'),path=require('node:path');
const {nativeApp}=require('./native_app.cjs');
(async()=>{
 const app=await nativeApp({openPanel:false,setup(project){
  fs.mkdirSync(path.join(project,'.dado'),{recursive:true});
  fs.writeFileSync(path.join(project,'.dado/systems.json'),JSON.stringify({version:1,concepts:[{id:'project',name:'Sample project',description:'Project purpose',parent:null,sources:[{path:'.',kind:'folder',symbol:null,start:null,end:null}]},{id:'save-file',name:'Save work',description:'Save current changes.',parent:'project',sources:[{path:'main.rs',kind:'file',symbol:null,start:null,end:null}]}],connections:[]}));
  fs.writeFileSync(path.join(project,'.dado/deliberation.json'),JSON.stringify({version:1,revision:1,items:[
   {id:'save',name:'Save work',goal:'Save current changes.',path:'main.rs',concept:'save-file',implementation:'complete',open:[],provenance:[{chat:'test',requestId:'turn-1',text:'Approve saving the work. The format is still open.',comments:[]}]},
   {id:'format',name:'Choose format',goal:'Choose the saved format.',parent:'save',implementation:'empty',open:['Which file format should be used?'],provenance:[]},
   {id:'reader',name:'Read work',goal:'Read saved changes.',path:'future/read.rs',implementation:'empty',open:['Reading behavior'],provenance:[]}
  ]}));
 }});
 const {page:p,project}=app;console.log('Fixture:',app.fixture);
 try{
  await p.waitForFunction(()=>document.querySelector('#scene-nodes [data-implementation="partial"]'));
  await p.waitForTimeout(1300);
  const file=p.locator('#scene-nodes g[aria-label^="main.rs"]');
  assert.equal(await file.getAttribute('data-implementation'),'partial');
  assert.equal(await file.locator('.node-half').evaluate(e=>getComputedStyle(e).display),'inline');
  const width=await p.locator('#folder-scene').evaluate(e=>e.getBoundingClientRect().width);
  await file.click();await p.getByRole('region',{name:'Plan description'}).waitFor();
  await p.getByText('Partly implemented',{exact:true}).waitFor();
  assert.equal(await p.locator('#folder-scene').evaluate(e=>e.getBoundingClientRect().width),width,'Details do not resize the graph');
  await p.getByText('Discussion',{exact:true}).click();await p.getByText('Approve saving the work. The format is still open.',{exact:true}).waitFor();
  await p.getByRole('button',{name:'main.rs',exact:true}).click();await p.locator('.cm-editor').waitFor();
  await p.getByRole('button',{name:'Toggle side panel',exact:true}).click();
  await file.dblclick();await p.locator('#scene-nodes g[aria-label^="Choose format"]').waitFor();
  await p.locator('#scene-nodes g[aria-label^="Choose format"]').click();await p.getByText('Which file format should be used?',{exact:true}).waitFor();
  await p.getByRole('button',{name:'Mental model',exact:true}).click();
  const mental=p.locator('#scene-nodes [data-concept-anchor="save-file"]');await mental.waitFor();await mental.dblclick();
  const empty=p.locator('#scene-nodes [data-concept-anchor="planned:format"]');await empty.waitFor();assert.equal(await empty.getAttribute('data-implementation'),'empty');
  await empty.click();await p.getByRole('button',{name:'Discuss plan',exact:true}).click();await p.getByRole('textbox',{name:'Comment text',exact:true}).fill('Keep this detail open.');await p.getByRole('button',{name:'Save',exact:true}).click();
  assert(await p.evaluate(()=>dadoComments.comments.some(c=>c.quote==='Choose the saved format.' && c.text==='Keep this detail open.')));
  await p.getByRole('button',{name:'Close plan',exact:true}).click();
  assert.equal(await p.locator('#folder-scene').evaluate(e=>e.getBoundingClientRect().width),width);
  for(const [theme,size] of [['light',{width:1200,height:800}],['dark',{width:900,height:700}],['system',{width:1200,height:800}]]){
   await p.setViewportSize(size);await p.evaluate(theme=>dadoChat.updatePreferences({appearance:{theme,reducedMotion:true}}),theme);
   await empty.click();await p.getByRole('region',{name:'Plan description'}).waitFor();
   await p.waitForTimeout(150);await p.screenshot({path:`target/ui-reference/deliberation-${theme}.png`});
   assert.equal(await p.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
  }
  assert.equal(app.errors.length,0,app.errors.join('\n'));
  assert.equal(fs.existsSync(path.join(project,'future/read.rs')),false,'Discussing a plan does not create its source');
  const saved=JSON.parse(fs.readFileSync(path.join(project,'.dado/deliberation.json'),'utf8'));assert.equal(saved.revision,1);
  console.log('Native deliberation: both views, file children, exact annotations, source opening, themes and stable lane passed.');
  await app.close();
  const reopened=await nativeApp({launchProject:project,openPanel:false});console.log('Reopen fixture:',reopened.fixture);
  try {await reopened.page.waitForFunction(()=>document.querySelector('#scene-nodes [data-implementation="partial"]'));assert.equal(await reopened.page.locator('#plan-details').getAttribute('data-has-plans'),'true');console.log('Saved planned work restored after reopening.');}finally{await reopened.close();}
 }finally{await app.close();}
})().catch(error=>{console.error(error);process.exit(1)});
