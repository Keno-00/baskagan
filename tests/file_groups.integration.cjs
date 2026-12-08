const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const {nativeApp} = require('./native_app.cjs');

(async () => {
    const app = await nativeApp({openPanel:false, setup(project) {
        fs.writeFileSync(path.join(project,'.dadoignore'),JSON.stringify({version:1,rules:[]}));
        for(let i=0;i<160;i++) fs.writeFileSync(path.join(project,`source-${String(i).padStart(3,'0')}.rs`),`// file ${i}`);
    }});
    try {
        const p=app.page;
        await p.evaluate(()=>dadoChat.updatePreferences({appearance:{reducedMotion:true}}));
        const group=p.locator('#folder-scene [data-file-group]');
        await group.waitFor();
        assert.equal(await group.getAttribute('aria-label'),'163 files');
        assert.equal(await p.locator('#folder-scene g[aria-label="source-159.rs"]').count(),0);
        assert.equal(await p.locator('#folder-scene g[aria-label="nested"]').count(),1);
        const bounds=await p.locator('#folder-scene').boundingBox();
        await p.evaluate(()=>{window.fileGroupScene=document.querySelector('#folder-scene');window.fileGroupBackground=document.querySelector('#systems-atmosphere');});
        await group.focus();await p.keyboard.down('Space');
        assert.equal(await p.locator('.file-browser:not([hidden])').count(),0,'Space remains available for graph panning');
        await p.keyboard.up('Space');await p.keyboard.press('Enter');
        const panel=p.getByRole('region',{name:'Folder files',exact:true});
        await panel.waitFor();
        await p.waitForFunction(()=>document.querySelectorAll('.file-browser-list button').length===100);
        assert.deepEqual(await p.locator('#folder-scene').boundingBox(),bounds,'Opening the file list keeps scene geometry stable');
        await p.getByRole('button',{name:'Next files',exact:true}).click();
        await p.waitForFunction(()=>document.querySelectorAll('.file-browser-list button').length===63);
        const search=p.getByRole('searchbox',{name:'Search files',exact:true});
        await search.fill('source-159');
        await panel.getByRole('button',{name:'source-159.rs',exact:true}).waitFor();
        await p.waitForFunction(()=>document.querySelectorAll('.file-browser-list button').length===1);
        await search.fill('source-');
        await p.waitForFunction(()=>document.querySelectorAll('.file-browser-list button').length===100);
        await p.screenshot({path:'target/file-groups-light.png'});
        await p.evaluate(()=>dadoChat.updatePreferences({appearance:{theme:'dark'}}));
        await p.waitForFunction(()=>document.documentElement.dataset.theme==='dark');
        await p.screenshot({path:'target/file-groups-dark.png'});
        await p.setViewportSize({width:900,height:650});
        await p.screenshot({path:'target/file-groups-narrow.png'});
        const fit=await panel.locator('.concept-detail').evaluate(el=>({width:el.clientWidth,scroll:el.scrollWidth}));
        assert.ok(fit.scroll<=fit.width,'File list fits the side lane');
        await search.fill('source-159');
        await panel.getByRole('button',{name:'source-159.rs',exact:true}).waitFor();
        await search.focus();await p.keyboard.press('Escape');
        await panel.waitFor({state:'hidden'});
        assert.equal(await group.evaluate(el=>el===document.activeElement),true,'Escape returns focus to the group');
        await p.keyboard.press('Enter');await panel.waitFor();
        assert.equal(await search.inputValue(),'source-159','Reopening keeps the search');
        await panel.getByRole('button',{name:'source-159.rs',exact:true}).click();
        await p.waitForFunction(()=>[...document.querySelectorAll('.cm-content')].some(e=>e.textContent.includes('// file 159')));
        assert.equal(await p.evaluate(()=>fileGroupScene===document.querySelector('#folder-scene') && fileGroupBackground===document.querySelector('#systems-atmosphere')),true);
        assert.deepEqual(app.errors,[]);
        console.log('Native file grouping passed: count, paging, search, editor, keyboard, stable graph, themes and narrow layout.');
    } finally {await app.close();console.log(`Verification fixture: ${app.fixture}`);}
})().catch(error=>{console.error(error);process.exit(1);});
