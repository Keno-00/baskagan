const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {nativeApp} = require('./native_app.cjs');

function setup(project) {
    const local = path.join(project, '.dado');
    fs.mkdirSync(local, {recursive:true});
    fs.writeFileSync(path.join(project, 'output.rs'), 'fn show() {}\n');
    const source = (path, symbol) => ({path, symbol, kind:'file', start:1, end:1});
    fs.writeFileSync(path.join(local, 'systems.json'), JSON.stringify({version:1, concepts:[
        {id:'project', name:'Project', description:'A test project.', parent:null, sources:[{path:'.',kind:'folder'}]},
        {id:'greeting', name:'Greeting', description:'Build a greeting.', parent:'project', sources:[source('main.rs','main')]},
        {id:'output', name:'Output', description:'Display text.', parent:'project', sources:[source('output.rs','show')]},
    ], connections:[{from:'greeting', to:'output', kind:'calls', description:'Earlier explanation.', uncertain:false}]}));
    const graph = path.join(project, 'graphify-out');
    fs.mkdirSync(graph);
    fs.writeFileSync(path.join(graph, 'graph.json'), JSON.stringify({directed:true,nodes:[
        {id:'m',label:'main()',source_file:'main.rs',source_location:'L1'},
        {id:'o',label:'show()',source_file:'output.rs',source_location:'L1'},
    ],links:[{source:'m',target:'o',relation:'calls',confidence:'EXTRACTED',source_file:'main.rs',source_location:'L1'}]}));
}

(async()=>{
    const app=await nativeApp({openPanel:false,mockAgent:true,setup});
    let reopened;
    try {
        const {page,project}=app;
        await page.waitForFunction(()=>window.dadoProjectModel?.evidence?.greeting?.length);
        await page.waitForFunction(()=>dadoChat.aiState().account && dadoChat.aiState().models?.length);
        await page.getByRole('button',{name:'Toggle side panel',exact:true}).click();
        await page.evaluate(file=>window.dadoWorkbench.openFile(file),path.join(project,'main.rs'));
        const editor=page.locator('.cm-content');
        await editor.click();
        await page.keyboard.press('End');
        await page.keyboard.type(' // keep this draft');
        const composer=page.locator('.chat-composer textarea');
        await composer.fill('TEST_SYSTEMS_EDIT');
        await composer.press('Enter');
        const card=page.getByRole('region',{name:'Proposed graph edit'});
        await card.getByText('The greeting supplies display text.',{exact:false}).waitFor();
        assert.equal(fs.existsSync(path.join(project,'.dado','graph-corrections.json')),false);
        await page.waitForFunction(()=>document.querySelector('[data-agent-relations="greeting"]'));
        await page.setViewportSize({width:900,height:700});
        await page.getByRole('button',{name:'Change chat layout'}).click();
        await page.getByRole('button',{name:'Balanced layout'}).click();
        await card.scrollIntoViewIfNeeded();
        assert.equal(await page.locator('#scene-nodes [data-concept-anchor="output"]').count(),1);
        assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth>innerWidth),false);
        if(process.env.DADO_SYSTEMS_TEST_SCREENSHOTS){
            await page.screenshot({path:path.join(app.fixture,'systems-light.png')});
            await page.evaluate(()=>dadoChat.updatePreferences({appearance:{theme:'dark',reducedMotion:true}}));
            await page.screenshot({path:path.join(app.fixture,'systems-dark.png')});
        }
        await card.getByRole('button',{name:'Approve graph edit'}).focus();
        await page.keyboard.press('Enter');
        await card.getByRole('button',{name:'Undo graph edit'}).waitFor();
        await page.waitForFunction(()=>dadoSidebar.context().concept?.connections.some(c=>c.kind==='data'));
        await composer.fill('TEST_SYSTEMS_BACK');
        await composer.press('Enter');
        await page.waitForFunction(()=>document.querySelector('#folder-scene')?.getAttribute('aria-label')==='Folder structure');
        assert.match(await editor.innerText(),/keep this draft/);
        await page.evaluate(()=>dadoChat.saveNow());
        assert.doesNotMatch(fs.readFileSync(path.join(project,'main.rs'),'utf8'),/keep this draft/);
        const graphPath=path.join(project,'graphify-out','graph.json');
        const originalGraph=fs.readFileSync(graphPath,'utf8');
        fs.writeFileSync(path.join(project,'output.rs'),'fn show() { println!("Changed"); }\n');
        await page.waitForFunction(()=>!window.dadoProjectModel?.evidence?.greeting);
        await page.waitForFunction(()=>window.dadoProjectModel?.issues?.some(issue=>issue.concepts.includes('greeting')));
        fs.writeFileSync(graphPath,originalGraph);
        await page.waitForFunction(()=>window.dadoProjectModel?.evidence?.greeting?.length);
        fs.unlinkSync(graphPath);
        await page.waitForFunction(()=>!window.dadoProjectModel?.evidence?.greeting);
        await app.close();
        reopened=await nativeApp({openPanel:false,launchProject:project});
        await reopened.page.waitForFunction(()=>dadoProjectModel?.model.connections.some(c=>c.kind==='data'));
        const undo=reopened.page.getByRole('button',{name:'Undo graph edit'});
        await undo.click();
        await reopened.page.waitForFunction(()=>dadoProjectModel?.model.connections.some(c=>c.kind==='calls'));
        assert.deepEqual([...app.errors,...reopened.errors],[]);
        console.log('Native Systems agent: focus, approval, Graphify fallback, reopen and undo passed.');
    } finally {
        await reopened?.close();
        await app.close();
    }
})().catch(error=>{console.error(error);process.exit(1);});
